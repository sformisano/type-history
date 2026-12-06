use super::support::{failure, success, text, Fixture, LEDGER};
use serde_json::Value;

const PACKAGE: &str = "standalone-history-consumer";

const SHOP: &str = r#"
use history_api::versioned;

#[versioned(stable_name = "shop.money")]
pub struct Money {
    pub amount: u64,
    pub currency: String,
}

#[versioned(stable_name = "shop.order")]
pub struct Order {
    pub total: MoneyV1,
}
"#;

/// A ledger frozen before nested versions were recorded: the same file without the keyword.
fn strip_recorded_versions(value: &mut Value) -> usize {
    match value {
        Value::Object(object) => {
            let removed = usize::from(object.remove("x-type-history-version").is_some());
            removed
                + object
                    .values_mut()
                    .map(strip_recorded_versions)
                    .sum::<usize>()
        }
        Value::Array(items) => items.iter_mut().map(strip_recorded_versions).sum(),
        _ => 0,
    }
}

#[test]
fn record_nested_brings_an_old_ledger_forward_once() {
    let fixture = Fixture::empty();
    success(&fixture.cli(&["init", "--package", PACKAGE]));
    fixture.write("src/lib.rs", SHOP);
    success(&fixture.cli(&["freeze", "--package", PACKAGE]));
    let fresh = fixture.read(LEDGER);
    let mut old = fixture.ledger();
    assert_eq!(strip_recorded_versions(&mut old), 1);
    fixture.set_ledger(&old);
    let old = fixture.read(LEDGER);

    failure(
        &fixture.cargo(&["build", "--locked", "--offline"]),
        "shop.order V1 field `total` changed its frozen wire shape",
    );
    let check = fixture.cli(&["check", "--package", PACKAGE]);
    failure(
        &check,
        &format!(
            r#"{PACKAGE}: nested_version_unrecorded shop.order V1 $["total"]: expected "no recorded version", actual "shop.money V1"; the frozen entry predates recorded nested versions; run `cargo type-history record-nested --package {PACKAGE}`"#
        ),
    );
    assert_eq!(fixture.read(LEDGER), old);

    let recorded = fixture.cli(&["record-nested", "--package", PACKAGE]);
    success(&recorded);
    assert_eq!(
        String::from_utf8_lossy(&recorded.stdout),
        format!(
            "{PACKAGE}: recorded shop.money V1 in shop.order V1 $[\"total\"]\n{PACKAGE}: nested versions committed and read back\n"
        ),
        "{}",
        text(&recorded)
    );
    assert_eq!(fixture.read(LEDGER), fresh);
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    success(&fixture.cli(&["check", "--package", PACKAGE]));

    let again = fixture.cli(&["record-nested", "--package", PACKAGE]);
    success(&again);
    assert_eq!(
        String::from_utf8_lossy(&again.stdout),
        format!("{PACKAGE}: no field needs a recorded nested version; no-op\n"),
        "{}",
        text(&again)
    );
    assert_eq!(fixture.read(LEDGER), fresh);
}
