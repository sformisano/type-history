use super::{only_keyword_changed, record_candidate, Recording};
use crate::contract::STANDALONE;
use crate::options::{parse, NestedChoice};
use serde_json::json;
use std::collections::BTreeMap;
use std::ffi::OsString;
use type_history_codegen::json_schema::JsonSchemaDocument;
use type_history_codegen::ledger::{HistoryLedger, SchemaIdentity, Snapshot};
use type_history_core::resolved::{
    FieldPresence, SchemaField, SchemaShape, SchemaVariant, SchemaVariantShape,
};

type Ledger = HistoryLedger<bool>;

const TOTAL: &str = r#"shop.order V1 $["total"]"#;

fn field(name: &str, schema: SchemaShape) -> SchemaField {
    SchemaField {
        name: name.to_owned(),
        presence: FieldPresence::Required,
        schema,
    }
}
fn record(fields: Vec<SchemaField>) -> SchemaShape {
    SchemaShape::Record { fields }
}
fn money() -> SchemaShape {
    record(vec![
        field("amount", SchemaShape::U64),
        field("currency", SchemaShape::String),
    ])
}
fn wide_money() -> SchemaShape {
    record(vec![
        field("amount", SchemaShape::U64),
        field("currency", SchemaShape::String),
        field("scale", SchemaShape::U8),
    ])
}
fn version(name: &str, number: u32, value: SchemaShape) -> SchemaShape {
    SchemaShape::Version {
        stable_name: name.to_owned(),
        version: number,
        value: Box::new(value),
    }
}
fn order(total: SchemaShape) -> SchemaShape {
    record(vec![field("total", total)])
}
fn ledger(entries: &[(&str, u32, SchemaShape)]) -> Ledger {
    let identity = SchemaIdentity::new(STANDALONE.schema_id_prefix);
    let mut map: BTreeMap<String, BTreeMap<u32, Snapshot<bool>>> = BTreeMap::new();
    for (name, number, shape) in entries {
        map.entry((*name).to_owned()).or_default().insert(
            *number,
            Snapshot {
                metadata: false,
                schema: JsonSchemaDocument::from_shape(
                    &shape.clone().normalized(),
                    &identity.schema_id(name),
                ),
                reset_draft: false,
            },
        );
    }
    HistoryLedger::from_entries(map, identity).unwrap()
}
fn choices(arguments: &[&str]) -> Vec<NestedChoice> {
    let mut all = vec!["record-nested", "--package", "shop"];
    for argument in arguments {
        all.extend(["--choose", argument]);
    }
    parse(all.into_iter().map(OsString::from), &STANDALONE)
        .unwrap()
        .unwrap()
        .choose
}
fn run(saved: &Ledger, observed: &Ledger, arguments: &[&str]) -> Recording<bool> {
    record_candidate(saved, observed, &choices(arguments), &STANDALONE, "shop").unwrap()
}
fn recorded(recording: Recording<bool>) -> (Ledger, Vec<String>) {
    match recording {
        Recording::Recorded(candidate, lines) => (candidate, lines),
        other => panic!("expected a recording, got {other:?}"),
    }
}
fn refused(recording: Recording<bool>) -> Vec<String> {
    match recording {
        Recording::Refused(lines) => lines,
        other => panic!("expected a refusal, got {other:?}"),
    }
}
fn entry<'a>(ledger: &'a Ledger, name: &str, number: u32) -> &'a JsonSchemaDocument {
    &ledger.snapshot(name, number).unwrap().schema
}

#[test]
fn a_unique_frozen_match_is_recorded_and_only_the_keyword_changes() {
    let saved = ledger(&[
        ("shop.money", 1, money()),
        ("shop.order", 1, order(money())),
    ]);
    let observed = ledger(&[
        ("shop.money", 1, money()),
        ("shop.money", 2, wide_money()),
        ("shop.order", 1, order(version("shop.money", 1, money()))),
    ]);
    let (candidate, lines) = recorded(run(&saved, &observed, &[]));
    assert_eq!(lines, [format!("recorded shop.money V1 in {TOTAL}")]);
    assert_eq!(
        entry(&candidate, "shop.order", 1),
        entry(&observed, "shop.order", 1)
    );
    assert_eq!(
        entry(&candidate, "shop.money", 1),
        entry(&saved, "shop.money", 1)
    );
    // The unfrozen V2 stays a draft: recording never freezes another version.
    assert!(candidate.snapshot("shop.money", 2).is_none());
    let mut old = entry(&saved, "shop.order", 1).as_value().clone();
    old["properties"]["total"]["x-type-history-version"] =
        json!({"stable_name": "shop.money", "version": 1});
    assert_eq!(&old, entry(&candidate, "shop.order", 1).as_value());
}

