//! Supporting structural schemas for concrete records, tuple structs, and enums.

mod enumeration;
mod tuple;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Attribute, Data, DeriveInput, Error, Fields, FieldsNamed, File, Ident, Item, Result, Type,
    Visibility,
};
use type_history_codegen::{
    lint_attributes::{scoped_field_type_for_owner, with_lints},
    NamedField,
};

pub(super) fn expand(input: DeriveInput) -> Result<TokenStream> {
    super::input::reject_generics(&input.generics)?;
    let allows_closed_container = matches!(
        &input.data,
        Data::Struct(data) if matches!(&data.fields, Fields::Named(_))
    ) || matches!(&input.data, Data::Enum(_));
    for attribute in &input.attrs {
        validate_type_attribute(attribute, allows_closed_container)?;
    }
    let facade = super::facade();
    let support = quote!(#facade::__private);
    let name = &input.ident;
    let visibility = &input.vis;
    let helper = format_ident!("__TypeHistory{}Schema", name);
    let deprecated_owner = input
        .attrs
        .iter()
        .any(|attr| attr.path().is_ident("deprecated"))
        .then(|| {
            // Encode the name so the alias is camel case even when its owner is not.
            let encoded: String = name
                .to_string()
                .bytes()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            format_ident!(
                "__TypeHistorySchemaOwner{encoded}",
                span = Span::mixed_site()
            )
        });
    let owner = deprecated_owner.as_ref().unwrap_or(name);
    let implementation = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) => {
                let (wire, declaration) = record(fields, name, owner, &input.attrs, &support)?;
                nominal(name, visibility, &wire, &declaration, &support)
            }
            Fields::Unnamed(fields) => tuple::expand(
                fields,
                name,
                owner,
                visibility,
                &helper,
                &input.attrs,
                &support,
            )?,
            Fields::Unit => {
                return Err(Error::new_spanned(
                    &input,
                    "Schema does not support unit structs",
                ));
            }
        },
        Data::Enum(data) => {
            let (wire, declaration) =
                enumeration::expand(data, name, owner, &helper, &input.attrs, &support)?;
            nominal(name, visibility, &wire, &declaration, &support)
        }
        Data::Union(_) => {
            return Err(Error::new_spanned(
                &input,
                "Schema supports records, nonempty tuple structs, and enums",
            ));
        }
    };
    let implementation = with_lints(&input.attrs, implementation)?;
    if let Some(owner) = deprecated_owner {
        alias_deprecated_owner(name, &owner, implementation)
    } else {
        Ok(implementation)
    }
}

// Name the deprecated owner once under a lint allowance. Authored field types
// used by the same impls keep their own lint scope.
fn alias_deprecated_owner(
    name: &Ident,
    owner: &Ident,
    implementation: TokenStream,
) -> Result<TokenStream> {
    let mut implementation: File = syn::parse2(implementation)?;
    for item in &mut implementation.items {
        let Item::Impl(item) = item else { continue };
        let Type::Path(target) = item.self_ty.as_mut() else {
            continue;
        };
        if target.qself.is_none() && target.path.is_ident(name) {
            target.path = owner.clone().into();
        }
    }
    Ok(quote! {
        #[allow(deprecated)]
        type #owner = #name;
        #implementation
    })
}

fn nominal(
    name: &Ident,
    visibility: &Visibility,
    wire: &TokenStream,
    declaration: &TokenStream,
    support: &TokenStream,
) -> TokenStream {
    let marker = format_ident!("__TypeHistory{}SchemaWire", name);
    let field_contract =
        type_history_codegen::json_schema_derive::field_impl_for_derived(name, support);
    quote! {
        #declaration
        #[doc(hidden)]
        #visibility struct #marker;
        impl #support::WireNode for #marker {
            const SHAPE: #support::ConstantShape = <#wire as #support::WireNode>::SHAPE;
            fn schema() -> #support::SchemaShape { <#wire as #support::WireNode>::schema() }
        }
        impl #support::NonOptionalNode for #marker {}
        impl #support::ResolvedSchema for #name { type Wire = #marker; }
        #field_contract
    }
}

