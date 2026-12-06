use serde_json::{json, Value};
use type_history_core::resolved::{
    FieldPresence, Membership, SchemaField, SchemaShape, SchemaVariant, SchemaVariantShape,
    StorageProfile,
};

use super::{
    compare_shapes, nested_versions, readable_path, record_version_at, shape_at, DifferenceCode,
    PathSegment,
};

fn field(name: &str, schema: SchemaShape) -> SchemaField {
    SchemaField {
        name: name.into(),
        presence: FieldPresence::Required,
        schema,
    }
}
fn record(fields: Vec<SchemaField>) -> SchemaShape {
    SchemaShape::Record { fields }
}
fn enumeration(name: &str, shape: SchemaVariantShape) -> SchemaShape {
    SchemaShape::Enum {
        variants: vec![SchemaVariant {
            name: name.into(),
            shape,
        }],
    }
}

#[test]
fn every_primitive_kind_change_reports_complete_subtrees() {
    let shapes = [
        SchemaShape::Bool,
        SchemaShape::I8,
        SchemaShape::I16,
        SchemaShape::I32,
        SchemaShape::I64,
        SchemaShape::I128,
        SchemaShape::U8,
        SchemaShape::U16,
        SchemaShape::U32,
        SchemaShape::U64,
        SchemaShape::U128,
        SchemaShape::String,
        SchemaShape::Bytes,
    ];
    for expected in &shapes {
        for actual in &shapes {
            let differences = compare_shapes(expected, actual);
            if expected == actual {
                assert!(differences.is_empty());
                continue;
            }
            assert_eq!(differences.len(), 1);
            let difference = &differences[0];
            assert_eq!(difference.code, DifferenceCode::ShapeKindChanged);
            assert!(difference.path.is_empty());
            assert_eq!(difference.expected, serde_json::to_value(expected).unwrap());
            assert_eq!(difference.actual, serde_json::to_value(actual).unwrap());
            assert!(!difference.hint.is_empty());
        }
    }
}

#[test]
fn nested_changes_keep_full_typed_paths_and_independent_siblings() {
    let nested = |scalar| SchemaShape::Option {
        value: Box::new(SchemaShape::Sequence {
            value: Box::new(SchemaShape::Array {
                length: 3,
                value: Box::new(enumeration(
                    "V",
                    SchemaVariantShape::Tuple {
                        items: vec![scalar],
                    },
                )),
            }),
        }),
    };
    let expected = record(vec![
        field("b", SchemaShape::U32),
        field("a", nested(SchemaShape::Bool)),
    ]);
    let actual = record(vec![
        field("a", nested(SchemaShape::String)),
        field("b", SchemaShape::String),
    ]);
    let differences = compare_shapes(&expected, &actual);
    assert_eq!(differences.len(), 2);
    assert_eq!(
        serde_json::to_value(&differences[0].path).unwrap(),
        json!([
            {"kind":"field","name":"a"},{"kind":"option_value"},{"kind":"sequence_item"},
            {"kind":"array_item"},{"kind":"variant","name":"V"},{"kind":"tuple_item","index":0}
        ])
    );
    assert_eq!(
        readable_path(&differences[0].path),
        "$[\"a\"].option_value.sequence_item.array_item.variant[\"V\"][0]"
    );
    assert_eq!(differences, compare_shapes(&expected.normalized(), &actual));
}

#[test]
fn missing_added_presence_and_nested_field_changes_are_aggregated() {
    let expected = record(vec![
        field("missing", record(vec![field("inner", SchemaShape::Bool)])),
        field("value", SchemaShape::U32),
    ]);
    let actual = record(vec![
        field("added", SchemaShape::Bytes),
        SchemaField {
            name: "value".into(),
            presence: FieldPresence::Optional,
            schema: SchemaShape::Option {
                value: Box::new(SchemaShape::U32),
            },
        },
    ]);
    let differences = compare_shapes(&expected, &actual);
    assert_eq!(
        differences
            .iter()
            .map(|value| value.code)
            .collect::<Vec<_>>(),
        vec![
            DifferenceCode::FieldAdded,
            DifferenceCode::FieldMissing,
            DifferenceCode::FieldPresenceChanged,
            DifferenceCode::ShapeKindChanged
        ]
    );
    assert_eq!(differences[0].expected, Value::Null);
    assert_eq!(differences[1].actual, Value::Null);
    assert_eq!(
        differences[1].expected["schema"]["fields"][0]["name"],
        "inner"
    );
    assert_eq!(differences[2].expected, "required");
    assert_eq!(differences[2].actual, "optional");
}