#[test]
fn an_unfrozen_single_match_is_recorded_and_marked() {
    let saved = ledger(&[("shop.order", 1, order(money()))]);
    let observed = ledger(&[
        ("shop.money", 1, money()),
        ("shop.order", 1, order(version("shop.money", 1, money()))),
    ]);
    let (_, lines) = recorded(run(&saved, &observed, &[]));
    assert_eq!(
        lines,
        [format!(
            "recorded shop.money V1 in {TOTAL} (not yet frozen)"
        )]
    );
}

#[test]
fn several_matches_need_a_choice_that_the_source_names() {
    let saved = ledger(&[
        ("shop.money", 1, money()),
        ("shop.money", 2, money()),
        ("shop.order", 1, order(money())),
    ]);
    let observed = ledger(&[
        ("shop.money", 1, money()),
        ("shop.money", 2, money()),
        ("shop.order", 1, order(version("shop.money", 2, money()))),
    ]);
    assert_eq!(
        refused(run(&saved, &observed, &[])),
        [format!(
            r#"shop: refused {TOTAL}: shop.money V1 and shop.money V2 have this field's frozen structure, and only you know which one wrote the stored records; make the source name that version at this field (it now names shop.money V2), then add --choose '{TOTAL}=shop.money V1' or --choose '{TOTAL}=shop.money V2'"#
        )]
    );
    let (candidate, lines) = recorded(run(&saved, &observed, &[&format!("{TOTAL}=shop.money V2")]));
    assert_eq!(lines, [format!("recorded shop.money V2 in {TOTAL}")]);
    assert_eq!(
        entry(&candidate, "shop.order", 1),
        entry(&observed, "shop.order", 1)
    );
    assert_eq!(
        refused(run(&saved, &observed, &[&format!("{TOTAL}=shop.money V1")])),
        [format!(
            "shop: refused {TOTAL}: the source names shop.money V2 here, not the chosen shop.money V1; name shop.money V1 at this field in the source first, then run record-nested again with the same --choose"
        )]
    );
    assert_eq!(
        refused(run(&saved, &observed, &[&format!("{TOTAL}=shop.money V3")])),
        [format!(
            "shop: refused {TOTAL}: shop.money V3 does not have this field's frozen structure; choose shop.money V1 or shop.money V2"
        )]
    );
    assert_eq!(
        refused(run(&saved, &observed, &[&format!("{TOTAL}=shop.tax V2")])),
        [format!(
            "shop: refused {TOTAL}: --choose names shop.tax, but the source holds shop.money at this field; use --choose '{TOTAL}=shop.money V2'"
        )]
    );
}

#[test]
fn a_history_of_another_package_needs_the_version_the_source_names() {
    let saved = ledger(&[("shop.order", 1, order(money()))]);
    let observed = ledger(&[("shop.order", 1, order(version("bank.money", 2, money())))]);
    assert_eq!(
        refused(run(&saved, &observed, &[])),
        [format!(
            "shop: refused {TOTAL}: bank.money belongs to another package, so record-nested cannot compare its versions; if the stored records were written with bank.money V2, which the source names here, add --choose '{TOTAL}=bank.money V2'"
        )]
    );
    let (candidate, lines) = recorded(run(&saved, &observed, &[&format!("{TOTAL}=bank.money V2")]));
    assert_eq!(lines, [format!("recorded bank.money V2 in {TOTAL}")]);
    assert_eq!(candidate, observed);
    assert_eq!(
        refused(run(&saved, &observed, &[&format!("{TOTAL}=bank.money V1")])),
        [format!(
            "shop: refused {TOTAL}: the source names bank.money V2 here, not the chosen bank.money V1; name bank.money V1 at this field in the source first, then run record-nested again with the same --choose"
        )]
    );
}

#[test]
fn a_field_whose_structure_also_differs_is_refused() {
    let saved = ledger(&[
        ("shop.money", 1, money()),
        ("shop.order", 1, order(money())),
    ]);
    let observed = ledger(&[
        ("shop.money", 1, money()),
        ("shop.money", 2, wide_money()),
        (
            "shop.order",
            1,
            order(version("shop.money", 2, wide_money())),
        ),
    ]);
    let refusal = format!(
        "shop: refused {TOTAL}: its frozen structure differs from shop.money V2, which the source names here, and matches shop.money V1; name the version that wrote the stored records at this field in the source, then run record-nested again"
    );
    assert_eq!(
        refused(run(&saved, &observed, &[])),
        std::slice::from_ref(&refusal)
    );
    // A choice never overrides the structure.
    assert_eq!(
        refused(run(&saved, &observed, &[&format!("{TOTAL}=shop.money V1")])),
        [refusal]
    );
    let unknown = ledger(&[(
        "shop.order",
        1,
        order(version("bank.money", 1, wide_money())),
    )]);
    assert_eq!(
        refused(run(&saved, &unknown, &[])),
        [format!(
            "shop: refused {TOTAL}: its frozen structure also differs from bank.money V1, which the source names here; run `cargo type-history check --package shop`, restore the frozen structure, then run record-nested again"
        )]
    );
}

