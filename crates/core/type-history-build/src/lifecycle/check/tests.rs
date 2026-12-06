use super::{compare_ledgers, explain_unrecorded, record_nested_hint, RELEASED_UNRECORDED};
use crate::check_report::{self, CheckCode, DiagnosticCode, Location};
use crate::contract::STANDALONE;
use serde::{ser::Error, Deserialize, Serialize, Serializer};
use serde_json::json;
use std::collections::BTreeMap;
use type_history_codegen::diagnostics::DifferenceCode;
use type_history_codegen::json_schema::JsonSchemaDocument;
use type_history_codegen::ledger::{HistoryLedger, SchemaIdentity, Snapshot};
use type_history_core::resolved::{FieldPresence, SchemaField, SchemaShape};

#[derive(Clone, PartialEq, Eq, Deserialize)]
struct FallibleMetadata(bool);
impl Serialize for FallibleMetadata {
    fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(S::Error::custom("caller metadata could not be serialized"))
    }
}

fn ledger<M: Clone + Eq + Serialize + for<'de> Deserialize<'de>>(
    metadata: bool,
    reset: bool,
) -> HistoryLedger<M> {
    HistoryLedger::parse(
        &serde_json::to_vec(&json!({"billing.invoice": {"1": {
            "metadata": metadata,
            "schema": {"$id":"urn:typehistory:schema:billing.invoice", "$schema":"https://json-schema.org/draft/2020-12/schema", "type":"object", "properties":{}, "required":[], "additionalProperties":false},
            "reset_draft": reset
        }}})).unwrap(),
        SchemaIdentity::new(STANDALONE.schema_id_prefix),
    ).unwrap()
}

#[test]
fn fallible_caller_metadata_returns_an_error_for_changes_and_missing_histories() {
    let saved = ledger::<FallibleMetadata>(false, false);
    let changed = ledger::<FallibleMetadata>(true, false);
    let empty = HistoryLedger::empty(SchemaIdentity::new(STANDALONE.schema_id_prefix));
    for actual in [&changed, &empty] {
        let error = compare_ledgers(&saved, actual, true, None, None).unwrap_err();
        assert!(error
            .to_string()
            .contains("caller metadata could not be serialized"));
    }
}

#[test]
fn simultaneous_release_and_current_resets_keep_distinct_authority_locations() {
    let saved = ledger::<bool>(false, true);
    let location = |file: &str| {
        Some(Location {
            file: file.into(),
            line: None,
            column: None,
        })
    };
    let mut findings = compare_ledgers(
        &saved,
        &saved,
        true,
        location("current.json"),
        location("release.json"),
    )
    .unwrap();
    check_report::order(&mut findings);
    assert_eq!(findings.len(), 2);
    assert!(findings
        .iter()
        .all(|d| d.code == DiagnosticCode::Check(CheckCode::ReleasedReset)));
    let files: Vec<_> = findings
        .iter()
        .map(|d| d.location.as_ref().unwrap().file.as_str())
        .collect();
    assert!(files.contains(&"current.json"));
    assert!(files.contains(&"release.json"));
}

fn order(recorded: bool, count: SchemaShape) -> HistoryLedger<bool> {
    let field = |name: &str, schema| SchemaField {
        name: name.to_owned(),
        presence: FieldPresence::Required,
        schema,
    };
    let money = SchemaShape::Record {
        fields: vec![field("cents", SchemaShape::U64)],
    };
    let total = if recorded {
        SchemaShape::Version {
            stable_name: "shop.money".to_owned(),
            version: 1,
            value: Box::new(money),
        }
    } else {
        money
    };
    let shape = SchemaShape::Record {
        fields: vec![field("count", count), field("total", total)],
    };
    let identity = SchemaIdentity::new(STANDALONE.schema_id_prefix);
    let snapshot = Snapshot {
        metadata: false,
        schema: JsonSchemaDocument::from_shape(&shape, &identity.schema_id("shop.order")),
        reset_draft: false,
    };
    HistoryLedger::from_entries(
        BTreeMap::from([("shop.order".to_owned(), BTreeMap::from([(1, snapshot)]))]),
        identity,
    )
    .unwrap()
}

#[test]
fn an_unrecorded_nested_version_names_the_record_command_or_the_released_steps() {
    let old = order(false, SchemaShape::U32);
    let observed = order(true, SchemaShape::U64);
    let unrecorded = DiagnosticCode::Shape(DifferenceCode::NestedVersionUnrecorded);
    let hints = |released: bool, hint: &str| {
        let mut findings = compare_ledgers(&old, &observed, released, None, None).unwrap();
        explain_unrecorded(&mut findings, hint);
        findings
            .into_iter()
            .map(|finding| (finding.code, finding.hint))
            .collect::<Vec<_>>()
    };
    let general = DifferenceCode::ShapeKindChanged.hint().to_owned();
    let changed = DiagnosticCode::Shape(DifferenceCode::ShapeKindChanged);
    assert_eq!(
        hints(false, &record_nested_hint(&STANDALONE, "shop")),
        [
            (changed.clone(), general.clone()),
            (
                unrecorded.clone(),
                "the frozen entry records no version for the nested history at this field; run `cargo type-history record-nested --package shop`".to_owned()
            ),
        ]
    );
    assert_eq!(
        hints(true, RELEASED_UNRECORDED),
        [
            (changed, general),
            (
                unrecorded,
                "the released ledger records no version for the nested history at this field; record, review, then use the recorded ledger as the baseline".to_owned()
            ),
        ]
    );
}