fn record(
    fields: &FieldsNamed,
    name: &Ident,
    owner: &Ident,
    attributes: &[Attribute],
    support: &TokenStream,
) -> Result<(TokenStream, TokenStream)> {
    for attribute in fields.named.iter().flat_map(|field| &field.attrs) {
        validate_attribute(attribute, false)?;
    }
    let mut field_aliases = Vec::new();
    let schema_fields = fields
        .named
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let (ty, declaration) =
                scoped_field_type_for_owner(name, owner, index, &field.ty, &field.attrs);
            field_aliases.push(declaration);
            NamedField {
                name: field.ident.clone().expect("named field"),
                ty,
                attributes: field.attrs.clone(),
            }
        })
        .collect::<Vec<_>>();
    let wire = type_history_codegen::resolved_schema::record_wire_type(
        schema_fields.iter().map(|field| (&field.name, &field.ty)),
        support,
    )?;
    let schema = type_history_codegen::json_schema_derive::record_with_docs(
        name,
        &schema_fields,
        support,
        attributes,
        true,
    );
    Ok((
        wire,
        quote! {
            #(#field_aliases)*
            #schema
        },
    ))
}

// Rust reserves these built-in names, so none of them can name an attribute
// macro. None of them changes the code that a Serde derive generates.
const BUILT_IN_TYPE_ATTRIBUTES: [&str; 10] = [
    "doc",
    "allow",
    "warn",
    "deny",
    "expect",
    "forbid",
    "deprecated",
    "must_use",
    "non_exhaustive",
    "repr",
];

// History records accept the same Redactable helpers.
const REDACTABLE_TYPE_ATTRIBUTES: [&str; 4] = ["error", "sensitive", "not_sensitive", "redactable"];

// Tool attributes such as `#[rustfmt::skip]` are inert.
const TOOLS: [&str; 2] = ["rustfmt", "clippy"];

/// Accept only type attributes that cannot change the Serde contract.
///
/// A derive receives the attribute macros below it unexpanded. Such a macro can
/// add Serde attributes after `Schema` has recorded the structure. A derive
/// cannot tell that macro from another derive's helper, so both are rejected.
/// Fields and variants need no such list, because Rust accepts attribute macros
/// only on items.
fn validate_type_attribute(attribute: &Attribute, closed: bool) -> Result<()> {
    validate_attribute(attribute, closed)?;
    let path = attribute.path();
    // The wire check above admits `serde` only in its supported closed form.
    // Another derive adds implementations and cannot rewrite the type.
    if path.is_ident("serde")
        || path.is_ident("derive")
        || BUILT_IN_TYPE_ATTRIBUTES
            .iter()
            .chain(&REDACTABLE_TYPE_ATTRIBUTES)
            .any(|name| path.is_ident(name))
        || path.segments.len() == 2 && TOOLS.iter().any(|tool| path.segments[0].ident == tool)
    {
        return Ok(());
    }
    Err(Error::new_spanned(
        attribute,
        "Schema cannot check this type attribute, which may be a macro that changes the Serde \
         format; place attribute macros above `#[derive(Schema)]`. Supported type attributes are \
         documentation, lints, derives, Redactable helpers, and #[serde(deny_unknown_fields)]",
    ))
}

