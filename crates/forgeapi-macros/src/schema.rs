//! `#[derive(ApiSchema)]`.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Expr, Field, Fields, LitStr, Type, Variant, parse_quote};

use crate::serde_names::{RenameRule, SerdeAttrs, doc_comment};
use crate::validate::{Check, FieldRules, Rule};

/// `#[schema(...)]` settings of a field or container.
#[derive(Default)]
struct SchemaAttrs {
    description: Option<LitStr>,
    format: Option<LitStr>,
    example: Option<Expr>,
    with: Option<Type>,
}

impl SchemaAttrs {
    fn parse(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut parsed = Self::default();
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("schema")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("description") {
                    parsed.description = Some(meta.value()?.parse()?);
                } else if meta.path.is_ident("format") {
                    parsed.format = Some(meta.value()?.parse()?);
                } else if meta.path.is_ident("example") {
                    parsed.example = Some(meta.value()?.parse()?);
                } else if meta.path.is_ident("with") {
                    parsed.with = Some(meta.value()?.parse()?);
                } else {
                    return Err(meta.error("expected `description`, `format`, `example` or `with`"));
                }
                Ok(())
            })?;
        }
        Ok(parsed)
    }

    /// The explicit description, or the doc comment.
    fn description(&self, attrs: &[Attribute]) -> Option<String> {
        self.description
            .as_ref()
            .map(LitStr::value)
            .or_else(|| doc_comment(attrs))
    }
}

pub(crate) fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    let serde = SerdeAttrs::parse(&input.attrs)?;
    let schema = SchemaAttrs::parse(&input.attrs)?;
    let description = schema.description(&input.attrs);

    let mut generics = input.generics.clone();
    for parameter in generics.type_params_mut() {
        parameter
            .bounds
            .push(parse_quote!(::forgeapi::openapi::ApiSchema));
    }
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    let ident = &input.ident;

    // Newtypes are transparent, like in serde.
    if let Data::Struct(data) = &input.data
        && let Fields::Unnamed(fields) = &data.fields
        && fields.unnamed.len() == 1
    {
        let ty = &fields.unnamed[0].ty;
        return Ok(quote! {
            #[automatically_derived]
            impl #impl_generics ::forgeapi::openapi::ApiSchema for #ident #type_generics #where_clause {
                fn schema(
                    components: &mut ::forgeapi::openapi::Components,
                ) -> ::forgeapi::openapi::Value {
                    <#ty as ::forgeapi::openapi::ApiSchema>::schema(components)
                }
            }
        });
    }

    let body = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) => object(
                fields.named.iter(),
                serde.rename_all,
                serde.default,
                description.as_deref(),
            )?,
            Fields::Unnamed(fields) => {
                tuple(fields.unnamed.iter().map(|field| &field.ty).collect())
            }
            Fields::Unit => quote!(::forgeapi::openapi::json!({ "type": "null" })),
        },
        Data::Enum(data) => {
            let body = enumeration(data.variants.iter(), &serde)?;
            match &description {
                Some(description) => quote! {{
                    let mut schema = #body;
                    schema["description"] = #description.into();
                    schema
                }},
                None => body,
            }
        }
        Data::Union(_) => {
            return Err(syn::Error::new_spanned(
                ident,
                "`ApiSchema` cannot be derived for unions",
            ));
        }
    };

    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::forgeapi::openapi::ApiSchema for #ident #type_generics #where_clause {
            fn schema(
                components: &mut ::forgeapi::openapi::Components,
            ) -> ::forgeapi::openapi::Value {
                components.define::<Self>(|components| #body)
            }
        }
    })
}

