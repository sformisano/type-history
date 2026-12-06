//! Stable differences between compiler-resolved wire schemas.

mod compare;
#[cfg(test)]
mod tests;

use std::fmt::{Display, Formatter, Result as FmtResult};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use type_history_core::resolved::{SchemaField, SchemaShape, SchemaVariantShape};

pub use compare::compare_shapes;

/// Stable v1 schema difference codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DifferenceCode {
    /// A previously present named field is absent.
    FieldMissing,
    /// A new named field appears in a frozen record.
    FieldAdded,
    /// A named field's omission rule changed.
    FieldPresenceChanged,
    /// Wire node kinds differ, or a tuple position is absent.
    ShapeKindChanged,
    /// A fixed array's element count changed.
    ArrayLengthChanged,
    /// A set's declared element equality changed.
    MembershipChanged,
    /// A logical storage profile changed.
    ProfileChanged,
    /// A nested history field names another history or another version.
    NestedVersionChanged,
    /// A frozen entry holds a nested history without its recorded version.
    NestedVersionUnrecorded,
    /// A previously present variant is absent.
    VariantMissing,
    /// A new variant appears in a frozen enum.
    VariantAdded,
    /// A variant's payload family changed.
    VariantKindChanged,
    /// A variant tuple's arity changed.
    TupleLengthChanged,
}

impl DifferenceCode {
    /// Stable machine spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FieldMissing => "field_missing",
            Self::FieldAdded => "field_added",
            Self::FieldPresenceChanged => "field_presence_changed",
            Self::ShapeKindChanged => "shape_kind_changed",
            Self::ArrayLengthChanged => "array_length_changed",
            Self::MembershipChanged => "membership_changed",
            Self::ProfileChanged => "profile_changed",
            Self::NestedVersionChanged => "nested_version_changed",
            Self::NestedVersionUnrecorded => "nested_version_unrecorded",
            Self::VariantMissing => "variant_missing",
            Self::VariantAdded => "variant_added",
            Self::VariantKindChanged => "variant_kind_changed",
            Self::TupleLengthChanged => "tuple_length_changed",
        }
    }

    /// Suggested correction that preserves existing historical meanings.
    pub const fn hint(self) -> &'static str {
        match self {
            Self::NestedVersionChanged => {
                "Make the field hold the nested version recorded in the frozen entry, by its numbered name and not the current alias; for an intended change, restore the frozen schema and add the next containing-struct version."
            }
            Self::NestedVersionUnrecorded => {
                "The frozen entry records no version for the nested history at this field; record it with the frontend's record-nested command."
            }
            Self::FieldMissing
            | Self::FieldAdded
            | Self::FieldPresenceChanged
            | Self::ShapeKindChanged
            | Self::ArrayLengthChanged
            | Self::MembershipChanged
            | Self::ProfileChanged
            | Self::VariantMissing
            | Self::VariantAdded
            | Self::VariantKindChanged
            | Self::TupleLengthChanged => {
                "Restore the frozen schema and add the next containing-struct version for this change."
            }
        }
    }
}

impl Display for DifferenceCode {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.as_str())
    }
}

/// One unambiguous step through a wire schema.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PathSegment {
    /// A named record field.
    Field {
        /// Durable wire name.
        name: String,
    },
    /// The non-null value of an option.
    OptionValue,
    /// An element of a variable-length sequence.
    SequenceItem,
    /// An element of a fixed-length array.
    ArrayItem,
    /// The value contract of a string-keyed map.
    MapValue,
    /// The element contract of a set.
    SetItem,
    /// A named enum variant.
    Variant {
        /// Durable variant name.
        name: String,
    },
    /// A positional tuple element.
    TupleItem {
        /// Zero-based position.
        index: usize,
    },
    /// The payload of a newtype variant.
    VariantValue,
}

/// One independent difference, without frontend-owned package or source context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaDifference {
    /// Stable machine-readable reason.
    pub code: DifferenceCode,
    /// Complete route from the payload root to the difference.
    pub path: Vec<PathSegment>,
    /// Frozen descriptor or scalar; null denotes absence.
    pub expected: Value,
    /// Observed descriptor or scalar; null denotes absence.
    pub actual: Value,
    /// Suggested correction that preserves existing historical meanings.
    pub hint: String,
}