#[test]
fn array_and_tuple_lengths_do_not_hide_child_changes_or_missing_subtrees() {
    let expected = enumeration(
        "V",
        SchemaVariantShape::Tuple {
            items: vec![
                SchemaShape::Array {
                    length: 2,
                    value: Box::new(SchemaShape::U8),
                },
                SchemaShape::Bool,
            ],
        },
    );
    let actual = enumeration(
        "V",
        SchemaVariantShape::Tuple {
            items: vec![SchemaShape::Array {
                length: 3,
                value: Box::new(SchemaShape::U32),
            }],
        },
    );
    let differences = compare_shapes(&expected, &actual);
    assert_eq!(differences.len(), 4);
    assert_eq!(differences[0].code, DifferenceCode::TupleLengthChanged);
    assert_eq!(differences[0].expected, 2);
    assert_eq!(differences[0].actual, 1);
    assert_eq!(differences[1].code, DifferenceCode::ArrayLengthChanged);
    assert_eq!(differences[2].path.last(), Some(&PathSegment::ArrayItem));
    assert_eq!(differences[3].expected, json!({"kind":"bool"}));
    assert_eq!(differences[3].actual, Value::Null);
    let reversed = compare_shapes(&actual, &expected);
    assert_eq!(reversed[3].expected, Value::Null);
    assert_eq!(reversed[3].actual, json!({"kind":"bool"}));
}

#[test]
fn all_variant_payloads_compare_and_kind_changes_stop_at_the_variant() {
    let payloads = [
        SchemaVariantShape::Unit,
        SchemaVariantShape::Newtype {
            schema: Box::new(SchemaShape::Bool),
        },
        SchemaVariantShape::Tuple {
            items: vec![SchemaShape::Bool],
        },
        SchemaVariantShape::Record {
            fields: vec![field("a", SchemaShape::Bool)],
        },
    ];
    for (a, expected) in payloads.iter().enumerate() {
        for (b, actual) in payloads.iter().enumerate() {
            let differences = compare_shapes(
                &enumeration("V", expected.clone()),
                &enumeration("V", actual.clone()),
            );
            if a == b {
                assert!(differences.is_empty());
            } else {
                assert_eq!(differences.len(), 1);
                assert_eq!(differences[0].code, DifferenceCode::VariantKindChanged);
            }
        }
    }
    for (expected, actual, last) in [
        (
            SchemaVariantShape::Newtype {
                schema: Box::new(SchemaShape::Bool),
            },
            SchemaVariantShape::Newtype {
                schema: Box::new(SchemaShape::String),
            },
            PathSegment::VariantValue,
        ),
        (
            SchemaVariantShape::Record {
                fields: vec![field("a", SchemaShape::Bool)],
            },
            SchemaVariantShape::Record {
                fields: vec![field("a", SchemaShape::String)],
            },
            PathSegment::Field { name: "a".into() },
        ),
    ] {
        let differences = compare_shapes(&enumeration("V", expected), &enumeration("V", actual));
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].path.last(), Some(&last));
    }
    let differences = compare_shapes(
        &enumeration("Old", payloads[2].clone()),
        &enumeration("New", payloads[3].clone()),
    );
    assert_eq!(differences[0].code, DifferenceCode::VariantAdded);
    assert_eq!(differences[0].actual["fields"][0]["name"], "a");
    assert_eq!(differences[1].code, DifferenceCode::VariantMissing);
    assert_eq!(differences[1].expected["items"][0], json!({"kind":"bool"}));
}

