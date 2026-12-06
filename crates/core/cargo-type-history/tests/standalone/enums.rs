use super::support::{failure, success, Fixture, LEDGER};

const ENUMS: &str = include_str!("fixtures/enums.rs");

fn fixture() -> Fixture {
    let fixture = Fixture::empty();
    let manifest = fixture.read("Cargo.toml");
    fixture.write(
        "Cargo.toml",
        &manifest.replace(
            "serde_json = \"1.0.149\"",
            "serde_json = \"1.0.149\"\nrmp-serde = \"1.3.1\"",
        ),
    );
    success(&fixture.cargo(&["generate-lockfile", "--offline"]));
    success(&fixture.cli(&["init", "--package", "standalone-history-consumer"]));
    fixture
}

#[test]
fn supported_variants_containers_and_binary_payloads_use_public_versioned_codecs() {
    let fixture = fixture();
    fixture.write("src/lib.rs", ENUMS);
    success(&fixture.cargo(&["test", "--lib", "--locked", "--offline"]));
    success(&fixture.cli(&["freeze", "--package", "standalone-history-consumer"]));
    success(&fixture.cargo(&["test", "--lib", "--locked", "--offline"]));
}

#[test]
fn frozen_enum_edits_fail_with_a_warm_offline_consumer() {
    let fixture = fixture();
    fixture.write("src/lib.rs", ENUMS);
    success(&fixture.cli(&["freeze", "--package", "standalone-history-consumer"]));
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    let ledger = fixture.read(LEDGER);
    for (before, after) in [
        ("pub amount: u32", "pub amount: u64"),
        ("    Idle,", "    Idle,\n    Added,"),
        ("    Count(u32),", ""),
        ("Pair(u32, String)", "Pair(u32, String, u32)"),
        ("pub fixed: [Event; 1]", "pub fixed: [Event; 2]"),
        (
            "amount: u32, note: Option<String>",
            "amount: u32, note: String",
        ),
    ] {
        assert!(ENUMS.contains(before));
        fixture.write("src/lib.rs", &ENUMS.replace(before, after));
        failure(
            &fixture.cargo(&["build", "--locked", "--offline"]),
            "changed its frozen wire shape",
        );
        assert_eq!(fixture.read(LEDGER), ledger);
    }
    fixture.write(
        "src/lib.rs",
        &ENUMS.replace("Record(Details)", "Record { amount: u32 }"),
    );
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    assert_eq!(fixture.read(LEDGER), ledger);

    // Configuration selects a concrete supporting definition before trait resolution.
    // Inactive cfg members are removed by Rust before a derive can inspect them.
    let manifest = fixture.read("Cargo.toml");
    fixture.write(
        "Cargo.toml",
        &manifest.replace("[workspace]", "[features]\nalternate = []\n[workspace]"),
    );
    let configured = format!(
        r#"{}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
pub enum ChoiceAlternate {{ First, Third }}
#[cfg(not(feature = "alternate"))]
pub use ChoiceDefault as Choice;
#[cfg(feature = "alternate")]
pub use ChoiceAlternate as Choice;
"#,
        ENUMS.replace("pub enum Choice {", "pub enum ChoiceDefault {")
    );
    fixture.write("src/lib.rs", &configured);
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    failure(
        &fixture.cargo(&["build", "--locked", "--offline", "--features", "alternate"]),
        "changed its frozen wire shape",
    );
    assert_eq!(fixture.read(LEDGER), ledger);
}

#[test]
fn historical_enum_updates_borrow_the_complete_previous_record() {
    let fixture = fixture();
    fixture.write("src/lib.rs", include_str!("fixtures/enums_v1.rs"));
    success(&fixture.cli(&["freeze", "--package", "standalone-history-consumer"]));
    let source = include_str!("fixtures/enums_v2.rs");
    fixture.write("src/lib.rs", source);
    success(&fixture.cargo(&["test", "--lib", "--locked", "--offline"]));
    success(&fixture.cli(&["freeze", "--package", "standalone-history-consumer"]));
    for (before, after) in [
        ("u64::from(amount)", "0"),
        ("old.currency.clone()", "String::from(\"EUR\")"),
    ] {
        assert!(source.contains(before));
        fixture.write("src/lib.rs", &source.replace(before, after));
        failure(
            &fixture.cargo(&["test", "--lib", "--locked", "--offline"]),
            "assertion `left == right` failed",
        );
    }
    fixture.write("src/lib.rs", source);
    success(&fixture.cargo(&["test", "--lib", "--locked", "--offline"]));
}