/// Render typed segments without confusing names containing punctuation.
pub fn readable_path(path: &[PathSegment]) -> String {
    let mut rendered = "$".to_owned();
    for segment in path {
        match segment {
            PathSegment::Field { name } => {
                rendered.push_str(&format!("[{}]", json_name(name)));
            }
            PathSegment::Variant { name } => {
                rendered.push_str(&format!(".variant[{}]", json_name(name)));
            }
            PathSegment::OptionValue => rendered.push_str(".option_value"),
            PathSegment::SequenceItem => rendered.push_str(".sequence_item"),
            PathSegment::ArrayItem => rendered.push_str(".array_item"),
            PathSegment::MapValue => rendered.push_str(".map_value"),
            PathSegment::SetItem => rendered.push_str(".set_item"),
            PathSegment::TupleItem { index } => rendered.push_str(&format!("[{index}]")),
            PathSegment::VariantValue => rendered.push_str(".variant_value"),
        }
    }
    rendered
}

/// The node that a difference path names, as [`compare_shapes`] walks it.
///
/// A nested version is transparent while path segments remain, so the same path
/// resolves in a frozen record and in the version observed in its place.
pub fn shape_at(shape: &SchemaShape, path: &[PathSegment]) -> Option<SchemaShape> {
    node_mut(&mut shape.clone(), path).map(|node| node.clone())
}

/// Record a nested history version on the record that a difference path names.
///
/// Returns `false`, and records nothing, unless the path names a record.
pub fn record_version_at(
    shape: &mut SchemaShape,
    path: &[PathSegment],
    stable_name: &str,
    version: u32,
) -> bool {
    let Some(SchemaShape::Record { fields }) = node_mut(shape, path) else {
        return false;
    };
    let record = SchemaShape::Record {
        fields: std::mem::take(fields),
    };
    *node_mut(shape, path).expect("the path resolved above") = SchemaShape::Version {
        stable_name: stable_name.to_owned(),
        version,
        value: Box::new(record),
    };
    true
}

/// A record variant reached through [`PathSegment::VariantValue`] becomes the
/// newtype payload it is on the wire; normalization turns it back.
fn node_mut<'a>(shape: &'a mut SchemaShape, path: &[PathSegment]) -> Option<&'a mut SchemaShape> {
    let Some((segment, rest)) = path.split_first() else {
        return Some(shape);
    };
    let next = match (shape, segment) {
        (SchemaShape::Version { value, .. }, _) => return node_mut(value, path),
        (SchemaShape::Option { value }, PathSegment::OptionValue)
        | (SchemaShape::Sequence { value }, PathSegment::SequenceItem)
        | (SchemaShape::Array { value, .. }, PathSegment::ArrayItem)
        | (SchemaShape::Map { value }, PathSegment::MapValue)
        | (SchemaShape::Set { value, .. }, PathSegment::SetItem) => value.as_mut(),
        (SchemaShape::Tuple { items }, PathSegment::TupleItem { index }) => {
            items.get_mut(*index)?
        }
        (SchemaShape::Record { fields }, PathSegment::Field { name }) => field_mut(fields, name)?,
        (SchemaShape::Enum { variants }, PathSegment::Variant { name }) => {
            let variant = variants.iter_mut().find(|variant| &variant.name == name)?;
            return variant_at_mut(&mut variant.shape, rest);
        }
        _ => return None,
    };
    node_mut(next, rest)
}

fn variant_at_mut<'a>(
    shape: &'a mut SchemaVariantShape,
    path: &[PathSegment],
) -> Option<&'a mut SchemaShape> {
    let (segment, rest) = path.split_first()?;
    if let (SchemaVariantShape::Record { fields }, PathSegment::VariantValue) =
        (&mut *shape, segment)
    {
        let fields = std::mem::take(fields);
        *shape = SchemaVariantShape::Newtype {
            schema: Box::new(SchemaShape::Record { fields }),
        };
    }
    let next = match (shape, segment) {
        (SchemaVariantShape::Newtype { schema }, PathSegment::VariantValue) => schema.as_mut(),
        (SchemaVariantShape::Tuple { items }, PathSegment::TupleItem { index }) => {
            items.get_mut(*index)?
        }
        (SchemaVariantShape::Record { fields }, PathSegment::Field { name }) => {
            field_mut(fields, name)?
        }
        _ => return None,
    };
    node_mut(next, rest)
}