#[test]
fn incompatible_containers_report_complete_subtrees() {
    let shapes = [
        SchemaShape::Bool,
        record(vec![field("a", SchemaShape::U32)]),
        enumeration("V", SchemaVariantShape::Unit),
        SchemaShape::Option {
            value: Box::new(SchemaShape::U32),
        },
        SchemaShape::Sequence {
            value: Box::new(SchemaShape::U32),
        },
        SchemaShape::Array {
            value: Box::new(SchemaShape::U32),
            length: 2,
        },
        SchemaShape::Map {
            value: Box::new(SchemaShape::U32),
        },
        SchemaShape::Set {
            value: Box::new(SchemaShape::U32),
            membership: membership("example:exact:v1"),
        },
        SchemaShape::Tuple {
            items: vec![SchemaShape::U32],
        },
        SchemaShape::Profile {
            profile: StorageProfile::Finite32,
        },
    ];
    for (a, expected) in shapes.iter().enumerate() {
        for (b, actual) in shapes.iter().enumerate() {
            let differences = compare_shapes(expected, actual);
            if a == b {
                assert!(differences.is_empty());
            } else {
                assert_eq!(differences.len(), 1);
                assert_eq!(differences[0].code, DifferenceCode::ShapeKindChanged);
                assert_eq!(
                    differences[0].expected,
                    serde_json::to_value(expected).unwrap()
                );
            }
        }
    }
}

fn membership(id: &str) -> Membership {
    Membership {
        id: id.to_owned(),
        parameters: vec![],
    }
}

#[test]
fn collection_profile_and_membership_changes_have_precise_paths() {
    let expected = SchemaShape::Map {
        value: Box::new(SchemaShape::Set {
            value: Box::new(SchemaShape::Tuple {
                items: vec![SchemaShape::Profile {
                    profile: StorageProfile::Finite32,
                }],
            }),
            membership: membership("example:exact:v1"),
        }),
    };
    let actual = SchemaShape::Map {
        value: Box::new(SchemaShape::Set {
            value: Box::new(SchemaShape::Tuple {
                items: vec![SchemaShape::Profile {
                    profile: StorageProfile::Finite64,
                }],
            }),
            membership: membership("example:folded:v1"),
        }),
    };
    let differences = compare_shapes(&expected, &actual);
    assert_eq!(differences.len(), 2);
    assert_eq!(differences[0].code, DifferenceCode::MembershipChanged);
    assert_eq!(differences[0].path, vec![PathSegment::MapValue]);
    assert_eq!(differences[0].expected["id"], "example:exact:v1");
    assert_eq!(differences[1].code, DifferenceCode::ProfileChanged);
    assert_eq!(
        differences[1].path,
        vec![
            PathSegment::MapValue,
            PathSegment::SetItem,
            PathSegment::TupleItem { index: 0 },
        ]
    );
    assert_eq!(differences[1].expected, "type-history:finite32:v1");
    assert_eq!(
        readable_path(&differences[1].path),
        "$.map_value.set_item[0]"
    );
}

#[test]
fn readable_names_and_codes_have_stable_unambiguous_spellings() {
    let path = [PathSegment::Field {
        name: "a.b\"\\🦀".into(),
    }];
    assert_eq!(readable_path(&path), "$[\"a.b\\\"\\\\🦀\"]");
    for code in [
        DifferenceCode::FieldMissing,
        DifferenceCode::FieldAdded,
        DifferenceCode::FieldPresenceChanged,
        DifferenceCode::ShapeKindChanged,
        DifferenceCode::ArrayLengthChanged,
        DifferenceCode::MembershipChanged,
        DifferenceCode::ProfileChanged,
        DifferenceCode::NestedVersionChanged,
        DifferenceCode::NestedVersionUnrecorded,
        DifferenceCode::VariantMissing,
        DifferenceCode::VariantAdded,
        DifferenceCode::VariantKindChanged,
        DifferenceCode::TupleLengthChanged,
    ] {
        assert_eq!(serde_json::to_value(code).unwrap(), code.as_str());
    }
}

