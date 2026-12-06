use type_history_core::resolved::{
    FieldPresence, SchemaField, SchemaShape, SchemaVariant, SchemaVariantShape,
};

use super::field_message;

fn version(stable_name: &str, version: u32, fields: Vec<SchemaField>) -> SchemaShape {
    SchemaShape::Version {
        stable_name: stable_name.to_owned(),
        version,
        value: Box::new(SchemaShape::Record { fields }),
    }
}

fn field(name: &str, schema: SchemaShape) -> SchemaField {
    SchemaField {
        name: name.to_owned(),
        presence: FieldPresence::Required,
        schema,
    }
}

#[test]
fn a_field_without_a_recorded_version_points_to_the_check() {
    assert_eq!(
        field_message("shop.order", 1, "count", &SchemaShape::U32),
        "shop.order V1 field `count` changed its frozen wire shape; restore its type/history \
         boundaries and add the next version. Run the frontend history check for details"
    );
}

#[test]
fn the_build_hint_lists_every_recorded_version_in_the_field() {
    let tax = version("shop.tax", 2, vec![field("rate", SchemaShape::U32)]);
    let money = version(
        "shop.money",
        1,
        vec![field("cents", SchemaShape::U64), field("tax", tax.clone())],
    );
    let schema = SchemaShape::Tuple {
        items: vec![
            SchemaShape::Option {
                value: Box::new(money.clone()),
            },
            SchemaShape::Enum {
                variants: vec![SchemaVariant {
                    name: "Paid".to_owned(),
                    shape: SchemaVariantShape::Newtype {
                        schema: Box::new(money),
                    },
                }],
            },
            SchemaShape::Map {
                value: Box::new(tax),
            },
        ],
    };
    assert_eq!(
        field_message("shop.order", 3, "total", &schema),
        "shop.order V3 field `total` changed its frozen wire shape; restore its type/history \
         boundaries and add the next version. This field records shop.money V1, shop.tax V2; \
         if it names the current alias, name that numbered version. Run the frontend history \
         check for details"
    );
}

#[test]
fn a_record_without_a_recorded_version_also_names_the_record_command() {
    let record = SchemaShape::Record {
        fields: vec![field("cents", SchemaShape::U64)],
    };
    let unrecorded = "If it holds a history version that the frozen entry does not record, \
         record that version with the frontend's record-nested command instead. ";
    assert_eq!(
        field_message("shop.order", 1, "total", &record),
        format!(
            "shop.order V1 field `total` changed its frozen wire shape; restore its type/history \
             boundaries and add the next version. {unrecorded}Run the frontend history check for \
             details"
        )
    );
    // At any depth, including inside a recorded version and as a record variant.
    let inside = version("shop.money", 1, vec![field("tax", record.clone())]);
    let variant = SchemaShape::Enum {
        variants: vec![SchemaVariant {
            name: "Paid".to_owned(),
            shape: SchemaVariantShape::Record { fields: vec![] },
        }],
    };
    for schema in [
        inside,
        variant,
        SchemaShape::Option {
            value: Box::new(record),
        },
    ] {
        assert!(field_message("shop.order", 1, "total", &schema).contains(unrecorded));
    }
    // A fully recorded field keeps only the recorded-version sentence.
    let recorded = version("shop.money", 1, vec![field("cents", SchemaShape::U64)]);
    assert!(!field_message("shop.order", 1, "total", &recorded).contains("record-nested"));
}