/// An expression building the schema of named fields.
fn object<'a>(
    fields: impl Iterator<Item = &'a Field>,
    rename_all: Option<RenameRule>,
    all_default: bool,
    description: Option<&str>,
) -> syn::Result<TokenStream> {
    let mut statements = Vec::new();
    if let Some(description) = description {
        statements.push(quote!(object.description(#description);));
    }
    for field in fields {
        let serde = SerdeAttrs::parse(&field.attrs)?;
        if serde.skip || (serde.skip_serializing && serde.skip_deserializing) {
            continue;
        }
        let schema = SchemaAttrs::parse(&field.attrs)?;
        let ty = schema.with.as_ref().unwrap_or(&field.ty);
        if serde.flatten {
            statements.push(quote_spanned! {ty.span()=>
                object.flatten(<#ty as ::forgeapi::openapi::ApiSchema>::schema(components));
            });
            continue;
        }

        let ident = field.ident.as_ref().expect("named field").to_string();
        let ident = ident.trim_start_matches("r#");
        let name = serde.rename.clone().unwrap_or_else(|| {
            rename_all.map_or_else(|| ident.to_owned(), |rule| rule.field(ident))
        });

        let rules = FieldRules::parse(&field.attrs)?;
        let constraints = constraints(&rules.rules);
        let items = (!rules.each.is_empty()).then(|| {
            let constraints = self::constraints(&rules.each);
            quote! {
                if let ::core::option::Option::Some(items) =
                    ::forgeapi::openapi::constraint::items(&mut schema)
                {
                    let mut schema = ::core::mem::take(items);
                    #(#constraints)*
                    *items = schema;
                }
            }
        });

        let mut annotations = Vec::new();
        if let Some(format) = &schema.format {
            annotations.push(quote!(schema["format"] = #format.into();));
        }
        if let Some(example) = &schema.example {
            annotations.push(quote! {
                schema["examples"] = ::forgeapi::openapi::json!([#example]);
            });
        }
        if let Some(description) = schema.description(&field.attrs) {
            annotations.push(quote!(schema["description"] = #description.into();));
        }
        if serde.skip_serializing {
            annotations.push(quote!(schema["writeOnly"] = true.into();));
        }
        if serde.skip_deserializing {
            annotations.push(quote!(schema["readOnly"] = true.into();));
        }

        let is_required = if rules
            .rules
            .iter()
            .any(|rule| matches!(rule.check, Check::Required))
        {
            quote!(true)
        } else if all_default || serde.default || serde.skip_serializing_if {
            quote!(false)
        } else {
            quote!(<#ty as ::forgeapi::openapi::ApiSchema>::is_required())
        };

        statements.push(quote_spanned! {ty.span()=>
            {
                #[allow(unused_mut)]
                let mut schema = <#ty as ::forgeapi::openapi::ApiSchema>::schema(components);
                #(#constraints)*
                #items
                #(#annotations)*
                object.property(#name, schema, #is_required);
            }
        });
    }

    Ok(quote! {{
        #[allow(unused_mut)]
        let mut object = ::forgeapi::openapi::ObjectSchema::new();
        #(#statements)*
        object.build()
    }})
}

/// Schema keywords for the validation rules of a value named `schema`.
fn constraints(rules: &[Rule]) -> Vec<TokenStream> {
    let constraint = quote!(::forgeapi::openapi::constraint);
    let bound = |value: &Option<Expr>, convert: fn(&Expr) -> TokenStream| match value {
        Some(value) => {
            let value = convert(value);
            quote!(::core::option::Option::Some(#value))
        }
        None => quote!(::core::option::Option::None),
    };
    rules
        .iter()
        .filter_map(|rule| {
            let schema = quote!(&mut schema);
            Some(match &rule.check {
                Check::Required => quote!(#constraint::required(#schema);),
                Check::Email => quote!(#constraint::format(#schema, "email");),
                Check::Url => quote!(#constraint::format(#schema, "uri");),
                Check::Length(min, max) => {
                    let convert = |value: &Expr| quote!((#value) as u64);
                    let (min, max) = (bound(min, convert), bound(max, convert));
                    quote!(#constraint::length(#schema, #min, #max);)
                }
                Check::Range(min, max) => {
                    let convert = |value: &Expr| quote!(::forgeapi::openapi::Value::from(#value));
                    let (min, max) = (bound(min, convert), bound(max, convert));
                    quote!(#constraint::range(#schema, #min, #max);)
                }
                Check::OneOf(allowed) => {
                    quote!(#constraint::one_of(#schema, &[#(#allowed),*]);)
                }
                Check::Nested | Check::Matches(_) | Check::Custom(_) => return None,
            })
        })
        .collect()
}

fn tuple(types: Vec<&Type>) -> TokenStream {
    let length = types.len();
    quote! {
        ::forgeapi::openapi::json!({
            "type": "array",
            "prefixItems": [#(<#types as ::forgeapi::openapi::ApiSchema>::schema(components)),*],
            "minItems": #length,
            "maxItems": #length,
        })
    }
}

fn enumeration<'a>(
    variants: impl Iterator<Item = &'a Variant>,
    serde: &SerdeAttrs,
) -> syn::Result<TokenStream> {
    let mut kept = Vec::new();
    for variant in variants {
        let attrs = SerdeAttrs::parse(&variant.attrs)?;
        if attrs.skip || (attrs.skip_serializing && attrs.skip_deserializing) {
            continue;
        }
        let ident = variant.ident.to_string();
        let name = attrs.rename.clone().unwrap_or_else(|| {
            serde
                .rename_all
                .map_or_else(|| ident.clone(), |rule| rule.variant(&ident))
        });
        kept.push((name, variant, attrs));
    }

    let tagged = serde.tag.is_some() || serde.untagged;
    if !tagged
        && kept
            .iter()
            .all(|(_, variant, _)| matches!(variant.fields, Fields::Unit))
    {
        let names = kept.iter().map(|(name, ..)| name);
        return Ok(quote! {
            ::forgeapi::openapi::json!({ "type": "string", "enum": [#(#names),*] })
        });
    }

    let mut options = Vec::new();
    for (name, variant, attrs) in kept {
        let rename_all = attrs.rename_all.or(serde.rename_all_fields);
        let payload = match &variant.fields {
            Fields::Unit => None,
            Fields::Named(fields) => Some(object(fields.named.iter(), rename_all, false, None)?),
            Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                let ty = &fields.unnamed[0].ty;
                Some(quote!(<#ty as ::forgeapi::openapi::ApiSchema>::schema(components)))
            }
            Fields::Unnamed(fields) => Some(tuple(
                fields.unnamed.iter().map(|field| &field.ty).collect(),
            )),
        };
        let json = quote!(::forgeapi::openapi::json!);
        // `json!` would read a block as an object literal.
        let payload = payload.map(|payload| quote!((#payload)));
        if serde.untagged {
            options.push(payload.unwrap_or_else(|| quote!(#json({ "type": "null" }))));
            continue;
        }
        options.push(match (&serde.tag, &serde.content, payload) {
            (Some(tag), Some(content), Some(payload)) => quote! {
                #json({
                    "type": "object",
                    "properties": { #tag: { "const": #name }, #content: #payload },
                    "required": [#tag, #content],
                })
            },
            (Some(tag), _, payload) => {
                let tag_object = quote! {
                    #json({
                        "type": "object",
                        "properties": { #tag: { "const": #name } },
                        "required": [#tag],
                    })
                };
                match payload {
                    Some(payload) => quote!(#json({ "allOf": [#payload, #tag_object] })),
                    None => tag_object,
                }
            }
            (None, _, Some(payload)) => quote! {
                #json({
                    "type": "object",
                    "properties": { #name: #payload },
                    "required": [#name],
                })
            },
            (None, _, None) => quote!(#json({ "const": #name })),
        });
    }
    Ok(quote!(
        ::forgeapi::openapi::json!({ "oneOf": [#(#options),*] })
    ))
}