fn version(stable_name: &str, number: u32, value: SchemaShape) -> SchemaShape {
    SchemaShape::Version {
        stable_name: stable_name.into(),
        version: number,
        value: Box::new(value),
    }
}
fn money(cents: SchemaShape) -> SchemaShape {
    record(vec![field("cents", cents)])
}
fn order(total: SchemaShape) -> SchemaShape {
    record(vec![field("total", total)])
}
fn found(
    expected: &SchemaShape,
    actual: &SchemaShape,
) -> Vec<(DifferenceCode, String, Value, Value)> {
    compare_shapes(expected, actual)
        .into_iter()
        .map(|difference| {
            (
                difference.code,
                readable_path(&difference.path),
                difference.expected,
                difference.actual,
            )
        })
        .collect()
}

#[test]
fn a_recorded_version_change_names_both_versions() {
    let v1 = version("shop.money", 1, money(SchemaShape::U64));
    for (actual, name) in [
        (
            version("shop.money", 2, money(SchemaShape::U64)),
            "shop.money V2",
        ),
        (
            version("shop.price", 1, money(SchemaShape::U64)),
            "shop.price V1",
        ),
    ] {
        assert_eq!(
            found(&order(v1.clone()), &order(actual)),
            [(
                DifferenceCode::NestedVersionChanged,
                "$[\"total\"]".to_owned(),
                json!("shop.money V1"),
                json!(name),
            )]
        );
    }
    assert!(found(&order(v1.clone()), &order(v1)).is_empty());
}

#[test]
fn a_recorded_version_and_a_plain_record_differ_in_both_directions() {
    let plain = order(money(SchemaShape::U64));
    let recorded = order(version("shop.money", 1, money(SchemaShape::U64)));
    let path = "$[\"total\"]".to_owned();
    assert_eq!(
        found(&plain, &recorded),
        [(
            DifferenceCode::NestedVersionUnrecorded,
            path.clone(),
            json!("no recorded version"),
            json!("shop.money V1"),
        )]
    );
    assert_eq!(
        found(&recorded, &plain),
        [(
            DifferenceCode::NestedVersionChanged,
            path,
            json!("shop.money V1"),
            json!("no recorded version"),
        )]
    );
}

#[test]
fn an_unrecorded_version_does_not_hide_inner_drift() {
    let plain = order(money(SchemaShape::U64));
    let drifted = order(version("shop.money", 2, money(SchemaShape::U32)));
    let codes = found(&plain, &drifted)
        .into_iter()
        .map(|(code, path, _, _)| (code, path))
        .collect::<Vec<_>>();
    assert_eq!(
        codes,
        [
            (
                DifferenceCode::NestedVersionUnrecorded,
                "$[\"total\"]".to_owned()
            ),
            (
                DifferenceCode::ShapeKindChanged,
                "$[\"total\"][\"cents\"]".to_owned()
            ),
        ]
    );
}

#[test]
fn a_version_nested_inside_a_version_reports_each_level() {
    let tax = |recorded: bool| {
        let rate = record(vec![field("rate", SchemaShape::U32)]);
        if recorded {
            version("shop.tax", 1, rate)
        } else {
            rate
        }
    };
    let total = |number, recorded| {
        version(
            "shop.money",
            number,
            record(vec![
                field("cents", SchemaShape::U64),
                field("tax", tax(recorded)),
            ]),
        )
    };
    let codes = found(&order(total(1, false)), &order(total(2, true)))
        .into_iter()
        .map(|(code, path, _, _)| (code, path))
        .collect::<Vec<_>>();
    assert_eq!(
        codes,
        [
            (
                DifferenceCode::NestedVersionChanged,
                "$[\"total\"]".to_owned()
            ),
            (
                DifferenceCode::NestedVersionUnrecorded,
                "$[\"total\"][\"tax\"]".to_owned()
            ),
        ]
    );
}

