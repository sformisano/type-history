use super::support::{failure, success, text, Fixture, LEDGER};
use serde_json::Value;
use std::process::Output;

const PACKAGE: &str = "standalone-history-consumer";

/// The build error's sentence for a frozen field that holds a record without a recorded version.
const UNRECORDED_SENTENCE: &str = "If it holds a history version that the frozen entry does not record, record that version with the frontend's record-nested command instead. ";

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
        &format!("shop.order V1 field `total` changed its frozen wire shape; restore its type/history boundaries and add the next version. {UNRECORDED_SENTENCE}Run the frontend history check for details"),
    );
    let check = fixture.cli(&["check", "--package", PACKAGE]);
    failure(
        &check,
        &format!(
            r#"{PACKAGE}: nested_version_unrecorded shop.order V1 $["total"]: expected "no recorded version", actual "shop.money V1"; the frozen entry records no version for the nested history at this field; run `cargo type-history record-nested --package {PACKAGE}`"#
        ),
    );
    assert_eq!(fixture.read(LEDGER), old);
    // `freeze` and `reset` give the same hint as `check`. A reset compares the
    // other frozen entries, so reopen the nested history.
    let hint = format!(
        "frozen history shape changed: shop.order V1; the frozen entry records no version for the nested history at this field; run `cargo type-history record-nested --package {PACKAGE}`"
    );
    failure(&fixture.cli(&["freeze", "--package", PACKAGE]), &hint);
    let reset = [
        "reset",
        "--package",
        PACKAGE,
        "--type",
        "shop.money",
        "--version",
        "1",
    ];
    failure(&fixture.cli(&reset), &hint);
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

    // A frozen entry never newly records a nested version that is not frozen.
    fixture.write(
        "src/lib.rs",
        &format!("use history_api::versioned;\n{MONEY_V2}{ORDER_V2}"),
    );
    let select = |command: &[&str], name: &str| {
        let mut arguments = command.to_vec();
        arguments.extend(["--package", PACKAGE, "--type", name, "--version", "2"]);
        fixture.cli(&arguments)
    };
    let refused = |output: &Output, command: &str, line: &str| {
        order_refused(output, PACKAGE, command, line);
    };
    let holds = r#"shop.order V2 $["total"] holds shop.money V2, which is not frozen; freeze shop.money V2 first"#;
    refused(&select(&["freeze"], "shop.order"), "freeze", holds);
    assert_eq!(fixture.read(LEDGER), fresh);
    success(&select(&["freeze"], "shop.money"));
    success(&select(&["freeze"], "shop.order"));
    let frozen = fixture.read(LEDGER);
    refused(
        &select(&["reset"], "shop.money"),
        "reset",
        r#"shop.order V2 $["total"] records shop.money V2; reset shop.order V2 first"#,
    );
    assert_eq!(fixture.read(LEDGER), frozen);
    success(&select(&["reset"], "shop.order"));
    success(&select(&["reset"], "shop.money"));
    let reset = fixture.read(LEDGER);
    refused(&select(&["reset", "--undo"], "shop.order"), "reset", holds);
    assert_eq!(fixture.read(LEDGER), reset);
    success(&select(&["reset", "--undo"], "shop.money"));
    success(&select(&["reset", "--undo"], "shop.order"));
    assert_eq!(fixture.read(LEDGER), frozen);

    // A reservation saved before nested versions were recorded cannot be undone;
    // the refusal names the freeze that closes it.
    success(&select(&["reset"], "shop.order"));
    let mut reserved = fixture.ledger();
    assert_eq!(strip_recorded_versions(&mut reserved["shop.order"]["2"]), 1);
    fixture.set_ledger(&reserved);
    let reserved = fixture.read(LEDGER);
    failure(
        &select(&["reset", "--undo"], "shop.order"),
        &format!("cargo-type-history: frozen history shape changed: shop.order V2; the reset reservation records no version for the nested history at this field, so undo cannot restore it; close the reservation with `cargo type-history freeze --package {PACKAGE} --type shop.order --version 2`"),
    );
    assert_eq!(fixture.read(LEDGER), reserved);
    success(&select(&["freeze"], "shop.order"));
    assert_eq!(fixture.read(LEDGER), frozen);
}

