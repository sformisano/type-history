use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;
use type_history_core::resolved::{SchemaField, SchemaShape, SchemaVariant, SchemaVariantShape};

use super::{DifferenceCode, PathSegment, SchemaDifference};

/// Compare normalized descriptors, retaining independent sibling differences.
pub fn compare_shapes(expected: &SchemaShape, actual: &SchemaShape) -> Vec<SchemaDifference> {
    let mut differences = Differences(Vec::new());
    differences.shape(
        &expected.clone().normalized(),
        &actual.clone().normalized(),
        &[],
    );
    differences.0.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.code.as_str().cmp(right.code.as_str()))
    });
    differences.0
}

struct Differences(Vec<SchemaDifference>);

impl Differences {
    fn push<E: Serialize, A: Serialize>(
        &mut self,
        code: DifferenceCode,
        path: &[PathSegment],
        expected: E,
        actual: A,
    ) {
        self.0.push(SchemaDifference {
            code,
            path: path.to_vec(),
            expected: serde_json::to_value(expected).expect("schema descriptors serialize"),
            actual: serde_json::to_value(actual).expect("schema descriptors serialize"),
            hint: code.hint().to_owned(),
        });
    }

    fn shape(&mut self, expected: &SchemaShape, actual: &SchemaShape, path: &[PathSegment]) {
        if expected == actual {
            return;
        }
        match (expected, actual) {
            (SchemaShape::Record { fields: a }, SchemaShape::Record { fields: b }) => {
                self.fields(a, b, path)
            }
            (SchemaShape::Enum { variants: a }, SchemaShape::Enum { variants: b }) => {
                self.variants(a, b, path)
            }
            (SchemaShape::Option { value: a }, SchemaShape::Option { value: b }) => {
                self.shape(a, b, &child(path, PathSegment::OptionValue));
            }
            (SchemaShape::Sequence { value: a }, SchemaShape::Sequence { value: b }) => {
                self.shape(a, b, &child(path, PathSegment::SequenceItem));
            }
            (
                SchemaShape::Array {
                    value: a,
                    length: al,
                },
                SchemaShape::Array {
                    value: b,
                    length: bl,
                },
            ) => {
                if al != bl {
                    self.push(DifferenceCode::ArrayLengthChanged, path, al, bl);
                }
                self.shape(a, b, &child(path, PathSegment::ArrayItem));
            }
            (SchemaShape::Map { value: a }, SchemaShape::Map { value: b }) => {
                self.shape(a, b, &child(path, PathSegment::MapValue));
            }
            (
                SchemaShape::Set {
                    value: a,
                    membership: am,
                },
                SchemaShape::Set {
                    value: b,
                    membership: bm,
                },
            ) => {
                if am != bm {
                    self.push(DifferenceCode::MembershipChanged, path, am, bm);
                }
                self.shape(a, b, &child(path, PathSegment::SetItem));
            }
            (SchemaShape::Tuple { items: a }, SchemaShape::Tuple { items: b }) => {
                self.tuple(a, b, path);
            }
            (SchemaShape::Profile { profile: a }, SchemaShape::Profile { profile: b }) => {
                self.push(DifferenceCode::ProfileChanged, path, a, b)
            }
            (
                SchemaShape::Version {
                    stable_name: an,
                    version: av,
                    value: a,
                },
                SchemaShape::Version {
                    stable_name: bn,
                    version: bv,
                    value: b,
                },
            ) => {
                if (an, av) != (bn, bv) {
                    self.push(
                        DifferenceCode::NestedVersionChanged,
                        path,
                        format!("{an} V{av}"),
                        format!("{bn} V{bv}"),
                    );
                }
                self.shape(a, b, path);
            }
            // The frozen entry predates recorded versions, or the type became a history later.
            // Report it by name; the comparison itself stays exact.
            (
                SchemaShape::Record { .. },
                SchemaShape::Version {
                    stable_name,
                    version,
                    value,
                },
            ) => {
                self.push(
                    DifferenceCode::NestedVersionUnrecorded,
                    path,
                    "no recorded version",
                    format!("{stable_name} V{version}"),
                );
                self.shape(expected, value, path);
            }
            // The source no longer names a history version where one was recorded.
            (
                SchemaShape::Version {
                    stable_name,
                    version,
                    value,
                },
                SchemaShape::Record { .. },
            ) => {
                self.push(
                    DifferenceCode::NestedVersionChanged,
                    path,
                    format!("{stable_name} V{version}"),
                    "no recorded version",
                );
                self.shape(value, actual, path);
            }
            _ => self.push(DifferenceCode::ShapeKindChanged, path, expected, actual),
        }
    }

