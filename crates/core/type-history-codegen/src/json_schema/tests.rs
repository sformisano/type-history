use super::normalize::normalize;
use super::{parse, record, JsonSchemaDocument, JsonSchemaErrorReason};
use crate::canonical;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use type_history_core::resolved::{
    FieldPresence, Membership, SchemaField, SchemaShape, SchemaVariant, SchemaVariantShape,
    StorageProfile,
};

const IDENTITY: &str = "urn:typehistory:schema:billing.account.record";

fn field(name: &str, schema: SchemaShape) -> SchemaField {
    SchemaField {
        name: name.to_owned(),
        presence: FieldPresence::Required,
        schema,
    }
}

fn optional_field(name: &str, value: SchemaShape) -> SchemaField {
    SchemaField {
        name: name.to_owned(),
        presence: FieldPresence::Optional,
        schema: SchemaShape::Option {
            value: Box::new(value),
        },
    }
}

fn every_node_kind() -> SchemaShape {
    SchemaShape::Record {
        fields: vec![
            field("flag", SchemaShape::Bool),
            field("text", SchemaShape::String),
            field("i8", SchemaShape::I8),
            field("i16", SchemaShape::I16),
            field("i32", SchemaShape::I32),
            field("i64", SchemaShape::I64),
            field("i128", SchemaShape::I128),
            field("u8", SchemaShape::U8),
            field("u16", SchemaShape::U16),
            field("u32", SchemaShape::U32),
            field("u64", SchemaShape::U64),
            field("u128", SchemaShape::U128),
            field("bytes", SchemaShape::Bytes),
            optional_field("optional", SchemaShape::U64),
            field(
                "sequence",
                SchemaShape::Sequence {
                    value: Box::new(SchemaShape::String),
                },
            ),
            field(
                "array",
                SchemaShape::Array {
                    value: Box::new(SchemaShape::U8),
                    length: 4,
                },
            ),
            field(
                "map",
                SchemaShape::Map {
                    value: Box::new(SchemaShape::String),
                },
            ),
            field(
                "set",
                SchemaShape::Set {
                    value: Box::new(SchemaShape::U8),
                    membership: Membership {
                        id: "example:exact:v1".to_owned(),
                        parameters: vec![Membership {
                            id: "example:nested:v1".to_owned(),
                            parameters: vec![],
                        }],
                    },
                },
            ),
            field(
                "tuple",
                SchemaShape::Tuple {
                    items: vec![SchemaShape::Bool],
                },
            ),
            field(
                "nested",
                SchemaShape::Record {
                    fields: vec![optional_field(
                        "inner",
                        SchemaShape::Record { fields: vec![] },
                    )],
                },
            ),
            field(
                "unit_only",
                SchemaShape::Enum {
                    variants: vec![
                        SchemaVariant {
                            name: "B".to_owned(),
                            shape: SchemaVariantShape::Unit,
                        },
                        SchemaVariant {
                            name: "A".to_owned(),
                            shape: SchemaVariantShape::Unit,
                        },
                    ],
                },
            ),
            field(
                "single_unit",
                SchemaShape::Enum {
                    variants: vec![SchemaVariant {
                        name: "Only".to_owned(),
                        shape: SchemaVariantShape::Unit,
                    }],
                },
            ),
            field("choice", choice()),
            field(
                "profiles",
                SchemaShape::Tuple {
                    items: [
                        StorageProfile::Finite32,
                        StorageProfile::Finite64,
                        StorageProfile::UuidText,
                        StorageProfile::DecimalText,
                        StorageProfile::Date,
                        StorageProfile::LocalTime,
                        StorageProfile::LocalDateTime,
                        StorageProfile::UtcInstant,
                        StorageProfile::OffsetDateTime,
                    ]
                    .into_iter()
                    .map(|profile| SchemaShape::Profile { profile })
                    .collect(),
                },
            ),
        ],
    }
}