/// A `freeze` or `reset` of `package` that wrote nothing because of one freeze-order line.
fn order_refused(output: &Output, package: &str, command: &str, line: &str) {
    assert_eq!(output.status.code(), Some(2), "{}", text(output));
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines = stderr
        .lines()
        .filter(|line| {
            line.starts_with(&format!("{package}: ")) || line.starts_with("cargo-type-history:")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            format!("{package}: {line}"),
            format!("cargo-type-history: {command} wrote nothing; a frozen entry must not record a nested version that is not frozen; follow the lines above, then run it again"),
        ]
    );
}

/// The next `shop.order` version holds `shop.money` V2 and converts stored V1 orders.
const ORDER_V2: &str = r#"
#[versioned(stable_name = "shop.order")]
pub struct Order {
    #[history(updated_in = v2, previous_type = MoneyV1, backfill_fn = adopt)]
    pub total: MoneyV2,
}

fn adopt(previous: &OrderV1) -> Result<MoneyV2, history_api::DecodeError> {
    MoneyV2::try_from(previous.total.clone())
}
"#;

const MONEY_V1: &str = r#"
#[versioned(stable_name = "shop.money")]
pub struct Money {
    pub amount: u64,
    pub currency: String,
}
"#;

/// A second `shop.money` version with the structure of the first.
const MONEY_V2: &str = r#"
#[versioned(stable_name = "shop.money")]
pub struct Money {
    pub amount: u64,
    #[history(updated_in = v2, previous_type = String, backfill_fn = uppercase)]
    pub currency: String,
}

fn uppercase(previous: &MoneyV1) -> Result<String, std::convert::Infallible> {
    Ok(previous.currency.to_ascii_uppercase())
}
"#;

const SCHEMA_IMPORTS: &str =
    "use history_api::{versioned, Schema};\nuse serde::{Deserialize, Serialize};\n";

/// One nested history in every kind of position; `NESTED` is the type the fields name.
const DEPTH: &str = r#"
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
pub struct Wrapped(pub NESTED);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub price: NESTED,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
pub enum Payment {
    Paid(NESTED),
    Pending,
}

#[versioned(stable_name = "shop.order")]
pub struct Order {
    pub maybe: Option<NESTED>,
    pub list: Vec<NESTED>,
    pub pair: [NESTED; 2],
    pub by_name: BTreeMap<String, NESTED>,
    pub tuple: (u8, NESTED),
    pub boxed: Box<NESTED>,
    pub wrapped: Wrapped,
    pub line: Line,
    pub payment: Payment,
}
"#;