#[test]
fn declarations_reject_unsupported_enum_and_record_authoring() {
    let fixture = fixture();
    for (source, expected) in [
        (
            "#[history_api::versioned(stable_name = \"bad\")] enum Bad { One }",
            "history requires a concrete named record",
        ),
        (
            "#[derive(history_api::Schema)] enum Bad<T> { One(T) }",
            "generic",
        ),
        (
            "#[derive(history_api::Schema)] struct Bad();",
            "Schema tuple structs require at least one field",
        ),
        (
            "#[derive(history_api::Schema)] enum Bad {}",
            "Schema requires at least one enum variant",
        ),
        (
            "#[derive(history_api::Schema)] enum Bad { One() }",
            "Schema tuple variants require at least one field",
        ),
        (
            "#[derive(history_api::Schema)] enum Bad { #[history(added_in = v2)] One }",
            "Schema does not support history attributes",
        ),
        (
            "#[derive(history_api::Schema, serde::Serialize)] #[serde(tag = \"kind\")] enum Bad { One }",
            "Schema supports only",
        ),
        (
            "#[derive(history_api::Schema, serde::Serialize)] #[serde(untagged)] enum Bad { One(u32) }",
            "Schema supports only",
        ),
        (
            "#[derive(history_api::Schema, serde::Serialize)] enum Bad { #[serde(rename = \"other\")] One }",
            "Schema supports only",
        ),
        (
            "#[derive(history_api::Schema, serde::Serialize)] enum Bad { One { #[serde(default)] amount: u32 } }",
            "Schema supports only",
        ),
    ] {
        fixture.write("src/lib.rs", source);
        failure(
            &fixture.cargo(&["build", "--locked", "--offline"]),
            expected,
        );
    }
}

// A derive receives the attribute macros below it unexpanded. One of them can
// add Serde attributes after `Schema` has recorded the type's structure.
#[test]
fn schema_rejects_an_attribute_macro_that_expands_after_the_derive() {
    let fixture = fixture();
    fixture.write(
        "../wire-macros/Cargo.toml",
        "[package]\nname='wire-macros'\nversion='0.0.0'\nedition='2021'\n[workspace]\n[lib]\nproc-macro=true\n",
    );
    fixture.write(
        "../wire-macros/src/lib.rs",
        r##"use proc_macro::{TokenStream, TokenTree};

// Add the rename after the remaining attributes, where Serde's derives accept it.
#[proc_macro_attribute]
pub fn uppercase(_: TokenStream, item: TokenStream) -> TokenStream {
    let mut tokens = item.into_iter().collect::<Vec<_>>();
    let mut index = 0;
    while matches!(tokens.get(index), Some(TokenTree::Punct(punct)) if punct.as_char() == '#') {
        index += 2;
    }
    let rename: TokenStream = "#[serde(rename_all = \"UPPERCASE\")]".parse().unwrap();
    tokens.splice(index..index, rename);
    tokens.into_iter().collect()
}

#[proc_macro_attribute]
pub fn unchanged(_: TokenStream, item: TokenStream) -> TokenStream {
    item
}
"##,
    );
    let manifest = fixture.read("Cargo.toml");
    fixture.write(
        "Cargo.toml",
        &manifest.replace(
            "serde_json = \"1.0.149\"",
            "serde_json = \"1.0.149\"\nwire-macros = { path = \"../wire-macros\" }",
        ),
    );
    success(&fixture.cargo(&["generate-lockfile", "--offline"]));
    const DERIVES: &str =
        "#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]";
    for (attributes, expected) in [
        // Below the derive, the rename reaches Serde but not the recorded schema.
        (
            format!("#[derive(history_api::Schema)] #[wire_macros::uppercase] {DERIVES}"),
            "Schema cannot check this type attribute",
        ),
        (
            format!("#[derive(history_api::Schema)] #[wire_macros::unchanged] {DERIVES}"),
            "Schema cannot check this type attribute",
        ),
        // Above the derive, `Schema` receives and rejects the added attribute.
        (
            format!("#[wire_macros::uppercase] #[derive(history_api::Schema)] {DERIVES}"),
            "Schema supports only",
        ),
    ] {
        for item in [
            "pub struct Address { pub city: String }",
            "pub struct Address(pub String, pub u32);",
            "pub enum Address { Known { city: String } }",
        ] {
            fixture.write("src/lib.rs", &format!("{attributes} {item}"));
            failure(
                &fixture.cargo(&["build", "--locked", "--offline"]),
                expected,
            );
        }
    }
    // An attribute macro above the derive expands first, so `Schema` checks its output.
    fixture.write(
        "src/lib.rs",
        &format!(
            r#"#[wire_macros::unchanged]
/// A delivery address.
#[derive(history_api::Schema)]
#[allow(dead_code)]
#[non_exhaustive]
{DERIVES}
#[serde(deny_unknown_fields)]
pub struct Address {{ pub city: String }}

#[history_api::versioned(stable_name = "shop.delivery.address")]
pub struct Delivery {{ pub address: Address }}

#[test]
fn recorded_names_match_stored_names() {{
    let stored = serde_json::to_value(Delivery {{ address: Address {{ city: "Rome".into() }} }}).unwrap();
    assert_eq!(stored, serde_json::json!({{ "address": {{ "city": "Rome" }} }}));
}}
"#
        ),
    );
    success(&fixture.cargo(&["test", "--lib", "--locked", "--offline"]));
}