fn choice() -> SchemaShape {
    SchemaShape::Enum {
        variants: vec![
            SchemaVariant {
                name: "Disabled".to_owned(),
                shape: SchemaVariantShape::Unit,
            },
            SchemaVariant {
                name: "Count".to_owned(),
                shape: SchemaVariantShape::Newtype {
                    schema: Box::new(SchemaShape::U64),
                },
            },
            SchemaVariant {
                name: "Pair".to_owned(),
                shape: SchemaVariantShape::Tuple {
                    items: vec![SchemaShape::U64, SchemaShape::String],
                },
            },
            SchemaVariant {
                name: "Single".to_owned(),
                shape: SchemaVariantShape::Tuple {
                    items: vec![SchemaShape::Bool],
                },
            },
            SchemaVariant {
                name: "Named".to_owned(),
                shape: SchemaVariantShape::Record {
                    fields: vec![optional_field("value", SchemaShape::String)],
                },
            },
        ],
    }
}

#[test]
fn every_node_kind_round_trips_through_the_written_document() {
    let shape = every_node_kind().normalized();
    let document = JsonSchemaDocument::from_shape(&shape, IDENTITY);
    assert_eq!(document.identity(), IDENTITY);
    assert_eq!(document.shape(), shape);
    assert_eq!(
        JsonSchemaDocument::from_normalized(document.as_value().clone()).expect("stored form"),
        document
    );
}

#[test]
fn written_documents_are_fixed_points_of_normalization() {
    let document = JsonSchemaDocument::from_shape(&every_node_kind(), IDENTITY);
    let mut value = document.as_value().clone();
    normalize(&mut value).expect("normalizes");
    assert_eq!(&value, document.as_value());
}

#[test]
fn reference_state_document_matches_the_agreed_form() {
    let shape = record(vec![
        field("country_code", SchemaShape::String),
        field("credited_funds_minor", SchemaShape::U128),
        field("currency_code", SchemaShape::String),
        field("debited_funds_minor", SchemaShape::U128),
        field("owner_display_name", SchemaShape::String),
    ]);
    let document = JsonSchemaDocument::from_shape(&shape, IDENTITY);
    assert_eq!(
        document.as_value(),
        &json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "$id": "urn:typehistory:schema:billing.account.record",
            "type": "object",
            "properties": {
                "country_code": {"type": "string"},
                "credited_funds_minor": {"type": "integer", "format": "uint128", "minimum": 0},
                "currency_code": {"type": "string"},
                "debited_funds_minor": {"type": "integer", "format": "uint128", "minimum": 0},
                "owner_display_name": {"type": "string"}
            },
            "required": [
                "country_code",
                "credited_funds_minor",
                "currency_code",
                "debited_funds_minor",
                "owner_display_name"
            ],
            "additionalProperties": false
        })
    );
}

#[test]
fn normalization_rewrites_every_schemars_optional_encoding_to_one_wrapper() {
    let raw = json!({
        "title": "Root",
        "description": "doc comment",
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "typed": {"type": ["integer", "null"], "format": "uint64", "minimum": 0},
            "listed": {"type": ["string", "null"], "enum": ["B", "A", null]},
            "constant": {"type": ["string", "null"], "enum": ["Only", null]},
            "wrapped": {"anyOf": [{"oneOf": [{"type": "string", "const": "Unit"}]}, {"type": "null"}]},
            "present": {"type": "string", "description": "field doc"}
        },
        "required": ["present", "typed", "listed", "constant", "wrapped"]
    });
    let document = JsonSchemaDocument::from_export(raw, IDENTITY).expect("normalizes");
    let optional = |inner: Value| json!({"anyOf": [inner, {"type": "null"}]});
    assert_eq!(
        document.as_value(),
        &json!({
            "$schema": JsonSchemaDocument::META_SCHEMA,
            "$id": IDENTITY.to_owned(),
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "typed": optional(json!({"type": "integer", "format": "uint64", "minimum": 0})),
                "listed": optional(json!({"type": "string", "enum": ["A", "B"]})),
                "constant": optional(json!({"const": "Only"})),
                "wrapped": optional(json!({"oneOf": [{"const": "Unit"}]})),
                "present": {"type": "string"}
            },
            "required": ["constant", "listed", "present", "typed", "wrapped"]
        })
    );
    let shape = document.shape();
    let SchemaShape::Record { fields } = &shape else {
        panic!("record");
    };
    assert_eq!(
        fields
            .iter()
            .map(|field| (field.name.as_str(), field.presence))
            .collect::<Vec<_>>(),
        vec![
            ("constant", FieldPresence::Required),
            ("listed", FieldPresence::Required),
            ("present", FieldPresence::Required),
            ("typed", FieldPresence::Required),
            ("wrapped", FieldPresence::Required),
        ]
    );
}