#[test]
fn an_old_record_variant_payload_is_an_unrecorded_version() {
    // A ledger frozen before recorded versions stores `Paid(Money)` as a record variant.
    let payment = |schema| {
        record(vec![field(
            "payment",
            enumeration(
                "Paid",
                SchemaVariantShape::Newtype {
                    schema: Box::new(schema),
                },
            ),
        )])
    };
    let old = payment(money(SchemaShape::U64));
    let recorded = payment(version("shop.money", 1, money(SchemaShape::U64)));
    let path = "$[\"payment\"].variant[\"Paid\"].variant_value".to_owned();
    assert_eq!(
        found(&old, &recorded),
        [(
            DifferenceCode::NestedVersionUnrecorded,
            path.clone(),
            json!("no recorded version"),
            json!("shop.money V1"),
        )]
    );
    assert_eq!(
        found(&recorded, &old),
        [(
            DifferenceCode::NestedVersionChanged,
            path,
            json!("shop.money V1"),
            json!("no recorded version"),
        )]
    );
    // Other payload families still report a changed variant kind.
    let unit = record(vec![field(
        "payment",
        enumeration("Paid", SchemaVariantShape::Unit),
    )]);
    assert_eq!(
        found(&unit, &recorded)[0].0,
        DifferenceCode::VariantKindChanged
    );
}

#[test]
fn nested_version_codes_carry_their_own_hints() {
    let general = DifferenceCode::ShapeKindChanged.hint();
    let changed = DifferenceCode::NestedVersionChanged.hint();
    let unrecorded = DifferenceCode::NestedVersionUnrecorded.hint();
    assert!(
        changed.starts_with("Make the field hold the nested version recorded in the frozen entry")
    );
    assert!(unrecorded.contains("record-nested"));
    assert_ne!(changed, general);
    let plain = order(money(SchemaShape::U64));
    let recorded = order(version("shop.money", 1, money(SchemaShape::U32)));
    let hints = compare_shapes(&plain, &recorded)
        .into_iter()
        .map(|difference| (difference.code, difference.hint))
        .collect::<Vec<_>>();
    assert_eq!(
        hints,
        [
            (
                DifferenceCode::NestedVersionUnrecorded,
                unrecorded.to_owned()
            ),
            (DifferenceCode::ShapeKindChanged, general.to_owned()),
        ]
    );
}

/// Every place a nested version can stand, around one field value.
fn placements(value: SchemaShape) -> Vec<SchemaShape> {
    let boxed = || Box::new(value.clone());
    vec![
        value.clone(),
        SchemaShape::Option { value: boxed() },
        SchemaShape::Sequence { value: boxed() },
        SchemaShape::Array {
            value: boxed(),
            length: 2,
        },
        SchemaShape::Map { value: boxed() },
        SchemaShape::Set {
            value: boxed(),
            membership: membership("example:exact:v1"),
        },
        SchemaShape::Tuple {
            items: vec![SchemaShape::U8, value.clone()],
        },
        record(vec![field("inner", value.clone())]),
        enumeration("Paid", SchemaVariantShape::Newtype { schema: boxed() }),
        enumeration(
            "Pair",
            SchemaVariantShape::Tuple {
                items: vec![SchemaShape::U8, value.clone()],
            },
        ),
        enumeration(
            "Named",
            SchemaVariantShape::Record {
                fields: vec![field("inner", value)],
            },
        ),
    ]
}