fn validate_attribute(attribute: &Attribute, container: bool) -> Result<()> {
    if attribute.path().is_ident("history") {
        return Err(Error::new_spanned(
            attribute,
            "Schema does not support history attributes; evolve the containing versioned record",
        ));
    }
    // Closing an authored Serde record agrees with the generated wire contract.
    if container
        && attribute.path().is_ident("serde")
        && attribute
            .parse_args::<Ident>()
            .is_ok_and(|argument| argument == "deny_unknown_fields")
    {
        return Ok(());
    }
    if ["serde", "schemars", "cfg", "cfg_attr"]
        .iter()
        .any(|name| attribute.path().is_ident(name))
    {
        return Err(Error::new_spanned(
            attribute,
            "Schema supports only the container's #[serde(deny_unknown_fields)] wire attribute",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::expand;
    use syn::{parse_quote, File};

    #[test]
    fn schema_enums_reject_variant_history_and_wire_overrides() {
        for input in [
            parse_quote!(
                enum E {
                    #[history(added_in = v2)]
                    A,
                }
            ),
            parse_quote!(
                enum E {
                    #[serde(alias = "old")]
                    A,
                }
            ),
            parse_quote!(
                enum E {
                    A {
                        #[serde(flatten)]
                        value: u32,
                    },
                }
            ),
            parse_quote!(
                enum E {
                    #[cfg(feature = "other")]
                    A,
                }
            ),
            parse_quote!(
                #[serde(tag = "kind")]
                enum E {
                    A,
                }
            ),
            parse_quote!(
                enum E {
                    A(),
                }
            ),
            parse_quote!(
                enum E {}
            ),
        ] {
            assert!(expand(input).is_err());
        }
        assert!(expand(parse_quote!(
            enum E {
                A,
                B(u32),
                C(u32, String),
                D { value: u32 },
            }
        ))
        .is_ok());
    }

    #[test]
    fn schema_accepts_closed_serde_records_and_rejects_changed_wire_fields() {
        assert!(expand(parse_quote!(
            #[serde(deny_unknown_fields)]
            struct Details {
                quantity: u32,
            }
        ))
        .is_ok());
        for input in [
            parse_quote!(
                #[serde(rename_all = "camelCase")]
                struct Details {
                    quantity: u32,
                }
            ),
            parse_quote!(
                #[serde(deny_unknown_fields, default)]
                struct Details {
                    quantity: u32,
                }
            ),
            parse_quote!(
                struct Details {
                    #[serde(rename = "other")]
                    quantity: u32,
                }
            ),
            parse_quote!(
                struct Details {
                    #[serde(deny_unknown_fields)]
                    quantity: u32,
                }
            ),
        ] {
            assert!(expand(input).is_err());
        }
    }

    #[test]
    fn schema_rejects_type_attributes_that_can_expand_after_the_derive() {
        for input in [
            parse_quote!(
                #[serde_as]
                struct Details {
                    quantity: u32,
                }
            ),
            parse_quote!(
                #[serde_with::skip_serializing_none]
                struct Details {
                    quantity: Option<u32>,
                }
            ),
            parse_quote!(
                #[deny_unknown_fields]
                struct Details {
                    quantity: u32,
                }
            ),
            parse_quote!(
                #[other::wire]
                struct Position(u32, String);
            ),
            parse_quote!(
                #[strum(serialize_all = "snake_case")]
                enum State {
                    Pending,
                }
            ),
        ] {
            let error = expand(input)
                .expect_err("unchecked type attribute")
                .to_string();
            assert!(
                error.starts_with("Schema cannot check this type attribute"),
                "{error}"
            );
        }
    }

    #[test]
    fn schema_accepts_inert_type_attributes_and_member_helpers() {
        for input in [
            parse_quote!(
                /// A delivery address.
                #[allow(dead_code)]
                #[warn(missing_docs)]
                #[deny(unused)]
                #[expect(dead_code)]
                #[forbid(unsafe_code)]
                #[deprecated]
                #[must_use]
                #[non_exhaustive]
                #[repr(C)]
                #[rustfmt::skip]
                #[clippy::has_significant_drop]
                #[derive(Clone, serde::Serialize)]
                #[serde(deny_unknown_fields)]
                #[error("Address {city}")]
                #[redactable(policy)]
                struct Address {
                    #[sensitive(Secret)]
                    city: String,
                    #[not_sensitive]
                    #[builder(default)]
                    number: u32,
                }
            ),
            parse_quote!(
                #[repr(transparent)]
                #[not_sensitive]
                struct Identifier(#[validate(length(min = 1))] String);
            ),
            parse_quote!(
                #[non_exhaustive]
                #[derive(Default)]
                #[sensitive]
                enum State {
                    #[default]
                    Pending,
                    Shipped {
                        #[sensitive(Secret)]
                        tracking: String,
                    },
                }
            ),
        ] {
            expand(input).expect("inert attributes keep the Serde contract");
        }
    }

    #[test]
    fn schema_accepts_nonempty_tuple_structs_as_valid_rust() {
        for input in [
            parse_quote!(
                struct Identifier(String);
            ),
            parse_quote!(
                struct Position(u32, String);
            ),
        ] {
            let output = expand(input).expect("nonempty tuple struct schema");
            syn::parse2::<File>(output).expect("generated declarations are valid Rust syntax");
        }
    }

    #[test]
    fn schema_rejects_unit_and_empty_tuple_structs() {
        for input in [
            parse_quote!(
                struct Unit;
            ),
            parse_quote!(
                struct Empty();
            ),
        ] {
            assert!(expand(input).is_err());
        }
    }
}