const DEPTH_FIELDS: [(&str, &str); 9] = [
    ("boxed", r#"$["boxed"]"#),
    ("by_name", r#"$["by_name"].map_value"#),
    ("line", r#"$["line"]["price"]"#),
    ("list", r#"$["list"].sequence_item"#),
    ("maybe", r#"$["maybe"].option_value"#),
    ("pair", r#"$["pair"].array_item"#),
    ("payment", r#"$["payment"].variant["Paid"].variant_value"#),
    ("tuple", r#"$["tuple"][1]"#),
    ("wrapped", r#"$["wrapped"]"#),
];

const CHANGED_HINT: &str = "Make the field hold the nested version recorded in the frozen entry, by its numbered name and not the current alias; for an intended change, restore the frozen schema and add the next containing-struct version.";

fn depth(money: &str, nested: &str) -> String {
    format!("{SCHEMA_IMPORTS}{money}{}", DEPTH.replace("NESTED", nested))
}

/// Every recorded nested version in one frozen entry, as `field: stable_name Vn`.
fn recorded_versions(ledger: &Value, name: &str, version: &str) -> Vec<String> {
    fn walk(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(object) => {
                if let Some(recorded) = object.get("x-type-history-version") {
                    found.push(format!(
                        "{} V{}",
                        recorded["stable_name"].as_str().unwrap(),
                        recorded["version"]
                    ));
                }
                object.values().for_each(|value| walk(value, found));
            }
            Value::Array(items) => items.iter().for_each(|value| walk(value, found)),
            _ => {}
        }
    }
    let mut lines = Vec::new();
    let schema = &ledger[name][version]["schema"];
    assert!(
        schema.get("x-type-history-version").is_none(),
        "no root keyword"
    );
    for (field, value) in schema["properties"].as_object().unwrap() {
        let mut found = Vec::new();
        walk(value, &mut found);
        lines.extend(
            found
                .into_iter()
                .map(|version| format!("{field}: {version}")),
        );
    }
    lines
}

/// Every finding line of one package in a failed text `check`.
fn findings(output: &Output, package: &str) -> Vec<String> {
    assert_eq!(output.status.code(), Some(2), "{}", text(output));
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| line.starts_with(&format!("{package}: ")))
        .map(str::to_owned)
        .collect()
}

fn stdout_lines(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The refusal lines of a `record-nested` run that wrote nothing.
fn refusals(output: &Output) -> Vec<String> {
    assert_eq!(output.status.code(), Some(2), "{}", text(output));
    assert!(output.stdout.is_empty(), "{}", text(output));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.ends_with("cargo-type-history: record-nested wrote nothing; follow the refusal lines above, then run it again\n"),
        "{stderr}"
    );
    stderr
        .lines()
        .filter(|line| line.contains(": refused"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn nested_history_drift_at_every_depth_needs_the_numbered_version() {
    let fixture = Fixture::empty();
    success(&fixture.cli(&["init", "--package", PACKAGE]));
    fixture.write("src/lib.rs", &depth(MONEY_V1, "Money"));
    success(&fixture.cli(&["freeze", "--package", PACKAGE]));
    let frozen = fixture.read(LEDGER);
    let all_v1 = DEPTH_FIELDS
        .iter()
        .map(|(field, _)| format!("{field}: shop.money V1"))
        .collect::<Vec<_>>();
    assert_eq!(
        recorded_versions(&fixture.ledger(), "shop.order", "1"),
        all_v1
    );
    assert!(recorded_versions(&fixture.ledger(), "shop.money", "1").is_empty());

    // The same ledger written before nested versions were recorded comes forward to this file.
    let mut old = fixture.ledger();
    assert_eq!(strip_recorded_versions(&mut old), 9);
    fixture.set_ledger(&old);
    let recorded = fixture.cli(&["record-nested", "--package", PACKAGE]);
    success(&recorded);
    let mut expected = DEPTH_FIELDS
        .iter()
        .map(|(_, path)| format!("{PACKAGE}: recorded shop.money V1 in shop.order V1 {path}"))
        .collect::<Vec<_>>();
    expected.push(format!(
        "{PACKAGE}: nested versions committed and read back"
    ));
    assert_eq!(stdout_lines(&recorded), expected, "{}", text(&recorded));
    assert_eq!(fixture.read(LEDGER), frozen);

    // The alias now selects a V2 with the same structure.
    fixture.write("src/lib.rs", &depth(MONEY_V2, "Money"));
    let build = fixture.cargo(&["build", "--locked", "--offline"]);
    for (field, _) in DEPTH_FIELDS {
        // `Line` is a `Schema` record, which the frozen entry cannot tell from an unrecorded version.
        let unrecorded = if field == "line" {
            UNRECORDED_SENTENCE
        } else {
            ""
        };
        failure(
            &build,
            &format!("shop.order V1 field `{field}` changed its frozen wire shape; restore its type/history boundaries and add the next version. This field records shop.money V1; if it names the current alias, name that numbered version. {unrecorded}Run the frontend history check for details"),
        );
    }
    assert_eq!(
        findings(&fixture.cli(&["check", "--package", PACKAGE]), PACKAGE),
        DEPTH_FIELDS
            .iter()
            .map(|(_, path)| format!(
                r#"{PACKAGE}: nested_version_changed shop.order V1 {path}: expected "shop.money V1", actual "shop.money V2"; {CHANGED_HINT}"#
            ))
            .collect::<Vec<_>>()
    );
    assert_eq!(fixture.read(LEDGER), frozen);

    // Naming the numbered version everywhere keeps the frozen entry as it is.
    let named = depth(MONEY_V2, "MoneyV1");
    fixture.write("src/lib.rs", &named);
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    success(&fixture.cli(&["check", "--package", PACKAGE]));
    assert_eq!(fixture.read(LEDGER), frozen);

    // Adopt V2 in one field of the next order version through the generated `TryFrom`.
    let adopted = named.replace(
        "pub struct Order {\n    pub maybe: Option<MoneyV1>,",
        "pub struct Order {\n    #[history(updated_in = v2, previous_type = Option<MoneyV1>, backfill_fn = adopt)]\n    pub maybe: Option<MoneyV2>,",
    ) + "
fn adopt(previous: &OrderV1) -> Result<Option<MoneyV2>, history_api::DecodeError> {
    previous.maybe.clone().map(MoneyV2::try_from).transpose()
}
";
    assert_ne!(adopted, named);
    fixture.write("src/lib.rs", &adopted);
    success(&fixture.cli(&["freeze", "--package", PACKAGE]));
    let ledger = fixture.ledger();
    assert_eq!(recorded_versions(&ledger, "shop.order", "1"), all_v1);
    let next = DEPTH_FIELDS
        .iter()
        .map(|(field, _)| {
            let money = if *field == "maybe" { 2 } else { 1 };
            format!("{field}: shop.money V{money}")
        })
        .collect::<Vec<_>>();
    assert_eq!(recorded_versions(&ledger, "shop.order", "2"), next);
    assert!(ledger["shop.money"]["2"].is_object());
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    success(&fixture.cli(&["check", "--package", PACKAGE]));
}

/// `total` matches two `shop.money` versions; `payment` holds the only `shop.card` version.
const AMBIGUOUS: &str = r#"
#[versioned(stable_name = "shop.card")]
pub struct Card {
    pub last4: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
pub enum Payment {
    Paid(CardV1),
    Pending,
}

#[versioned(stable_name = "shop.order")]
pub struct Order {
    pub total: MoneyV1,
    pub payment: Payment,
}
"#;

const TOTAL: &str = r#"shop.order V1 $["total"]"#;
const PAID: &str = r#"shop.order V1 $["payment"].variant["Paid"].variant_value"#;

fn record_nested(fixture: &Fixture, package: &str, choices: &[&str]) -> Output {
    let mut arguments = vec!["record-nested", "--package", package];
    for choice in choices {
        arguments.extend(["--choose", choice]);
    }
    fixture.cli(&arguments)
}

#[test]
fn record_nested_decides_old_ledgers_all_or_nothing() {
    let fixture = Fixture::empty();
    success(&fixture.cli(&["init", "--package", PACKAGE]));
    fixture.write(
        "src/lib.rs",
        &format!("{SCHEMA_IMPORTS}{MONEY_V1}{AMBIGUOUS}"),
    );
    success(&fixture.cli(&["freeze", "--package", PACKAGE]));
    let fresh = fixture.read(LEDGER);
    // The draft V2 counts as a match too.
    fixture.write(
        "src/lib.rs",
        &format!("{SCHEMA_IMPORTS}{MONEY_V2}{AMBIGUOUS}"),
    );
    let mut old = fixture.ledger();
    assert_eq!(strip_recorded_versions(&mut old), 2);
    fixture.set_ledger(&old);
    let old = fixture.read(LEDGER);
    fixture.write("../old.json", &old);

    // The old `Paid(CardV1)` reads like a record variant, yet it is an unrecorded version.
    let hint = format!("the frozen entry records no version for the nested history at this field; run `cargo type-history record-nested --package {PACKAGE}`");
    assert_eq!(
        findings(&fixture.cli(&["check", "--package", PACKAGE]), PACKAGE),
        [
            format!(
                r#"{PACKAGE}: nested_version_unrecorded {PAID}: expected "no recorded version", actual "shop.card V1"; {hint}"#
            ),
            format!(
                r#"{PACKAGE}: nested_version_unrecorded {TOTAL}: expected "no recorded version", actual "shop.money V1"; {hint}"#
            ),
        ]
    );
    failure(
        &fixture.cli(&["import", "--package", PACKAGE, "--from", "../old.json"]),
        &format!("this file records no version (`x-type-history-version`) for a nested history that the source holds; import it with the Type History release and the source that wrote it, then upgrade and run `cargo type-history record-nested --package {PACKAGE}`"),
    );
    assert_eq!(fixture.read(LEDGER), old);

    // `payment` alone is decidable, but the run writes all fields or none.
    let choose_v1 = format!("{TOTAL}=shop.money V1");
    let choose_v2 = format!("{TOTAL}=shop.money V2");
    let stray = r#"shop.order V1 $["missing"]=shop.money V1"#;
    for (choices, expected) in [
        (
            vec![],
            format!("{PACKAGE}: refused {TOTAL}: shop.money V1 and shop.money V2 have this field's frozen structure, and only you know which one wrote the stored records; the source names shop.money V1 here; if that version wrote them, add --choose '{choose_v1}'; if another one did, name it at this field in the source first, then run record-nested again with its --choose"),
        ),
        (
            vec![choose_v2.as_str()],
            format!("{PACKAGE}: refused {TOTAL}: the source names shop.money V1 here, not the chosen shop.money V2; name shop.money V2 at this field in the source first, then run record-nested again with the same --choose"),
        ),
        (
            vec![choose_v1.as_str(), stray],
            format!(r#"{PACKAGE}: refused --choose '{stray}': shop.order V1 $["missing"] does not need a recorded nested version; `cargo type-history check --package {PACKAGE}` lists the fields that do"#),
        ),
    ] {
        assert_eq!(refusals(&record_nested(&fixture, PACKAGE, &choices)), [expected]);
        assert_eq!(fixture.read(LEDGER), old);
        let mut files = std::fs::read_dir(fixture.root().join("type-history"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>();
        files.sort();
        assert_eq!(files, [".schemas.lock", "schemas.json"]);
        let lock = std::fs::File::open(fixture.root().join("type-history/.schemas.lock")).unwrap();
        lock.try_lock().expect("a refused run releases the package lock");
    }

    let recorded = record_nested(&fixture, PACKAGE, &[&choose_v1]);
    success(&recorded);
    assert_eq!(
        stdout_lines(&recorded),
        [
            format!("{PACKAGE}: recorded shop.card V1 in {PAID}"),
            format!("{PACKAGE}: recorded shop.money V1 in {TOTAL}"),
            format!("{PACKAGE}: nested versions committed and read back"),
        ]
    );
    assert_eq!(fixture.read(LEDGER), fresh);
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    success(&fixture.cli(&["check", "--package", PACKAGE]));
    // The old file over the recorded ledger differs only by the keyword.
    failure(
        &fixture.cli(&["import", "--package", PACKAGE, "--from", "../old.json"]),
        &format!("this file records no version (`x-type-history-version`) for a nested history that the source holds; import it with the Type History release and the source that wrote it, then upgrade and run `cargo type-history record-nested --package {PACKAGE}`"),
    );
    assert_eq!(fixture.read(LEDGER), fresh);

    // An unrecorded released ledger keeps failing until the recorded ledger is the baseline.
    let released = [
        "check",
        "--package",
        PACKAGE,
        "--released-baseline",
        "../old.json",
    ];
    let baseline = "the released ledger records no version for the nested history at this field; record, review, then use the recorded ledger as the baseline";
    assert_eq!(
        findings(&fixture.cli(&released), PACKAGE),
        [
            format!(
                r#"{PACKAGE}: nested_version_unrecorded {PAID}: expected "no recorded version", actual "shop.card V1"; {baseline}"#
            ),
            format!(
                r#"{PACKAGE}: nested_version_unrecorded {TOTAL}: expected "no recorded version", actual "shop.money V1"; {baseline}"#
            ),
        ]
    );
    fixture.write("../old.json", &fresh);
    success(&fixture.cli(&released));

    // Reset and undo keep the recorded versions of an entry that nests histories.
    let selected = [
        "--package",
        PACKAGE,
        "--type",
        "shop.order",
        "--version",
        "1",
    ];
    success(&fixture.cli(&[&["reset"], &selected[..]].concat()));
    let reserved = fixture.ledger();
    assert_eq!(reserved["shop.order"]["1"]["reset_draft"], true);
    assert_eq!(
        reserved["shop.order"]["1"]["schema"],
        serde_json::from_str::<Value>(&fresh).unwrap()["shop.order"]["1"]["schema"]
    );
    success(&fixture.cli(&[&["reset", "--undo"], &selected[..]].concat()));
    assert_eq!(fixture.read(LEDGER), fresh);
}

const ORDER: &str = r#"
#[versioned(stable_name = "shop.order")]
pub struct Order {
    pub total: MONEY,
}
"#;

#[test]
fn a_schema_record_that_becomes_a_history_is_recorded_before_it_is_frozen() {
    let fixture = Fixture::empty();
    success(&fixture.cli(&["init", "--package", PACKAGE]));
    let record = r#"
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
#[serde(deny_unknown_fields)]
pub struct Money {
    pub amount: u64,
    pub currency: String,
}
"#;
    fixture.write(
        "src/lib.rs",
        &format!(
            "{SCHEMA_IMPORTS}{record}{}",
            ORDER.replace("MONEY", "Money")
        ),
    );
    success(&fixture.cli(&["freeze", "--package", PACKAGE]));
    let mut before = fixture.ledger();
    assert_eq!(strip_recorded_versions(&mut before), 0);

    fixture.write(
        "src/lib.rs",
        &format!(
            "use history_api::versioned;\n{MONEY_V1}{}",
            ORDER.replace("MONEY", "MoneyV1")
        ),
    );
    let build = fixture.cargo(&["build", "--locked", "--offline"]);
    failure(
        &build,
        &format!("shop.order V1 field `total` changed its frozen wire shape; restore its type/history boundaries and add the next version. {UNRECORDED_SENTENCE}Run the frontend history check for details"),
    );
    assert!(
        !text(&build).contains("This field records"),
        "{}",
        text(&build)
    );
    assert_eq!(
        findings(&fixture.cli(&["check", "--package", PACKAGE]), PACKAGE),
        [format!(
            r#"{PACKAGE}: nested_version_unrecorded {TOTAL}: expected "no recorded version", actual "shop.money V1"; the frozen entry records no version for the nested history at this field; run `cargo type-history record-nested --package {PACKAGE}`"#
        )]
    );

    let recorded = record_nested(&fixture, PACKAGE, &[]);
    success(&recorded);
    assert_eq!(
        stdout_lines(&recorded),
        [
            format!("{PACKAGE}: recorded shop.money V1 in {TOTAL} (not yet frozen)"),
            format!("{PACKAGE}: nested versions committed and read back"),
        ]
    );
    let mut after = fixture.ledger();
    assert!(after.get("shop.money").is_none());
    assert_eq!(
        recorded_versions(&after, "shop.order", "1"),
        ["total: shop.money V1"]
    );
    assert_eq!(strip_recorded_versions(&mut after), 1);
    assert_eq!(after, before, "only the keyword changed");

    success(&fixture.cli(&["freeze", "--package", PACKAGE]));
    assert!(fixture.ledger()["shop.money"]["1"].is_object());
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    success(&fixture.cli(&["check", "--package", PACKAGE]));
}

/// Crate b's next order version: stored V1 orders convert crate a's V1 money.
const ORDERS_V2: &str = r##"
use history_api::{versioned, DecodeError};
use money::{MoneyV1, MoneyV2};

#[versioned(stable_name = "shop.order")]
pub struct Order {
    #[history(updated_in = v2, previous_type = MoneyV1, backfill_fn = adopt)]
    pub total: MoneyV2,
}

fn adopt(previous: &OrderV1) -> Result<MoneyV2, DecodeError> {
    MoneyV2::try_from(previous.total.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use history_api::Versioned;

    #[test]
    fn a_stored_v1_order_reads_the_converted_money() {
        let stored: Versioned<Order> = serde_json::from_str(
            r#"{"stable_name":"shop.order","version":1,"payload":{"total":{"amount":5,"currency":"eur"}}}"#,
        )
        .unwrap();
        assert_eq!(Order::from_versioned(stored).unwrap().total.currency, "EUR");
    }
}
"##;

fn cross_package_fixture() -> Fixture {
    let fixture = Fixture::empty();
    let member = fixture.read("Cargo.toml").replace("[workspace]\n", "");
    let member = member.split("[profile.release_child]").next().unwrap();
    fixture.write("money/Cargo.toml", &member.replace(PACKAGE, "money"));
    fixture.write(
        "orders/Cargo.toml",
        &member.replace(PACKAGE, "orders").replace(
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
    fixture
}

#[test]
fn a_version_owned_by_another_crate_is_compared_and_recorded() {
    let fixture = cross_package_fixture();
    let orders = |money: &str| {
        format!(
            "use history_api::versioned;\n{}",
            ORDER.replace("MONEY", money)
        )
    };
    let ledger = "orders/type-history/schemas.json";
    fixture.write(
        "money/src/lib.rs",
        &format!("use history_api::versioned;\n{MONEY_V1}"),
    );
    fixture.write("orders/src/lib.rs", &orders("money::MoneyV1"));
    // Crate a's ledger is still empty: crate b cannot freeze first.
    let empty = fixture.read(ledger);
    order_refused(
        &fixture.cli(&["freeze", "--package", "orders"]),
        "orders",
        "freeze",
        r#"shop.order V1 $["total"] holds shop.money V1, which is not frozen in package money; freeze shop.money V1 there first"#,
    );
    assert_eq!(fixture.read(ledger), empty);
    for name in ["money", "orders"] {
        success(&fixture.cli(&["freeze", "--package", name]));
    }
    let fresh = fixture.read(ledger);
    assert_eq!(
        recorded_versions(&serde_json::from_str(&fresh).unwrap(), "shop.order", "1"),
        ["total: shop.money V1"]
    );

    // Crate a gains a same-structure V2: the numbered version still passes.
    fixture.write(
        "money/src/lib.rs",
        &format!("use history_api::versioned;\n{MONEY_V2}"),
    );
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    success(&fixture.cli(&["check", "--package", "orders"]));

    // The alias now selects crate a's V2 in crate b's frozen entry.
    fixture.write("orders/src/lib.rs", &orders("money::Money"));
    failure(
        &fixture.cargo(&["build", "--locked", "--offline"]),
        "shop.order V1 field `total` changed its frozen wire shape; restore its type/history boundaries and add the next version. This field records shop.money V1; if it names the current alias, name that numbered version. Run the frontend history check for details",
    );
    let changed = format!(
        r#"orders: nested_version_changed {TOTAL}: expected "shop.money V1", actual "shop.money V2"; {CHANGED_HINT}"#
    );
    assert_eq!(
        findings(&fixture.cli(&["check", "--package", "orders"]), "orders"),
        std::slice::from_ref(&changed)
    );
    let workspace = fixture.cli(&["check"]);
    assert_eq!(findings(&workspace, "orders"), [changed]);
    assert_eq!(
        stdout_lines(&workspace),
        ["money: frozen history schemas match; ordinary development drafts remain drafts"]
    );
    assert_eq!(fixture.read(ledger), fresh);

    // Crate b cannot freeze an order version that holds crate a's draft V2.
    fixture.write("orders/src/lib.rs", ORDERS_V2);
    let draft = r#"shop.order V2 $["total"] holds shop.money V2, which is not frozen in package money; freeze shop.money V2 there first"#;
    order_refused(
        &fixture.cli(&["freeze", "--package", "orders"]),
        "orders",
        "freeze",
        draft,
    );
    assert_eq!(fixture.read(ledger), fresh);
    fixture.write("orders/src/lib.rs", &orders("money::Money"));

    // Crate a freezes its V2. An old ledger in crate b is decided by crate a's
    // ledger, which now holds two versions with the frozen structure.
    success(&fixture.cli(&["freeze", "--package", "money"]));
    let mut old = serde_json::from_str(&fresh).unwrap();
    assert_eq!(strip_recorded_versions(&mut old), 1);
    fixture.write(ledger, &serde_json::to_string_pretty(&old).unwrap());
    let old = fixture.read(ledger);
    let choose_v1 = format!("{TOTAL}=shop.money V1");
    let ambiguous = |named: u32| {
        vec![format!(
            "orders: refused {TOTAL}: shop.money V1 and shop.money V2 have this field's frozen structure, and only you know which one wrote the stored records; the source names shop.money V{named} here; if that version wrote them, add --choose '{TOTAL}=shop.money V{named}'; if another one did, name it at this field in the source first, then run record-nested again with its --choose"
        )]
    };
    assert_eq!(
        refusals(&record_nested(&fixture, "orders", &[])),
        ambiguous(2)
    );
    assert_eq!(fixture.read(ledger), old);

    // The stored orders were written with V1: the next order version names V1
    // as its previous type and converts through crate a's `TryFrom`.
    fixture.write("orders/src/lib.rs", ORDERS_V2);
    assert_eq!(
        refusals(&record_nested(&fixture, "orders", &[])),
        ambiguous(1)
    );
    assert_eq!(fixture.read(ledger), old);
    let recorded = record_nested(&fixture, "orders", &[&choose_v1]);
    success(&recorded);
    assert_eq!(
        stdout_lines(&recorded),
        [
            format!("orders: recorded shop.money V1 in {TOTAL}"),
            "orders: nested versions committed and read back".to_owned(),
        ]
    );
    assert_eq!(fixture.read(ledger), fresh);
    success(&fixture.cargo(&[
        "test",
        "--package",
        "orders",
        "--lib",
        "--locked",
        "--offline",
    ]));
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    success(&fixture.cli(&["check"]));

    // With crate a's V2 frozen, crate b freezes its V2, and crate a cannot
    // reset the money version that crate b's frozen entry records.
    success(&fixture.cli(&["freeze", "--package", "orders"]));
    assert_eq!(
        recorded_versions(
            &serde_json::from_str(&fixture.read(ledger)).unwrap(),
            "shop.order",
            "2"
        ),
        ["total: shop.money V2"]
    );
    let money = fixture.read("money/type-history/schemas.json");
    order_refused(
        &fixture.cli(&[
            "reset",
            "--package",
            "money",
            "--type",
            "shop.money",
            "--version",
            "2",
        ]),
        "money",
        "reset",
        r#"package orders: shop.order V2 $["total"] records shop.money V2; reset shop.order V2 in orders first"#,
    );
    assert_eq!(fixture.read("money/type-history/schemas.json"), money);
}

/// The source that release 0.3.4 of cargo-type-history froze into the ledger below.
const RELEASED_SOURCE: &str = include_str!("fixtures/nested-0.3.4.rs");
/// A ledger written by release 0.3.4, which recorded no nested versions.
const RELEASED_LEDGER: &str = include_str!("fixtures/nested-ledger-0.3.4.json");

#[test]
fn record_nested_reports_a_draft_in_an_empty_dependency_ledger() {
    let fixture = cross_package_fixture();
    let dependency = "money/type-history/schemas.json";
    let ledger = "orders/type-history/schemas.json";
    let empty = fixture.read(dependency);
    fixture.write(
        "money/src/lib.rs",
        &format!("use history_api::versioned;\n{MONEY_V1}"),
    );
    fixture.write(
        "orders/src/lib.rs",
        &RELEASED_SOURCE.replace(MONEY_V1.trim(), "use money::Money;"),
    );
    let mut legacy: Value = serde_json::from_str(RELEASED_LEDGER).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("shop.money")
        .unwrap();
    let legacy = serde_json::to_string_pretty(&legacy).unwrap();
    fixture.write(ledger, &legacy);

    failure(
        &record_nested(&fixture, "orders", &[]),
        "no readable ledger of this or another package defines shop.money",
    );
    assert_eq!(fixture.read(ledger), legacy);
    let fields = [
        r#"shop.order V1 $["boxed"].option_value"#,
        r#"shop.order V1 $["lines"].sequence_item["price"]"#,
        r#"shop.order V1 $["maybe"].option_value"#,
    ];
    let choices = fields.map(|field| format!("{field}=shop.money V1"));
    let output = record_nested(&fixture, "orders", &choices.each_ref().map(String::as_str));
    success(&output);
    let mut expected = fields
        .map(|field| format!("orders: recorded shop.money V1 in {field} (not yet frozen)"))
        .to_vec();
    expected.push("orders: nested versions committed and read back".to_owned());
    assert_eq!(stdout_lines(&output), expected);
    assert_eq!(fixture.read(dependency), empty);
    let mut recorded: Value = serde_json::from_str(&fixture.read(ledger)).unwrap();
    assert_eq!(strip_recorded_versions(&mut recorded), 3);
    assert_eq!(recorded, serde_json::from_str::<Value>(&legacy).unwrap());

    let strict_check = || {
        fixture.cargo_env(
            &["check", "--package", "orders", "--locked", "--offline"],
            &[("TYPE_HISTORY_REQUIRE_FROZEN", Some("1"))],
        )
    };
    failure(&strict_check(), "shop.money V1 is a draft");
    success(&fixture.cli(&["freeze", "--package", "money"]));
    success(&strict_check());
}

#[test]
fn a_ledger_written_by_release_0_3_4_is_recorded_once() {
    let fixture = Fixture::empty();
    success(&fixture.cli(&["init", "--package", PACKAGE]));
    fixture.write("src/lib.rs", RELEASED_SOURCE);
    success(&fixture.cli(&["freeze", "--package", PACKAGE]));
    let fresh = fixture.read(LEDGER);
    fixture.write(LEDGER, RELEASED_LEDGER);

    let build = fixture.cargo(&["build", "--locked", "--offline"]);
    for field in ["boxed", "lines", "maybe"] {
        failure(
            &build,
            &format!("shop.order V1 field `{field}` changed its frozen wire shape; restore its type/history boundaries and add the next version. {UNRECORDED_SENTENCE}Run the frontend history check for details"),
        );
    }
    let recorded = record_nested(&fixture, PACKAGE, &[]);
    success(&recorded);
    assert_eq!(
        stdout_lines(&recorded),
        [
            format!(
                r#"{PACKAGE}: recorded shop.money V1 in shop.order V1 $["boxed"].option_value"#
            ),
            format!(
                r#"{PACKAGE}: recorded shop.money V1 in shop.order V1 $["lines"].sequence_item["price"]"#
            ),
            format!(
                r#"{PACKAGE}: recorded shop.money V1 in shop.order V1 $["maybe"].option_value"#
            ),
            format!("{PACKAGE}: nested versions committed and read back"),
        ],
        "{}",
        text(&recorded)
    );
    assert_eq!(fixture.read(LEDGER), fresh);
    success(&fixture.cargo(&["build", "--locked", "--offline"]));
    assert_eq!(
        stdout_lines(&record_nested(&fixture, PACKAGE, &[])),
        [format!(
            "{PACKAGE}: no field needs a recorded nested version; no-op"
        )]
    );
    assert_eq!(fixture.read(LEDGER), fresh);
}
