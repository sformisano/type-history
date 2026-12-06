//! Checks that must run before writing a shape into JSON objects.

use std::collections::BTreeSet;

use type_history_core::resolved::{SchemaField, SchemaShape, SchemaVariantShape};
use type_history_core::StableName;

use super::{JsonSchemaError, JsonSchemaErrorReason};

/// A document describes its own type, which has no nested identity.
pub(super) fn root(value: &SchemaShape) -> Result<(), JsonSchemaError> {
    if matches!(value, SchemaShape::Version { .. }) {
        return Err(JsonSchemaError::at(
            "",
            JsonSchemaErrorReason::NestedVersion,
        ));
    }
    shape(value, "")
}

fn shape(value: &SchemaShape, path: &str) -> Result<(), JsonSchemaError> {
    match value {
        SchemaShape::Option { value } => shape(value, &format!("{path}/anyOf/0")),
        SchemaShape::Sequence { value }
        | SchemaShape::Array { value, .. }
        | SchemaShape::Set { value, .. } => shape(value, &format!("{path}/items")),
        SchemaShape::Map { value } => shape(value, &format!("{path}/additionalProperties")),
        SchemaShape::Version {
            stable_name,
            version,
            value: inner,
        } => {
            if StableName::try_from(stable_name.clone()).is_err()
                || *version == 0
                || !matches!(**inner, SchemaShape::Record { .. })
            {
                return Err(JsonSchemaError::at(
                    path,
                    JsonSchemaErrorReason::NestedVersion,
                ));
            }
            shape(inner, path)
        }
        SchemaShape::Tuple { items } => tuple(items, path),
        SchemaShape::Record { fields } => record(fields, path),
        SchemaShape::Enum { variants } => {
            let mut names = BTreeSet::new();
            for (index, variant) in variants.iter().enumerate() {
                if !names.insert(&variant.name) {
                    return Err(JsonSchemaError::at(path, JsonSchemaErrorReason::Enum));
                }
                let path = format!("{path}/oneOf/{index}/properties/{}", escape(&variant.name));
                match &variant.shape {
                    SchemaVariantShape::Unit => (),
                    SchemaVariantShape::Newtype { schema } => shape(schema, &path)?,
                    SchemaVariantShape::Tuple { items } => tuple(items, &path)?,
                    SchemaVariantShape::Record { fields } => record(fields, &path)?,
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn tuple(items: &[SchemaShape], path: &str) -> Result<(), JsonSchemaError> {
    if items.is_empty() {
        return Err(JsonSchemaError::at(path, JsonSchemaErrorReason::Tuple));
    }
    for (index, item) in items.iter().enumerate() {
        shape(item, &format!("{path}/prefixItems/{index}"))?;
    }
    Ok(())
}

fn record(fields: &[SchemaField], path: &str) -> Result<(), JsonSchemaError> {
    let mut names = BTreeSet::new();
    for field in fields {
        let field_path = format!("{path}/properties/{}", escape(&field.name));
        if !names.insert(&field.name) {
            return Err(JsonSchemaError::at(
                &field_path,
                JsonSchemaErrorReason::DuplicateField,
            ));
        }
        shape(&field.schema, &field_path)?;
    }
    Ok(())
}

fn escape(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
mod tests;