#[test]
fn a_history_nested_inside_a_nested_history_is_recorded_at_both_depths() {
    let tax = || record(vec![field("rate", SchemaShape::U16)]);
    let money_with = |tax| record(vec![field("amount", SchemaShape::U64), field("tax", tax)]);
    let saved = ledger(&[
        ("shop.money", 1, money_with(tax())),
        ("shop.order", 1, order(money_with(tax()))),
    ]);
    let recorded_tax = || version("shop.tax", 1, tax());
    let observed = ledger(&[
        ("shop.tax", 1, tax()),
        ("shop.money", 1, money_with(recorded_tax())),
        (
            "shop.order",
            1,
            order(version("shop.money", 1, money_with(recorded_tax()))),
        ),
    ]);
    let (candidate, lines) = recorded(run(&saved, &observed, &[]));
    assert_eq!(
        lines,
        [
            r#"recorded shop.tax V1 in shop.money V1 $["tax"] (not yet frozen)"#.to_owned(),
            format!("recorded shop.money V1 in {TOTAL}"),
            r#"recorded shop.tax V1 in shop.order V1 $["total"]["tax"] (not yet frozen)"#
                .to_owned(),
        ]
    );
    for name in ["shop.money", "shop.order"] {
        assert_eq!(entry(&candidate, name, 1), entry(&observed, name, 1));
    }
}

#[test]
fn an_old_record_variant_payload_is_recorded_as_a_nested_version() {
    let payment = |paid| {
        record(vec![field(
            "payment",
            SchemaShape::Enum {
                variants: vec![SchemaVariant {
                    name: "Paid".to_owned(),
                    shape: paid,
                }],
            },
        )])
    };
    let SchemaShape::Record { fields } = money() else {
        unreachable!()
    };
    let saved = ledger(&[
        ("shop.money", 1, money()),
        (
            "shop.order",
            1,
            payment(SchemaVariantShape::Record { fields }),
        ),
    ]);
    let observed = ledger(&[
        ("shop.money", 1, money()),
        (
            "shop.order",
            1,
            payment(SchemaVariantShape::Newtype {
                schema: Box::new(version("shop.money", 1, money())),
            }),
        ),
    ]);
    let (candidate, lines) = recorded(run(&saved, &observed, &[]));
    assert_eq!(
        lines,
        [r#"recorded shop.money V1 in shop.order V1 $["payment"].variant["Paid"].variant_value"#]
    );
    assert_eq!(candidate, observed);
}

#[test]
fn the_rewrite_guard_accepts_only_the_keyword() {
    let old = json!({"type": "object", "properties": {"total": {"type": "object", "required": ["amount"]}}});
    let mut new = old.clone();
    new["properties"]["total"]["x-type-history-version"] =
        json!({"stable_name": "shop.money", "version": 1});
    assert!(only_keyword_changed(&old, &new));
    new["properties"]["total"]["required"] = json!([]);
    assert!(!only_keyword_changed(&old, &new));
}

#[test]
fn nothing_to_record_is_a_no_op_and_a_stray_choice_is_refused() {
    let observed = ledger(&[
        ("shop.money", 1, money()),
        ("shop.order", 1, order(version("shop.money", 1, money()))),
    ]);
    assert!(matches!(run(&observed, &observed, &[]), Recording::Nothing));
    assert_eq!(
        refused(run(&observed, &observed, &[&format!("{TOTAL}=shop.money V1")])),
        [format!(
            "shop: refused --choose '{TOTAL}=shop.money V1': {TOTAL} does not need a recorded nested version; `cargo type-history check --package shop` lists the fields that do"
        )]
    );
}

#[test]
fn other_differences_from_the_source_refuse_the_whole_run() {
    let with_count = |total, count| record(vec![field("count", count), field("total", total)]);
    let saved = ledger(&[
        ("shop.money", 1, money()),
        ("shop.order", 1, with_count(money(), SchemaShape::U32)),
    ]);
    let observed = ledger(&[
        ("shop.money", 1, money()),
        (
            "shop.order",
            1,
            with_count(version("shop.money", 1, money()), SchemaShape::U64),
        ),
    ]);
    assert_eq!(
        refused(run(&saved, &observed, &[])),
        [
            r#"shop: refused: the source also differs from the frozen ledger in ways record-nested does not record (first: shape_kind_changed shop.order V1 $["count"]); run `cargo type-history check --package shop`, fix what it reports, then run record-nested again"#
        ]
    );
}