fn field_mut<'a>(fields: &'a mut [SchemaField], name: &str) -> Option<&'a mut SchemaShape> {
    let field = fields.iter_mut().find(|field| field.name == name)?;
    Some(&mut field.schema)
}

/// One nested history version inside a shape: its path, as [`compare_shapes`]
/// reports it, and its stable name and version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NestedVersion {
    /// Route from the shape's root to the version node.
    pub path: Vec<PathSegment>,
    /// Stable name of the nested history.
    pub stable_name: String,
    /// Version number of the nested history.
    pub version: u32,
}

/// Every nested history version inside a shape, in path order.
pub fn nested_versions(shape: &SchemaShape) -> Vec<NestedVersion> {
    let mut found = Vec::new();
    walk_versions(shape, &mut Vec::new(), &mut found);
    found
}

fn walk_versions(shape: &SchemaShape, path: &mut Vec<PathSegment>, found: &mut Vec<NestedVersion>) {
    match shape {
        SchemaShape::Version {
            stable_name,
            version,
            value,
        } => {
            found.push(NestedVersion {
                path: path.clone(),
                stable_name: stable_name.clone(),
                version: *version,
            });
            walk_versions(value, path, found);
        }
        SchemaShape::Option { value } => walk_child(PathSegment::OptionValue, value, path, found),
        SchemaShape::Sequence { value } => {
            walk_child(PathSegment::SequenceItem, value, path, found)
        }
        SchemaShape::Array { value, .. } => walk_child(PathSegment::ArrayItem, value, path, found),
        SchemaShape::Map { value } => walk_child(PathSegment::MapValue, value, path, found),
        SchemaShape::Set { value, .. } => walk_child(PathSegment::SetItem, value, path, found),
        SchemaShape::Tuple { items } => walk_items(items, path, found),
        SchemaShape::Record { fields } => walk_fields(fields, path, found),
        SchemaShape::Enum { variants } => {
            for variant in variants {
                path.push(PathSegment::Variant {
                    name: variant.name.clone(),
                });
                match &variant.shape {
                    SchemaVariantShape::Unit => {}
                    SchemaVariantShape::Newtype { schema } => {
                        walk_child(PathSegment::VariantValue, schema, path, found)
                    }
                    SchemaVariantShape::Tuple { items } => walk_items(items, path, found),
                    SchemaVariantShape::Record { fields } => walk_fields(fields, path, found),
                }
                path.pop();
            }
        }
        SchemaShape::Bool
        | SchemaShape::I8
        | SchemaShape::I16
        | SchemaShape::I32
        | SchemaShape::I64
        | SchemaShape::I128
        | SchemaShape::U8
        | SchemaShape::U16
        | SchemaShape::U32
        | SchemaShape::U64
        | SchemaShape::U128
        | SchemaShape::String
        | SchemaShape::Bytes
        | SchemaShape::Profile { .. } => {}
    }
}

fn walk_child(
    segment: PathSegment,
    shape: &SchemaShape,
    path: &mut Vec<PathSegment>,
    found: &mut Vec<NestedVersion>,
) {
    path.push(segment);
    walk_versions(shape, path, found);
    path.pop();
}

fn walk_items(items: &[SchemaShape], path: &mut Vec<PathSegment>, found: &mut Vec<NestedVersion>) {
    for (index, item) in items.iter().enumerate() {
        walk_child(PathSegment::TupleItem { index }, item, path, found);
    }
}

fn walk_fields(
    fields: &[SchemaField],
    path: &mut Vec<PathSegment>,
    found: &mut Vec<NestedVersion>,
) {
    for field in fields {
        let name = field.name.clone();
        walk_child(PathSegment::Field { name }, &field.schema, path, found);
    }
}

fn json_name(name: &str) -> String {
    serde_json::to_string(name).expect("wire names serialize as JSON strings")
}
