//! Compiler-resolved comparisons with committed wire shapes.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use type_history_core::resolved::{SchemaShape, SchemaVariantShape};

use super::{Context, GenerationOptions};

mod contracts;
use contracts::{presence_tokens, shape_tokens};

/// Every nested history version recorded inside a frozen field shape, in path order.
fn nested_versions<'a>(shape: &'a SchemaShape, found: &mut Vec<(&'a str, u32)>) {
    match shape {
        SchemaShape::Version {
            stable_name,
            version,
            value,
        } => {
            if !found.contains(&(stable_name.as_str(), *version)) {
                found.push((stable_name, *version));
            }
            nested_versions(value, found);
        }
        SchemaShape::Option { value }
        | SchemaShape::Sequence { value }
        | SchemaShape::Array { value, .. }
        | SchemaShape::Map { value }
        | SchemaShape::Set { value, .. } => nested_versions(value, found),
        SchemaShape::Tuple { items } => items.iter().for_each(|item| nested_versions(item, found)),
        SchemaShape::Record { fields } => fields
            .iter()
            .for_each(|field| nested_versions(&field.schema, found)),
        SchemaShape::Enum { variants } => {
            for variant in variants {
                match &variant.shape {
                    SchemaVariantShape::Unit => {}
                    SchemaVariantShape::Newtype { schema } => nested_versions(schema, found),
                    SchemaVariantShape::Tuple { items } => {
                        items.iter().for_each(|item| nested_versions(item, found))
                    }
                    SchemaVariantShape::Record { fields } => fields
                        .iter()
                        .for_each(|field| nested_versions(&field.schema, found)),
                }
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

/// Build error for one frozen field. A recorded nested version is the likely
/// cause when the field names a history's current alias, so name it.
fn field_message(stable_name: &str, version: u32, field: &str, schema: &SchemaShape) -> String {
    let mut message = format!(
        "{stable_name} V{version} field `{field}` changed its frozen wire shape; restore its type/history boundaries and add the next version. "
    );
    let mut recorded = Vec::new();
    nested_versions(schema, &mut recorded);
    if !recorded.is_empty() {
        let recorded = recorded
            .iter()
            .map(|(name, number)| format!("{name} V{number}"))
            .collect::<Vec<_>>()
            .join(", ");
        message.push_str(&format!(
            "This field records {recorded}; if it names the current alias, name that numbered version. "
        ));
    }
    message.push_str("Run the frontend history check for details");
    message
}

pub(super) fn generate(context: &Context<'_>, options: &GenerationOptions) -> TokenStream {
    let support = &context.paths.support;
    let resolved = quote!(#support);
    let guard = options
        .observation_cfg
        .as_ref()
        .map(|cfg| quote!(#[cfg(not(all(test, #cfg)))]));
    let mut assertions = Vec::new();
    for retained in context.history.versions() {
        let Some(shape) = context.history.frozen_shapes().get(&retained.version) else {
            continue;
        };
        let SchemaShape::Record { fields } = shape else {
            unreachable!("authorized record history has a record schema");
        };
        for expected in fields {
            let field = retained
                .fields
                .iter()
                .find(|field| field.name.to_string().trim_start_matches("r#") == expected.name)
                .expect("authorized history contains every frozen field");
            let ty = context.field_type(retained.version, &field.name);
            let expected_shape = shape_tokens(&expected.schema, &resolved);
            let expected_presence = presence_tokens(expected.presence, &resolved);
            let message = field_message(
                context.stable_name,
                retained.version,
                &expected.name,
                &expected.schema,
            );
            assertions.push(quote_spanned! {field.name.span()=>
                #guard
                const _: () = ::core::assert!(
                    <<#ty as #resolved::ResolvedSchema>::Wire as #resolved::WireNode>::FIELD_PRESENCE.same(#expected_presence)
                        && <<#ty as #resolved::ResolvedSchema>::Wire as #resolved::WireNode>::SHAPE.same(&#expected_shape),
                    #message,
                );
            });
        }
        let payload = context.payload(retained.version);
        let expected = shape_tokens(shape, &resolved);
        let message = format!(
            "{} V{} changed its frozen wire shape; run the frontend history check for details, restore its type/history boundaries and add the next version",
            context.stable_name, retained.version,
        );
        assertions.push(quote_spanned! {context.input.name.span()=>
            #guard
            const _: () = ::core::assert!(
                <<#payload as #resolved::ResolvedSchema>::Wire as #resolved::WireNode>::SHAPE.root().same(&#expected),
                #message,
            );
        });
    }
    quote!(#(#assertions)*)
}

#[cfg(test)]
mod tests;
