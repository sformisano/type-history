use super::support::{success, Fixture, LEDGER};
use toml::Value;

const NESTED: &str = include_str!("fixtures/renamed.rs");

#[test]
fn nested_histories_survive_renamed_and_raw_identifier_facades() {
    let fixture = Fixture::empty();
    success(&fixture.cli(&["init", "--package", "standalone-history-consumer"]));
    fixture.write("src/lib.rs", NESTED);
    success(&fixture.cli(&["freeze", "--package", "standalone-history-consumer"]));
    success(&fixture.cargo(&["test", "--lib", "--locked", "--offline"]));
    let frozen = fixture.read(LEDGER);

    let mut manifest: Value = toml::from_str(&fixture.read("Cargo.toml")).unwrap();
    let dependencies = manifest["dependencies"].as_table_mut().unwrap();
    let runtime = dependencies.remove("history_api").unwrap();
    dependencies.insert("type".into(), runtime);
    fixture.write("Cargo.toml", &toml::to_string(&manifest).unwrap());
    let renamed = NESTED.replace("history_api::", "r#type::");
    assert_ne!(renamed, NESTED);
    fixture.write("src/lib.rs", &renamed);
    success(&fixture.cargo(&["generate-lockfile", "--offline"]));
    success(&fixture.cargo(&["test", "--lib", "--locked", "--offline"]));
    success(&fixture.cli(&["check", "--package", "standalone-history-consumer"]));
    assert_eq!(fixture.read(LEDGER), frozen);
}

const MONEY_V1: &str = r#"
#[versioned(stable_name = "shop.money")]
pub struct Money {
    pub amount: u64,
    pub currency: String,
}
"#;

const MONEY_V2: &str = r#"
#[versioned(stable_name = "shop.money")]
pub struct Money {
    pub amount: u64,
    #[history(updated_in = v2, previous_type = String, backfill_fn = currency_code)]
    pub currency: String,
}

#[derive(Debug)]
pub struct UnknownCurrency(pub String);

impl std::fmt::Display for UnknownCurrency {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "unknown currency {}", self.0)
    }
}

impl std::error::Error for UnknownCurrency {}

fn currency_code(previous: &MoneyV1) -> Result<String, UnknownCurrency> {
    match previous.currency.as_str() {
        "eur" | "usd" => Ok(previous.currency.to_ascii_uppercase()),
        other => Err(UnknownCurrency(other.to_owned())),
    }
}
"#;

const ORDER_V1: &str = r#"
#[versioned(stable_name = "shop.order.placed")]
pub struct Order {
    pub total: MoneyV1,
}
"#;

const ORDER_V2: &str = r##"
#[versioned(stable_name = "shop.order.placed")]
pub struct Order {
    #[history(updated_in = v2, previous_type = MoneyV1, backfill_fn = current_total)]
    pub total: MoneyV2,
}

fn current_total(previous: &OrderV1) -> Result<MoneyV2, DecodeError> {
    MoneyV2::try_from(previous.total.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use history_api::{DecodeFailureKind, Versioned};
    use std::error::Error;

    fn read_stored(currency: &str) -> Result<Order, DecodeError> {
        let stored: Versioned<Order> = serde_json::from_str(&format!(
            r#"{{"stable_name":"shop.order.placed","version":1,"payload":{{"total":{{"amount":5,"currency":"{currency}"}}}}}}"#
        ))
        .unwrap();
        Order::from_versioned(stored)
    }

    #[test]
    fn stored_orders_reuse_the_money_conversion() {
        assert_eq!(read_stored("eur").unwrap().total.currency, "EUR");
    }

    #[test]
    fn failed_money_conversion_is_the_source_of_the_order_error() {
        let outer = read_stored("xyz").unwrap_err();
        assert_eq!(outer.kind(), DecodeFailureKind::Upcast);
        assert_eq!(
            outer.to_string(),
            "conversion failed for shop.order.placed at stored version 1 during version 1 to 2"
        );
        let inner = outer.source().unwrap().downcast_ref::<DecodeError>().unwrap();
        assert_eq!(inner.kind(), DecodeFailureKind::Upcast);
        assert_eq!(
            inner.to_string(),
            "conversion failed for shop.money at stored version 1 during version 1 to 2"
        );
        let cause = inner.source().unwrap().downcast_ref::<UnknownCurrency>().unwrap();
        assert_eq!(cause.0, "xyz");
    }
}
"##;

#[test]
fn outer_callback_reuses_the_nested_conversion_and_keeps_its_error() {
    let fixture = Fixture::empty();
    success(&fixture.cli(&["init", "--package", "standalone-history-consumer"]));
    fixture.write(
        "src/lib.rs",
        &format!("use history_api::versioned;\n{MONEY_V1}{ORDER_V1}"),
    );
    success(&fixture.cli(&["freeze", "--package", "standalone-history-consumer"]));
    fixture.write(
        "src/lib.rs",
        &format!("use history_api::{{versioned, DecodeError}};\n{MONEY_V2}{ORDER_V2}"),
    );
    success(&fixture.cargo(&["test", "--lib", "--locked", "--offline"]));
}

#[test]
fn outer_callback_converts_a_version_owned_by_another_crate() {
    let fixture = Fixture::empty();
    let member = fixture.read("Cargo.toml").replace("[workspace]\n", "");
    let member = member.split("[profile.release_child]").next().unwrap();
    fixture.write(
        "money/Cargo.toml",
        &member.replace("standalone-history-consumer", "money"),
    );
    fixture.write(
        "orders/Cargo.toml",
        &member
            .replace("standalone-history-consumer", "orders")
            .replace(
                "[dependencies]\n",
                "[dependencies]\nmoney = { path = \"../money\" }\n",
            ),
    );
    for name in ["money", "orders"] {
        fixture.write(&format!("{name}/build.rs"), &fixture.read("build.rs"));
        fixture.write(&format!("{name}/src/lib.rs"), "");
    }
    fixture.remove("build.rs");
    fixture.remove("src/lib.rs");
    fixture.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"money\", \"orders\"]\nresolver = \"2\"\n",
    );
    success(&fixture.cargo(&["generate-lockfile", "--offline"]));
    for name in ["money", "orders"] {
        success(&fixture.cli(&["init", "--package", name]));
    }
    let imports = "use money::{MoneyV1, MoneyV2};\n#[cfg(test)]\nuse money::UnknownCurrency;\n";
    fixture.write(
        "money/src/lib.rs",
        &format!("use history_api::versioned;\n{MONEY_V1}"),
    );
    fixture.write(
        "orders/src/lib.rs",
        &format!("use history_api::versioned;\nuse money::MoneyV1;\n{ORDER_V1}"),
    );
    for name in ["money", "orders"] {
        success(&fixture.cli(&["freeze", "--package", name]));
    }
    fixture.write(
        "money/src/lib.rs",
        &format!("use history_api::versioned;\n{MONEY_V2}"),
    );
    // Crate b's callback runs crate a's own V1 to V2 step.
    fixture.write(
        "orders/src/lib.rs",
        &format!("use history_api::{{versioned, DecodeError}};\n{imports}{ORDER_V2}"),
    );
    success(&fixture.cargo(&["test", "--lib", "--locked", "--offline"]));
}
