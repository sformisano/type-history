//! Candidate invariants tested without replacing public CLI proofs.
use super::candidate::{freeze_order, import_candidate, import_matches_source, reset_candidate};
use super::record::OtherLedgers;
use crate::contract::STANDALONE;
use crate::options::{self as args, LifecycleOptions as Options};
use crate::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map};
use std::collections::BTreeMap;
use std::ffi::OsString;
use type_history_codegen::json_schema::JsonSchemaDocument;
use type_history_codegen::ledger::{HistoryLedger, SchemaIdentity, Snapshot};
use type_history_core::resolved::{FieldPresence, SchemaField, SchemaShape};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestMetadata {
    label: TestLabel,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum TestLabel {
    Original,
    Changed,
}
type TestBaseline = HistoryLedger<TestMetadata>;
type TestSnapshot = Snapshot<TestMetadata>;
fn freeze_candidate(
    saved: &TestBaseline,
    observed: &TestBaseline,
    options: &Options,
) -> Result<TestBaseline> {
    super::candidate::freeze_candidate(saved, observed, options, &STANDALONE, "shop")
}
fn compare_frozen(saved: &TestBaseline, observed: &TestBaseline) -> Result<()> {
    super::candidate::compare_frozen(saved, observed, &STANDALONE, "shop", None)
}

const ID: &str = "test.account.opened";
fn options(arguments: &[&str]) -> Options {
    args::parse(arguments.iter().map(OsString::from), &STANDALONE)
        .unwrap()
        .unwrap()
}
fn snapshot(fields: &[&str]) -> TestSnapshot {
    let properties = fields
        .iter()
        .map(|name| ((*name).to_owned(), json!({"type":"string"})))
        .collect::<Map<_, _>>();
    TestSnapshot { metadata: TestMetadata { label: TestLabel::Original }, schema: JsonSchemaDocument::from_export(json!({"type":"object","properties":properties,"required":fields,"additionalProperties":false}), &format!("urn:typehistory:schema:{ID}")).unwrap(), reset_draft: false }
}
fn baseline(versions: &[(u32, &[&str])]) -> TestBaseline {
    TestBaseline::from_entries(
        BTreeMap::from([(
            ID.into(),
            versions
                .iter()
                .map(|(version, fields)| (*version, snapshot(fields)))
                .collect(),
        )]),
        SchemaIdentity::new(STANDALONE.schema_id_prefix),
    )
    .unwrap()
}
#[test]
fn exact_mutation_scope_and_selectors() {
    for invalid in [
        vec!["freeze"],
        vec!["reset", "-p", "domain"],
        vec!["freeze", "-p", "domain", "--type", ID],
        vec!["freeze", "-p", "*"],
        vec!["reset", "-p", "domain", "--type", "*", "--version", "1"],
        vec!["check", "--undo"],
        vec!["freeze", "-p", "domain", "--from", "old.json"],
        vec!["reset", "-p", "domain", "--type", ID, "--version", "01"],
    ] {
        assert!(args::parse(invalid.into_iter().map(OsString::from), &STANDALONE).is_err());
    }
    assert!(args::parse([OsString::from("update")], &STANDALONE)
        .unwrap_err()
        .to_string()
        .contains("freeze"));
}
#[test]
fn frozen_wire_drift_cannot_be_frozen_again() {
    let saved = baseline(&[(1, &["owner"])]);
    let current = baseline(&[(1, &["owner", "currency"])]);
    for selection in [
        vec!["freeze", "-p", "domain"],
        vec!["freeze", "-p", "domain", "--type", ID, "--version", "1"],
    ] {
        assert!(freeze_candidate(&saved, &current, &options(&selection)).is_err());
    }
}
#[test]
fn freeze_preserves_unselected_drafts_and_exact_frozen_noop() {
    let saved = baseline(&[(1, &["owner"])]);
    let observed = baseline(&[(1, &["owner"]), (2, &["owner", "currency"])]);
    let unchanged = freeze_candidate(
        &saved,
        &observed,
        &options(&["freeze", "-p", "domain", "--type", ID, "--version", "1"]),
    )
    .unwrap();
    assert_eq!(unchanged, saved);
    let frozen =
        freeze_candidate(&saved, &observed, &options(&["freeze", "-p", "domain"])).unwrap();
    assert_eq!(frozen, observed);
}
#[test]
fn reset_preserves_original_shape_and_requires_exact_close() {
    let saved = baseline(&[(1, &["owner"]), (2, &["owner", "currency"])]);
    let reset = reset_candidate(
        &saved,
        &options(&["reset", "-p", "domain", "--type", ID, "--version", "2"]),
    )
    .unwrap();
    assert_eq!(
        reset.snapshot(ID, 2).unwrap().schema,
        saved.snapshot(ID, 2).unwrap().schema
    );
    assert!(reset.snapshot(ID, 2).unwrap().reset_draft);
    let observed = baseline(&[(1, &["owner"]), (2, &["owner", "locale"])]);
    assert!(compare_frozen(&reset, &observed).is_ok());
    assert!(freeze_candidate(&reset, &observed, &options(&["freeze", "-p", "domain"])).is_err());
    let closed = freeze_candidate(
        &reset,
        &observed,
        &options(&["freeze", "-p", "domain", "--type", ID, "--version", "2"]),
    )
    .unwrap();
    assert_eq!(closed, observed);
    let undo = reset_candidate(
        &reset,
        &options(&[
            "reset",
            "-p",
            "domain",
            "--type",
            ID,
            "--version",
            "2",
            "--undo",
        ]),
    )
    .unwrap();
    assert_eq!(undo, saved);
    assert!(compare_frozen(&undo, &observed).is_err());
}
#[test]
fn historical_reset_and_inventory_deletion_are_rejected() {
    let saved = baseline(&[(1, &["owner"]), (2, &["owner", "currency"])]);
    assert!(reset_candidate(
        &saved,
        &options(&["reset", "-p", "domain", "--type", ID, "--version", "1"])
    )
    .is_err());
    assert!(compare_frozen(
        &saved,
        &TestBaseline::empty(SchemaIdentity::new(STANDALONE.schema_id_prefix))
    )
    .is_err());
}
#[test]
fn metadata_and_unrelated_shape_remain_frozen_during_reset() {
    let saved = baseline(&[(1, &["owner"]), (2, &["owner", "currency"])]);
    let reset = reset_candidate(
        &saved,
        &options(&["reset", "-p", "domain", "--type", ID, "--version", "2"]),
    )
    .unwrap();
    let changed = baseline(&[(1, &["changed"]), (2, &["owner", "locale"])]);
    assert!(compare_frozen(&reset, &changed).is_err());
    let mut entries = reset.entries().clone();
    for value in entries.get_mut(ID).unwrap().values_mut() {
        value.metadata.label = TestLabel::Changed;
        value.reset_draft = false;
    }
    let changed =
        TestBaseline::from_entries(entries, SchemaIdentity::new(STANDALONE.schema_id_prefix))
            .unwrap();
    assert!(compare_frozen(&reset, &changed).is_err());
}
/// A `shop.order` V1 ledger whose `total` field holds `total`.
fn order(total: SchemaShape) -> TestBaseline {
    let identity = SchemaIdentity::new(STANDALONE.schema_id_prefix);
    let shape = SchemaShape::Record {
        fields: vec![SchemaField {
            name: "total".into(),
            presence: FieldPresence::Required,
            schema: total,
        }],
    };
    let snapshot = Snapshot {
        metadata: TestMetadata {
            label: TestLabel::Original,
        },
        schema: JsonSchemaDocument::from_shape(&shape, &identity.schema_id("shop.order")),
        reset_draft: false,
    };
    TestBaseline::from_entries(
        BTreeMap::from([("shop.order".into(), BTreeMap::from([(1, snapshot)]))]),
        identity,
    )
    .unwrap()
}
fn recorded_money() -> SchemaShape {
    SchemaShape::Version {
        stable_name: "shop.money".into(),
        version: 1,
        value: Box::new(SchemaShape::Record { fields: Vec::new() }),
    }
}
const PREDATES: &str = "this file records no version (`x-type-history-version`) for a nested history that the source holds; import it with the Type History release and the source that wrote it, then upgrade and run `cargo type-history record-nested --package shop`";

#[test]
fn an_import_that_predates_recorded_nested_versions_says_how_to_bring_it_forward() {
    let old = order(SchemaShape::U64);
    let observed = order(recorded_money());
    assert!(import_matches_source(&observed, &observed, &STANDALONE, "shop").is_ok());
    let money = order(SchemaShape::Record { fields: Vec::new() });
    assert_eq!(
        import_matches_source(&money, &observed, &STANDALONE, "shop")
            .unwrap_err()
            .to_string(),
        PREDATES
    );
    assert_eq!(
        import_matches_source(&old, &observed, &STANDALONE, "shop")
            .unwrap_err()
            .to_string(),
        "import must contain the complete compiler-resolved retained inventory and shapes"
    );
}

#[test]
fn an_older_import_over_recorded_authority_says_how_to_bring_it_forward() {
    let saved = order(recorded_money());
    let directory = tempfile::tempdir().unwrap();
    let import = |ledger: &TestBaseline| {
        let path = directory.path().join("ledger.json");
        std::fs::write(&path, crate::transaction::encoded(ledger).unwrap()).unwrap();
        import_candidate(&saved, &path, &STANDALONE, "shop").map_err(|error| error.to_string())
    };
    let older = order(SchemaShape::Record { fields: Vec::new() });
    assert_eq!(import(&older), Err(PREDATES.to_owned()));
    assert_eq!(
        import(&order(SchemaShape::U64)),
        Err("import changes or deletes existing authority: shop.order V1".to_owned())
    );
    assert_eq!(import(&saved), Ok(saved.clone()));
}

#[test]
fn freeze_and_reset_name_the_record_command_for_an_unrecorded_field() {
    let saved = order(SchemaShape::Record { fields: Vec::new() });
    let observed = order(recorded_money());
    let expected = "frozen history shape changed: shop.order V1; the frozen entry records no version for the nested history at this field; run `cargo type-history record-nested --package shop`";
    assert_eq!(
        freeze_candidate(&saved, &observed, &options(&["freeze", "-p", "shop"]))
            .unwrap_err()
            .to_string(),
        expected
    );
    // `reset` and `reset --undo` compare the candidate with the same function.
    assert_eq!(
        compare_frozen(&saved, &observed).unwrap_err().to_string(),
        expected
    );
}

/// A ledger of `(stable name, version, shape, reset reservation)` entries.
fn entries(list: &[(&str, u32, SchemaShape, bool)]) -> TestBaseline {
    let identity = SchemaIdentity::new(STANDALONE.schema_id_prefix);
    let mut entries: BTreeMap<String, BTreeMap<u32, TestSnapshot>> = BTreeMap::new();
    for (name, version, shape, reset_draft) in list {
        entries.entry((*name).to_owned()).or_default().insert(
            *version,
            Snapshot {
                metadata: TestMetadata {
                    label: TestLabel::Original,
                },
                schema: JsonSchemaDocument::from_shape(
                    &shape.clone().normalized(),
                    &identity.schema_id(name),
                ),
                reset_draft: *reset_draft,
            },
        );
    }
    TestBaseline::from_entries(entries, identity).unwrap()
}
fn amount() -> SchemaShape {
    SchemaShape::Record {
        fields: vec![SchemaField {
            name: "amount".into(),
            presence: FieldPresence::Required,
            schema: SchemaShape::U64,
        }],
    }
}
/// `shop.order` holding `name` at `version` in `total`.
fn holding(name: &str, version: u32) -> SchemaShape {
    SchemaShape::Record {
        fields: vec![SchemaField {
            name: "total".into(),
            presence: FieldPresence::Required,
            schema: SchemaShape::Version {
                stable_name: name.into(),
                version,
                value: Box::new(amount()),
            },
        }],
    }
}
fn links(
    before: &TestBaseline,
    candidate: &TestBaseline,
    observed: &TestBaseline,
    reset: bool,
) -> Vec<String> {
    let order = freeze_order(
        before,
        candidate,
        observed,
        &OtherLedgers::for_tests(&[]),
        &BTreeMap::new(),
        reset,
    );
    assert!(order.notes.is_empty(), "{:?}", order.notes);
    order.refusals
}

#[test]
fn freeze_refuses_a_frozen_entry_that_records_a_draft_nested_version() {
    let before = entries(&[
        ("shop.money", 1, amount(), false),
        ("shop.order", 1, holding("shop.money", 1), false),
    ]);
    let observed = entries(&[
        ("shop.money", 1, amount(), false),
        ("shop.money", 2, amount(), false),
        ("shop.order", 1, holding("shop.money", 1), false),
        ("shop.order", 2, holding("shop.money", 2), false),
    ]);
    let order = [
        "freeze",
        "-p",
        "shop",
        "--type",
        "shop.order",
        "--version",
        "2",
    ];
    let candidate = freeze_candidate(&before, &observed, &options(&order)).unwrap();
    assert_eq!(
        links(&before, &candidate, &observed, false),
        [
            r#"shop.order V2 $["total"] holds shop.money V2, which is not frozen; freeze shop.money V2 first"#
        ]
    );
    let package =
        freeze_candidate(&before, &observed, &options(&["freeze", "-p", "shop"])).unwrap();
    assert!(links(&before, &package, &observed, false).is_empty());
}

#[test]
fn reset_and_undo_refuse_a_frozen_entry_that_records_a_reopened_version() {
    let frozen = entries(&[
        ("shop.money", 1, amount(), false),
        ("shop.money", 2, amount(), false),
        ("shop.order", 1, holding("shop.money", 1), false),
        ("shop.order", 2, holding("shop.money", 2), false),
    ]);
    let money = [
        "reset",
        "-p",
        "shop",
        "--type",
        "shop.money",
        "--version",
        "2",
    ];
    let reset = reset_candidate(&frozen, &options(&money)).unwrap();
    assert_eq!(
        links(&frozen, &reset, &frozen, true),
        [r#"shop.order V2 $["total"] records shop.money V2; reset shop.order V2 first"#]
    );
    // Reset the holder first, then the nested version; undo the holder's reset last.
    let order = [
        "reset",
        "-p",
        "shop",
        "--type",
        "shop.order",
        "--version",
        "2",
    ];
    let holder = reset_candidate(&frozen, &options(&order)).unwrap();
    assert!(links(&frozen, &holder, &frozen, true).is_empty());
    let both = reset_candidate(&holder, &options(&money)).unwrap();
    assert!(links(&holder, &both, &frozen, true).is_empty());
    let undo = reset_candidate(&both, &options(&[&order[..], &["--undo"]].concat())).unwrap();
    assert_eq!(
        links(&both, &undo, &frozen, false),
        [
            r#"shop.order V2 $["total"] holds shop.money V2, which is not frozen; freeze shop.money V2 first"#
        ]
    );
}

#[test]
fn an_existing_unfrozen_link_and_another_package_are_tolerated() {
    // An old ledger after `record-nested`: the nested version is not frozen yet.
    let before = entries(&[
        ("shop.order", 1, holding("shop.money", 1), false),
        ("shop.receipt", 1, holding("bank.money", 3), false),
    ]);
    let observed = entries(&[
        ("shop.money", 1, amount(), false),
        ("shop.order", 1, holding("shop.money", 1), false),
        ("shop.receipt", 1, holding("bank.money", 3), false),
        ("shop.tax", 1, amount(), false),
    ]);
    let tax = [
        "freeze",
        "-p",
        "shop",
        "--type",
        "shop.tax",
        "--version",
        "1",
    ];
    let candidate = freeze_candidate(&before, &observed, &options(&tax)).unwrap();
    assert!(candidate.snapshot("shop.tax", 1).is_some());
    assert!(links(&before, &candidate, &observed, false).is_empty());
}

#[test]
fn freeze_refuses_a_draft_version_of_another_package_and_notes_an_unknown_one() {
    let observed = entries(&[("shop.order", 1, holding("bank.money", 2), false)]);
    let empty = entries(&[]);
    let candidate =
        freeze_candidate(&empty, &observed, &options(&["freeze", "-p", "shop"])).unwrap();
    let check = |bank: &TestBaseline| {
        let others = OtherLedgers::for_tests(&[("bank", bank)]);
        let order = freeze_order(
            &empty,
            &candidate,
            &observed,
            &others,
            &BTreeMap::new(),
            false,
        );
        (order.refusals, order.notes)
    };
    let draft = r#"shop.order V1 $["total"] holds bank.money V2, which is not frozen in package bank; freeze bank.money V2 there first"#;
    let bank_v1 = entries(&[("bank.money", 1, amount(), false)]);
    assert_eq!(check(&bank_v1), (vec![draft.to_owned()], vec![]));
    let reserved = entries(&[
        ("bank.money", 1, amount(), false),
        ("bank.money", 2, amount(), true),
    ]);
    assert_eq!(check(&reserved), (vec![draft.to_owned()], vec![]));
    let frozen = entries(&[
        ("bank.money", 1, amount(), false),
        ("bank.money", 2, amount(), false),
    ]);
    assert_eq!(check(&frozen), (vec![], vec![]));
    // No readable ledger defines the history: allowed, with one note.
    let order = freeze_order(
        &empty,
        &candidate,
        &observed,
        &OtherLedgers::for_tests(&[]),
        &BTreeMap::new(),
        false,
    );
    assert!(order.refusals.is_empty());
    assert_eq!(
        order.notes,
        [
            r#"note: shop.order V1 $["total"] holds bank.money V2; no readable ledger and no local package defines bank.money, so this command cannot check that bank.money V2 is frozen"#
        ]
    );
    // A link that the ledger already holds gets neither line.
    let order = freeze_order(
        &candidate,
        &candidate,
        &observed,
        &OtherLedgers::for_tests(&[("bank", &bank_v1)]),
        &BTreeMap::new(),
        false,
    );
    assert!(order.refusals.is_empty() && order.notes.is_empty());
}

#[test]
fn reset_refuses_a_version_that_another_package_records() {
    let frozen = entries(&[
        ("bank.money", 1, amount(), false),
        ("bank.money", 2, amount(), false),
    ]);
    let money = [
        "reset",
        "-p",
        "bank",
        "--type",
        "bank.money",
        "--version",
        "2",
    ];
    let reset = reset_candidate(&frozen, &options(&money)).unwrap();
    let refusals = |shop: &TestBaseline, before: &TestBaseline| {
        let others = OtherLedgers::for_tests(&[("shop", shop)]);
        freeze_order(before, &reset, &frozen, &others, &BTreeMap::new(), true).refusals
    };
    let shop = entries(&[("shop.order", 1, holding("bank.money", 2), false)]);
    assert_eq!(
        refusals(&shop, &frozen),
        [
            r#"package shop: shop.order V1 $["total"] records bank.money V2; reset shop.order V1 in shop first"#
        ]
    );
    // A reserved holder, or a version that was not frozen before, is no new link.
    let reserved = entries(&[("shop.order", 1, holding("bank.money", 2), true)]);
    assert!(refusals(&reserved, &frozen).is_empty());
    assert!(refusals(&shop, &reset).is_empty());
}

#[test]
fn undo_of_a_reservation_without_recorded_versions_names_the_exact_freeze() {
    let saved = order(SchemaShape::Record { fields: Vec::new() });
    let observed = order(recorded_money());
    let undone = ("shop.order".to_owned(), 1);
    assert_eq!(
        super::candidate::compare_frozen(&saved, &observed, &STANDALONE, "shop", Some(&undone))
            .unwrap_err()
            .to_string(),
        "frozen history shape changed: shop.order V1; the reset reservation records no version for the nested history at this field, so undo cannot restore it; close the reservation with `cargo type-history freeze --package shop --type shop.order --version 1`"
    );
}

#[test]
fn other_ledgers_are_read_from_the_capture_in_place_or_reported_unreadable() {
    use crate::workspace::Package;
    use std::path::{Path, PathBuf};
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let mirror = root.join("mirror");
    let package = |name: &str, source: Option<&str>| {
        std::fs::create_dir_all(root.join(name)).unwrap();
        Package {
            id: name.to_owned(),
            name: name.to_owned(),
            manifest_path: root.join(name).join("Cargo.toml"),
            source: source.map(str::to_owned),
            targets: Vec::new(),
            dependencies: Vec::new(),
        }
    };
    let ledger_file = |base: &Path, name: &str| base.join(name).join(STANDALONE.ledger_path);
    let mapped =
        |path: &Path| -> Result<PathBuf> { Ok(mirror.join(path.strip_prefix("/").unwrap())) };
    let write = |path: PathBuf, bytes: &[u8]| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    let bank = entries(&[("bank.money", 1, amount(), false)]);
    let encoded = crate::transaction::encoded(&bank).unwrap();
    // A local package is read from the capture; its working copy may differ.
    let local = package("bank", None);
    write(mapped(&ledger_file(&root, "bank")).unwrap(), &encoded);
    write(ledger_file(&root, "bank"), b"not json");
    // A registry package is read in place.
    let registry = package("vault", Some("registry+https://example.invalid/index"));
    write(ledger_file(&root, "vault"), &encoded);
    // A local ledger that cannot be parsed is reported with its path.
    let broken = package("broken", None);
    write(ledger_file(&root, "broken"), b"not json");
    let none = package("plain", None);
    let others: OtherLedgers<TestMetadata> = super::read_other_ledgers(
        [&local, &registry, &broken, &none],
        mapped,
        ledger_file(&root, "shop"),
        &STANDALONE,
    )
    .unwrap();
    let read = others
        .ledgers
        .iter()
        .map(|other| {
            (
                other.package.as_str(),
                other.path.clone(),
                other.ledger.clone(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        read,
        [
            ("bank", ledger_file(&root, "bank"), bank.clone()),
            ("vault", ledger_file(&root, "vault"), bank),
        ]
    );
    assert_eq!(others.unreadable.len(), 1);
    assert!(
        others.unreadable[0].starts_with(&format!(
            "{} cannot be read: ",
            ledger_file(&root, "broken").display()
        )),
        "{:?}",
        others.unreadable
    );
}

#[test]
fn freeze_refuses_a_history_that_a_local_package_declares_but_never_froze() {
    let observed = entries(&[("shop.order", 1, holding("bank.money", 2), false)]);
    let empty = entries(&[]);
    let candidate =
        freeze_candidate(&empty, &observed, &options(&["freeze", "-p", "shop"])).unwrap();
    let unreadable = OtherLedgers {
        unreadable: vec!["/vault/type-history/schemas.json cannot be read: broken".to_owned()],
        ..OtherLedgers::for_tests(&[("bank", &empty)])
    };
    let check = |declared: &[(&str, &[&str])]| {
        let declared = declared
            .iter()
            .map(|(name, packages)| {
                let packages = packages.iter().map(|package| package.to_string()).collect();
                (name.to_string(), packages)
            })
            .collect();
        let order = freeze_order(&empty, &candidate, &observed, &unreadable, &declared, false);
        (order.refusals, order.notes)
    };
    // The readable ledger `{}` of the declaring package proves nothing is frozen.
    assert_eq!(
        check(&[("bank.money", &["bank"])]),
        (
            vec![r#"shop.order V1 $["total"] holds bank.money V2, which is not frozen in package bank; freeze bank.money V2 there first"#.to_owned()],
            vec![]
        )
    );
    assert_eq!(
        check(&[("bank.money", &["bank", "vault"])]),
        (
            vec![r#"shop.order V1 $["total"] holds bank.money V2, but more than one package defines bank.money: bank and vault; not all of them hold bank.money V2 frozen, and this command cannot tell which one the field holds"#.to_owned()],
            vec![]
        )
    );
    // Only a history that nothing defines or declares gets the note, which names
    // each ledger that could not be read.
    assert_eq!(
        check(&[("bank.other", &["bank"])]),
        (
            vec![],
            vec![r#"note: shop.order V1 $["total"] holds bank.money V2; no readable ledger and no local package defines bank.money (/vault/type-history/schemas.json cannot be read: broken), so this command cannot check that bank.money V2 is frozen"#.to_owned()]
        )
    );
}

#[test]
fn a_local_history_is_decided_by_the_local_ledger_and_a_shared_name_by_every_ledger() {
    let before = entries(&[("shop.money", 1, amount(), false)]);
    let observed = entries(&[
        ("shop.money", 1, amount(), false),
        ("shop.money", 2, amount(), false),
        ("shop.order", 1, holding("shop.money", 2), false),
    ]);
    let order = [
        "freeze",
        "-p",
        "shop",
        "--type",
        "shop.order",
        "--version",
        "1",
    ];
    let candidate = freeze_candidate(&before, &observed, &options(&order)).unwrap();
    let both = entries(&[
        ("shop.money", 1, amount(), false),
        ("shop.money", 2, amount(), false),
    ]);
    // Another ledger that freezes the same stable name does not freeze the local draft.
    let others = OtherLedgers::for_tests(&[("bank", &both)]);
    assert_eq!(
        freeze_order(
            &before,
            &candidate,
            &observed,
            &others,
            &BTreeMap::new(),
            false
        )
        .refusals,
        [
            r#"shop.order V1 $["total"] holds shop.money V2, which is not frozen; freeze shop.money V2 first"#
        ]
    );

    // A history of other packages must be frozen in every ledger that defines it.
    let observed = entries(&[("shop.order", 1, holding("bank.money", 2), false)]);
    let empty = entries(&[]);
    let candidate =
        freeze_candidate(&empty, &observed, &options(&["freeze", "-p", "shop"])).unwrap();
    let frozen = entries(&[
        ("bank.money", 1, amount(), false),
        ("bank.money", 2, amount(), false),
    ]);
    let draft = entries(&[("bank.money", 1, amount(), false)]);
    let refusals = |vault: &TestBaseline| {
        let others = OtherLedgers::for_tests(&[("bank", &frozen), ("vault", vault)]);
        freeze_order(
            &empty,
            &candidate,
            &observed,
            &others,
            &BTreeMap::new(),
            false,
        )
        .refusals
    };
    assert!(refusals(&frozen).is_empty());
    assert_eq!(
        refusals(&draft),
        [
            r#"shop.order V1 $["total"] holds bank.money V2, but more than one package defines bank.money: bank (/bank/type-history/schemas.json) and vault (/vault/type-history/schemas.json); not all of them hold bank.money V2 frozen, and this command cannot tell which one the field holds"#
        ]
    );
}

#[test]
fn declared_histories_are_read_from_the_captured_source_of_local_packages() {
    use crate::inventory::Admission;
    use crate::workspace::Package;
    use std::path::{Path, PathBuf};
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let mirror = root.join("mirror");
    let mapped =
        |path: &Path| -> Result<PathBuf> { Ok(mirror.join(path.strip_prefix("/").unwrap())) };
    let package = |name: &str, source: Option<&str>, files: &[(&str, &str)]| {
        std::fs::create_dir_all(root.join(name)).unwrap();
        for (file, text) in files {
            let path = mapped(&root.join(name)).unwrap().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Package {
            id: name.to_owned(),
            name: name.to_owned(),
            manifest_path: root.join(name).join("Cargo.toml"),
            source: source.map(str::to_owned),
            targets: Vec::new(),
            dependencies: Vec::new(),
        }
    };
    let manifest = |name: &str, dependencies: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[dependencies]\n{dependencies}")
    };
    let consumer = |name: &str| {
        package(
            name,
            None,
            &[
                ("Cargo.toml", &manifest(name, "type-history = \"0.3\"\n")),
                (
                    "src/lib.rs",
                    "use type_history::versioned;\n#[versioned(stable_name = \"bank.money\")]\npub struct Money {\n    pub amount: u64,\n}\n",
                ),
            ],
        )
    };
    let bank = consumer("bank");
    let registry = Package {
        source: Some("registry+https://example.invalid/index".to_owned()),
        ..consumer("vault")
    };
    let plain = package(
        "plain",
        None,
        &[
            ("Cargo.toml", &manifest("plain", "")),
            ("src/lib.rs", "pub fn plain() {}\n"),
        ],
    );
    let binary = package("binary", None, &[("Cargo.toml", &manifest("binary", ""))]);
    let discover = |root: &Path| crate::discover::read(root, Admission::ExplicitSetup);
    // A package that does not use Type History declares nothing; one whose
    // source cannot be read fails discovery and is skipped.
    let captured = |package: &Package| mapped(package.root()).unwrap();
    assert_eq!(discover(&captured(&plain)).unwrap().declarations.len(), 0);
    assert!(discover(&captured(&binary)).is_err());
    let declared = super::declared_histories(
        [&bank, &registry, &plain, &binary],
        mapped,
        discover,
        |other| other.name.clone(),
    );
    assert_eq!(
        declared,
        BTreeMap::from([("bank.money".to_owned(), vec!["bank".to_owned()])])
    );
}