#[test]
fn normalization_splits_grouped_unit_variants_and_sorts_variants() {
    let raw = json!({
        "$schema": JsonSchemaDocument::META_SCHEMA,
        "$id": IDENTITY.to_owned(),
        "oneOf": [
            {"type": "object", "properties": {"Count": {"type": "integer", "format": "uint64", "minimum": 0}}, "required": ["Count"], "additionalProperties": false},
            {"type": "string", "enum": ["Z", "Disabled"]}
        ]
    });
    let mut value = raw;
    normalize(&mut value).expect("normalizes");
    let entries = value["oneOf"].as_array().expect("entries").clone();
    assert_eq!(entries[0]["required"], json!(["Count"]));
    assert_eq!(entries[1], json!({"const": "Disabled"}));
    assert_eq!(entries[2], json!({"const": "Z"}));
    let SchemaShape::Enum { variants } = parse(&value).expect("enum") else {
        panic!("enum")
    };
    assert_eq!(
        variants
            .iter()
            .map(|variant| variant.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Count", "Disabled", "Z"]
    );
}

#[test]
fn a_newtype_variant_holding_a_record_reads_as_a_record_variant() {
    let inner = SchemaShape::Record {
        fields: vec![field("value", SchemaShape::String)],
    };
    let newtype = SchemaShape::Enum {
        variants: vec![
            SchemaVariant {
                name: "Built".to_owned(),
                shape: SchemaVariantShape::Newtype {
                    schema: Box::new(inner.clone()),
                },
            },
            SchemaVariant {
                name: "Empty".to_owned(),
                shape: SchemaVariantShape::Unit,
            },
        ],
    };
    let SchemaShape::Record { fields } = inner else {
        panic!("record")
    };
    let record_variant = SchemaShape::Enum {
        variants: vec![
            SchemaVariant {
                name: "Built".to_owned(),
                shape: SchemaVariantShape::Record { fields },
            },
            SchemaVariant {
                name: "Empty".to_owned(),
                shape: SchemaVariantShape::Unit,
            },
        ],
    };
    let written = JsonSchemaDocument::from_shape(&newtype, IDENTITY);
    assert_eq!(
        written,
        JsonSchemaDocument::from_shape(&record_variant, IDENTITY)
    );
    assert_eq!(written.shape(), record_variant);
}

#[test]
fn distinct_shapes_produce_distinct_canonical_bytes() {
    let shapes = [
        SchemaShape::Array {
            value: Box::new(SchemaShape::U8),
            length: 4,
        },
        SchemaShape::Array {
            value: Box::new(SchemaShape::U8),
            length: 5,
        },
        SchemaShape::Bytes,
        SchemaShape::Option {
            value: Box::new(SchemaShape::Bytes),
        },
        SchemaShape::Sequence {
            value: Box::new(SchemaShape::Option {
                value: Box::new(SchemaShape::U8),
            }),
        },
        SchemaShape::Option {
            value: Box::new(SchemaShape::U64),
        },
        SchemaShape::Option {
            value: Box::new(SchemaShape::U128),
        },
        SchemaShape::U8,
        SchemaShape::I8,
        SchemaShape::Enum {
            variants: vec![SchemaVariant {
                name: "A".to_owned(),
                shape: SchemaVariantShape::Unit,
            }],
        },
        SchemaShape::Enum {
            variants: vec![
                SchemaVariant {
                    name: "A".to_owned(),
                    shape: SchemaVariantShape::Record { fields: vec![] },
                },
                SchemaVariant {
                    name: "B".to_owned(),
                    shape: SchemaVariantShape::Unit,
                },
            ],
        },
        SchemaShape::Enum {
            variants: vec![
                SchemaVariant {
                    name: "A".to_owned(),
                    shape: SchemaVariantShape::Unit,
                },
                SchemaVariant {
                    name: "B".to_owned(),
                    shape: SchemaVariantShape::Unit,
                },
            ],
        },
        record(vec![field("a", SchemaShape::String)]),
        record(vec![optional_field("a", SchemaShape::String)]),
        SchemaShape::Map {
            value: Box::new(SchemaShape::String),
        },
        SchemaShape::Set {
            value: Box::new(SchemaShape::U8),
            membership: Membership {
                id: "example:exact:v1".to_owned(),
                parameters: vec![],
            },
        },
        SchemaShape::Tuple {
            items: vec![SchemaShape::String],
        },
        SchemaShape::Profile {
            profile: StorageProfile::UuidText,
        },
    ];
    let mut seen = BTreeSet::new();
    for shape in &shapes {
        let document = JsonSchemaDocument::from_shape(shape, IDENTITY);
        assert!(
            seen.insert(document.canonical_bytes().expect("canonical")),
            "collision for {shape:?}"
        );
        assert_eq!(&document.shape(), &shape.clone().normalized());
    }
}

#[test]
fn loader_rejects_documents_outside_the_subset() {
    let root = |body: Value| {
        let mut object = body.as_object().expect("object").clone();
        object.insert("$schema".to_owned(), JsonSchemaDocument::META_SCHEMA.into());
        object.insert("$id".to_owned(), IDENTITY.to_owned().into());
        Value::Object(object)
    };
    let cases: Vec<(Value, JsonSchemaErrorReason)> = vec![
        (
            root(json!({"$ref": "#/$defs/x"})),
            JsonSchemaErrorReason::Reference,
        ),
        (
            root(json!({"type": "object", "properties": {}, "required": []})),
            JsonSchemaErrorReason::AdditionalProperties,
        ),
        (
            root(json!({"type": "integer"})),
            JsonSchemaErrorReason::IntegerFormat,
        ),
        (
            root(json!({"type": "integer", "format": "uint8", "minimum": 0, "maximum": 256})),
            JsonSchemaErrorReason::IntegerBounds,
        ),
        (
            root(json!({"type": "integer", "format": "uint64"})),
            JsonSchemaErrorReason::IntegerBounds,
        ),
        (
            root(json!({"type": "string", "pattern": "x"})),
            JsonSchemaErrorReason::UnknownKeyword("pattern".to_owned()),
        ),
        (
            root(
                json!({"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 2}),
            ),
            JsonSchemaErrorReason::ArrayLength,
        ),
        (
            root(json!({"type": "number"})),
            JsonSchemaErrorReason::Profile,
        ),
        (
            root(json!({"type": "array", "items": {"type": "string"}, "uniqueItems": true})),
            JsonSchemaErrorReason::UncertifiedSet,
        ),
        (
            root(
                json!({"type": "array", "items": {"type": "string"}, "x-type-history-membership": {"id": "", "parameters": []}}),
            ),
            JsonSchemaErrorReason::Membership,
        ),
        (
            root(json!({"type": "string", "x-type-history-profile": "type-history:unknown:v1"})),
            JsonSchemaErrorReason::Profile,
        ),
        (
            root(json!({"type": "number", "x-type-history-profile": "type-history:uuid-text:v1"})),
            JsonSchemaErrorReason::Profile,
        ),
        (
            root(
                json!({"type": "object", "properties": {}, "required": [], "additionalProperties": {"type": "string"}}),
            ),
            JsonSchemaErrorReason::UnknownKeyword("properties".to_owned()),
        ),
        (
            root(json!({"type": "array", "prefixItems": [], "minItems": 0, "maxItems": 0})),
            JsonSchemaErrorReason::Tuple,
        ),
        (
            root(json!({"oneOf": [{"type": "string"}]})),
            JsonSchemaErrorReason::Variant,
        ),
        (
            root(json!({"anyOf": [{"type": "string"}, {"type": "integer", "format": "int32"}]})),
            JsonSchemaErrorReason::Option,
        ),
    ];
    for (value, expected) in cases {
        let error = JsonSchemaDocument::from_normalized(value.clone()).expect_err("rejected");
        assert_eq!(error.reason, expected, "{value}");
    }

    let mut denormalized = JsonSchemaDocument::from_shape(&every_node_kind(), IDENTITY)
        .as_value()
        .clone();
    denormalized["properties"]["flag"]["title"] = "Flag".into();
    assert_eq!(
        JsonSchemaDocument::from_normalized(denormalized)
            .expect_err("title is stripped")
            .reason,
        JsonSchemaErrorReason::NotNormalized
    );
    assert_eq!(
        JsonSchemaDocument::from_normalized(json!({"type": "string"}))
            .expect_err("missing dialect")
            .reason,
        JsonSchemaErrorReason::MetaSchema
    );
    assert_eq!(
        JsonSchemaDocument::from_normalized(
            json!({"$schema": JsonSchemaDocument::META_SCHEMA, "type": "string"})
        )
        .expect_err("missing identity")
        .reason,
        JsonSchemaErrorReason::Identity
    );
}

#[test]
fn required_nullable_and_optional_nullable_fields_remain_distinct() {
    let nullable = SchemaShape::Option {
        value: Box::new(SchemaShape::String),
    };
    let required = record(vec![SchemaField {
        name: "value".to_owned(),
        presence: FieldPresence::Required,
        schema: nullable.clone(),
    }]);
    let optional = record(vec![SchemaField {
        name: "value".to_owned(),
        presence: FieldPresence::Optional,
        schema: nullable,
    }]);
    let required = JsonSchemaDocument::from_shape(&required, IDENTITY);
    let optional = JsonSchemaDocument::from_shape(&optional, IDENTITY);
    assert_eq!(required.as_value()["required"], json!(["value"]));
    assert_eq!(optional.as_value()["required"], json!([]));
    assert_ne!(
        required.canonical_bytes().unwrap(),
        optional.canonical_bytes().unwrap()
    );
    assert_eq!(required.shape().clone().normalized(), required.shape());
    assert_eq!(optional.shape().clone().normalized(), optional.shape());
}

#[test]
fn nested_optional_documents_are_rejected() {
    let nested = json!({
        "$schema": JsonSchemaDocument::META_SCHEMA,
        "$id": IDENTITY.to_owned(),
        "anyOf": [{"anyOf": [{"type": "string"}, {"type": "null"}]}, {"type": "null"}]
    });
    assert_eq!(
        JsonSchemaDocument::from_normalized(nested)
            .expect_err("nested option")
            .reason,
        JsonSchemaErrorReason::Option
    );
}

#[test]
fn serde_round_trip_preserves_normalized_bytes() {
    let document = JsonSchemaDocument::from_shape(&every_node_kind(), IDENTITY);
    let bytes = canonical::to_vec(&document).expect("canonical");
    let decoded: JsonSchemaDocument = serde_json::from_slice(&bytes).expect("decodes");
    assert_eq!(decoded, document);
    assert_eq!(bytes, document.canonical_bytes().expect("bytes"));
}

fn money(stable_name: &str, version: u32) -> SchemaShape {
    SchemaShape::Version {
        stable_name: stable_name.to_owned(),
        version,
        value: Box::new(record(vec![field("cents", SchemaShape::U64)])),
    }
}

#[test]
fn nested_versions_round_trip_and_invalid_identities_are_rejected() {
    let shape = record(vec![
        field("total", money("shop.money", 1)),
        optional_field("refund", money("shop.money", 2)),
    ]);
    let document = JsonSchemaDocument::from_shape(&shape, IDENTITY);
    assert_eq!(document.shape(), shape.clone().normalized());
    assert_eq!(
        document.as_value()["properties"]["total"]["x-type-history-version"],
        json!({"stable_name": "shop.money", "version": 1})
    );
    assert_eq!(
        JsonSchemaDocument::from_normalized(document.as_value().clone()).unwrap(),
        document
    );
    let identity = |value: Value| {
        let mut changed = document.as_value().clone();
        changed["properties"]["total"]["x-type-history-version"] = value;
        changed
    };
    let total = "/properties/total";
    let mut root_keyword = document.as_value().clone();
    root_keyword["x-type-history-version"] = json!({"stable_name": "shop.order", "version": 1});
    let mut on_map = document.as_value().clone();
    on_map["properties"]["total"] = json!({
        "type": "object", "additionalProperties": {"type": "string"},
        "x-type-history-version": {"stable_name": "shop.money", "version": 1}
    });
    let mut on_array = document.as_value().clone();
    on_array["properties"]["total"] = json!({
        "type": "array", "items": {"type": "string"},
        "x-type-history-version": {"stable_name": "shop.money", "version": 1}
    });
    let keyword = || JsonSchemaErrorReason::UnknownKeyword("x-type-history-version".to_owned());
    let cases = [
        (root_keyword, "", JsonSchemaErrorReason::NestedVersion),
        (on_map, total, keyword()),
        (on_array, total, keyword()),
        (
            identity(json!({"stable_name": "shop.money", "version": 0})),
            total,
            JsonSchemaErrorReason::NestedVersion,
        ),
        (
            identity(json!({"stable_name": "shop.money", "version": 1, "extra": true})),
            total,
            JsonSchemaErrorReason::NestedVersion,
        ),
        (
            identity(json!({"stable_name": "Shop.Money", "version": 1})),
            total,
            JsonSchemaErrorReason::NestedVersion,
        ),
        (
            identity(json!({"stable_name": "", "version": 1})),
            total,
            JsonSchemaErrorReason::NestedVersion,
        ),
        (
            identity(json!({"stable_name": "shop.money", "version": "1"})),
            total,
            JsonSchemaErrorReason::NestedVersion,
        ),
    ];
    for (value, path, reason) in cases {
        let error = JsonSchemaDocument::from_normalized(value.clone()).expect_err("rejected");
        assert_eq!(
            (error.path.as_str(), error.reason),
            (path, reason),
            "{value}"
        );
    }
}

#[test]
fn an_export_keeps_nested_identities_and_rejects_a_root_one() {
    // The raw `schema_for!` form of a version: only the field it holds carries an identity.
    let raw = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "OrderV1",
        "type": "object",
        "properties": {
            "total": {
                "title": "MoneyV1",
                "type": "object",
                "x-type-history-version": {"stable_name": "shop.money", "version": 1},
                "properties": {"cents": {"type": "integer", "format": "uint64", "minimum": 0}},
                "required": ["cents"],
                "additionalProperties": false
            }
        },
        "required": ["total"],
        "additionalProperties": false
    });
    let document = JsonSchemaDocument::from_export(raw.clone(), IDENTITY).unwrap();
    assert_eq!(
        document,
        JsonSchemaDocument::from_shape(
            &record(vec![field("total", money("shop.money", 1))]),
            IDENTITY
        )
    );
    // No root output carries an identity, so a document that has one is malformed.
    let mut root = raw;
    root["x-type-history-version"] = json!({"stable_name": "shop.order", "version": 1});
    let error = JsonSchemaDocument::from_export(root, IDENTITY).expect_err("rejected");
    assert_eq!(
        (error.path.as_str(), error.reason),
        ("", JsonSchemaErrorReason::NestedVersion)
    );
}