    fn fields(&mut self, expected: &[SchemaField], actual: &[SchemaField], path: &[PathSegment]) {
        let a: BTreeMap<_, _> = expected.iter().map(|field| (&field.name, field)).collect();
        let b: BTreeMap<_, _> = actual.iter().map(|field| (&field.name, field)).collect();
        for (name, expected) in &a {
            let path = child(
                path,
                PathSegment::Field {
                    name: (*name).clone(),
                },
            );
            if let Some(actual) = b.get(name) {
                if expected.presence != actual.presence {
                    self.push(
                        DifferenceCode::FieldPresenceChanged,
                        &path,
                        expected.presence,
                        actual.presence,
                    );
                }
                self.shape(&expected.schema, &actual.schema, &path);
            } else {
                self.push(DifferenceCode::FieldMissing, &path, expected, Value::Null);
            }
        }
        for (name, actual) in &b {
            if !a.contains_key(name) {
                self.push(
                    DifferenceCode::FieldAdded,
                    &child(
                        path,
                        PathSegment::Field {
                            name: (*name).clone(),
                        },
                    ),
                    Value::Null,
                    actual,
                );
            }
        }
    }

    fn variants(
        &mut self,
        expected: &[SchemaVariant],
        actual: &[SchemaVariant],
        path: &[PathSegment],
    ) {
        let a: BTreeMap<_, _> = expected
            .iter()
            .map(|variant| (&variant.name, variant))
            .collect();
        let b: BTreeMap<_, _> = actual
            .iter()
            .map(|variant| (&variant.name, variant))
            .collect();
        for (name, expected) in &a {
            let path = child(
                path,
                PathSegment::Variant {
                    name: (*name).clone(),
                },
            );
            if let Some(actual) = b.get(name) {
                self.variant(&expected.shape, &actual.shape, &path);
            } else {
                self.push(DifferenceCode::VariantMissing, &path, expected, Value::Null);
            }
        }
        for (name, actual) in &b {
            if !a.contains_key(name) {
                self.push(
                    DifferenceCode::VariantAdded,
                    &child(
                        path,
                        PathSegment::Variant {
                            name: (*name).clone(),
                        },
                    ),
                    Value::Null,
                    actual,
                );
            }
        }
    }

    fn variant(
        &mut self,
        expected: &SchemaVariantShape,
        actual: &SchemaVariantShape,
        path: &[PathSegment],
    ) {
        match (expected, actual) {
            (SchemaVariantShape::Unit, SchemaVariantShape::Unit) => {}
            (
                SchemaVariantShape::Newtype { schema: a },
                SchemaVariantShape::Newtype { schema: b },
            ) => self.shape(a, b, &child(path, PathSegment::VariantValue)),
            (
                SchemaVariantShape::Record { fields: a },
                SchemaVariantShape::Record { fields: b },
            ) => self.fields(a, b, path),
            (SchemaVariantShape::Tuple { items: a }, SchemaVariantShape::Tuple { items: b }) => {
                self.tuple(a, b, path);
            }
            // Normalization stores a record newtype payload as a record variant.
            // A nested version stays a newtype, so compare it as that payload.
            (
                SchemaVariantShape::Record { fields },
                SchemaVariantShape::Newtype { schema: version },
            ) if matches!(**version, SchemaShape::Version { .. }) => self.shape(
                &SchemaShape::Record {
                    fields: fields.clone(),
                },
                version,
                &child(path, PathSegment::VariantValue),
            ),
            (
                SchemaVariantShape::Newtype { schema: version },
                SchemaVariantShape::Record { fields },
            ) if matches!(**version, SchemaShape::Version { .. }) => self.shape(
                version,
                &SchemaShape::Record {
                    fields: fields.clone(),
                },
                &child(path, PathSegment::VariantValue),
            ),
            _ => self.push(DifferenceCode::VariantKindChanged, path, expected, actual),
        }
    }

    fn tuple(&mut self, expected: &[SchemaShape], actual: &[SchemaShape], path: &[PathSegment]) {
        if expected.len() != actual.len() {
            self.push(
                DifferenceCode::TupleLengthChanged,
                path,
                expected.len(),
                actual.len(),
            );
        }
        for index in 0..expected.len().max(actual.len()) {
            let path = child(path, PathSegment::TupleItem { index });
            match (expected.get(index), actual.get(index)) {
                (Some(expected), Some(actual)) => self.shape(expected, actual, &path),
                (expected, actual) => {
                    self.push(DifferenceCode::ShapeKindChanged, &path, expected, actual)
                }
            }
        }
    }
}

fn child(path: &[PathSegment], segment: PathSegment) -> Vec<PathSegment> {
    let mut result = path.to_vec();
    result.push(segment);
    result
}