#[test]
fn every_nested_version_finding_path_resolves_in_both_shapes() {
    let tax = |number: Option<u32>| {
        let rate = record(vec![field("rate", SchemaShape::U32)]);
        number.map_or(rate.clone(), |number| version("shop.tax", number, rate))
    };
    let money = |number: Option<u32>, tax: SchemaShape, cents| {
        let value = record(vec![field("cents", cents), field("tax", tax)]);
        number.map_or(value.clone(), |number| version("shop.money", number, value))
    };
    let mut values = Vec::new();
    for outer in [None, Some(1), Some(2)] {
        for inner in [None, Some(1)] {
            for cents in [SchemaShape::U64, SchemaShape::U32] {
                values.extend(placements(money(outer, tax(inner), cents)));
            }
        }
    }
    let mut checked = 0;
    for expected in &values {
        for actual in &values {
            for difference in compare_shapes(expected, actual) {
                if !matches!(
                    difference.code,
                    DifferenceCode::NestedVersionChanged | DifferenceCode::NestedVersionUnrecorded
                ) {
                    continue;
                }
                let frozen = order(expected.clone()).normalized();
                let observed = order(actual.clone()).normalized();
                let path = [
                    vec![PathSegment::Field {
                        name: "total".into(),
                    }],
                    difference.path.clone(),
                ]
                .concat();
                let frozen = shape_at(&frozen, &path);
                let observed = shape_at(&observed, &path);
                let readable = readable_path(&path);
                let (Some(frozen), Some(observed)) = (frozen, observed) else {
                    panic!("{readable} does not resolve in both shapes");
                };
                // The finding stands where one side records a version and the other does not, or another.
                let recorded = |shape: &SchemaShape| matches!(shape, SchemaShape::Version { .. });
                match difference.code {
                    DifferenceCode::NestedVersionUnrecorded => {
                        assert!(!recorded(&frozen) && recorded(&observed), "{readable}");
                        // Recording the observed identity wraps exactly the frozen record, once.
                        let SchemaShape::Version {
                            stable_name,
                            version,
                            ..
                        } = &observed
                        else {
                            unreachable!("checked above");
                        };
                        let mut rewritten = order(expected.clone()).normalized();
                        assert!(record_version_at(
                            &mut rewritten,
                            &path,
                            stable_name,
                            *version
                        ));
                        let mut rewritten = rewritten.normalized();
                        assert_eq!(
                            shape_at(&rewritten, &path),
                            Some(SchemaShape::Version {
                                stable_name: stable_name.clone(),
                                version: *version,
                                value: Box::new(frozen.clone()),
                            }),
                            "{readable}"
                        );
                        assert!(!record_version_at(&mut rewritten, &path, stable_name, 1));
                    }
                    _ => assert!(recorded(&frozen), "{readable}"),
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 100, "{checked}");
}

#[test]
fn nested_versions_are_found_at_the_paths_that_check_prints() {
    let money = |number| {
        version(
            "shop.money",
            number,
            record(vec![field("cents", SchemaShape::U64)]),
        )
    };
    let found = |shape: &SchemaShape| {
        nested_versions(shape)
            .into_iter()
            .map(|found| {
                format!(
                    "{} {} V{}",
                    readable_path(&found.path),
                    found.stable_name,
                    found.version
                )
            })
            .collect::<Vec<_>>()
    };
    let pinned = placements(money(1)).iter().map(found).collect::<Vec<_>>();
    let expected: [&[&str]; 11] = [
        &["$ shop.money V1"],
        &["$.option_value shop.money V1"],
        &["$.sequence_item shop.money V1"],
        &["$.array_item shop.money V1"],
        &["$.map_value shop.money V1"],
        &["$.set_item shop.money V1"],
        &["$[1] shop.money V1"],
        &[r#"$["inner"] shop.money V1"#],
        &[r#"$.variant["Paid"].variant_value shop.money V1"#],
        &[r#"$.variant["Pair"][1] shop.money V1"#],
        &[r#"$.variant["Named"]["inner"] shop.money V1"#],
    ];
    assert_eq!(pinned, expected);
    // The same paths as the comparison reports for another version there.
    for (one, two) in placements(money(1)).iter().zip(placements(money(2))) {
        let changed = compare_shapes(one, &two)
            .into_iter()
            .map(|difference| difference.path)
            .collect::<Vec<_>>();
        let paths = nested_versions(one)
            .into_iter()
            .map(|found| found.path)
            .collect::<Vec<_>>();
        assert_eq!(paths, changed);
    }
    // A version inside a version, in path order.
    let tax = version("shop.tax", 2, record(vec![field("rate", SchemaShape::U32)]));
    let outer = version("shop.money", 1, record(vec![field("tax", tax)]));
    assert_eq!(
        found(&record(vec![field("total", outer)])),
        [
            r#"$["total"] shop.money V1"#,
            r#"$["total"]["tax"] shop.tax V2"#,
        ]
    );
}
