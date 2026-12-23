//! `#[derive(Validate)]`.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::meta::ParseNestedMeta;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Expr, Fields, LitStr, Path, Token, Type};

use crate::serde_names::SerdeAttrs;

/// One rule of a field.
pub(crate) enum Check {
    Required,
    Email,
    Url,
    Nested,
    Length(Option<Expr>, Option<Expr>),
    Range(Option<Expr>, Option<Expr>),
    OneOf(Vec<Expr>),
    Matches(Path),
    Custom(Path),
}

pub(crate) struct Rule {
    pub(crate) check: Check,
    span: Span,
    message: Option<LitStr>,
}

#[derive(Default)]
pub(crate) struct FieldRules {
    pub(crate) rules: Vec<Rule>,
    /// Rules applied to every item of a collection.
    pub(crate) each: Vec<Rule>,
    each_span: Option<Span>,
}

impl FieldRules {
    /// Reads the `#[validate(...)]` attributes of a field.
    pub(crate) fn parse(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut rules = Self::default();
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("validate")) {
            attr.parse_nested_meta(|meta| parse_field_rule(&meta, &mut rules))?;
        }
        Ok(rules)
    }
}

impl Rule {
    /// The method calls on `Field` that apply the rule.
    fn calls(&self) -> TokenStream {
        let span = self.span;
        let message = self
            .message
            .as_ref()
            .map(|message| quote!(.message(#message)));
        let calls = match &self.check {
            Check::Required => vec![quote_spanned!(span=> .required())],
            Check::Email => vec![quote_spanned!(span=> .email())],
            Check::Url => vec![quote_spanned!(span=> .url())],
            Check::Nested => vec![quote_spanned!(span=> .nested())],
            Check::Length(min, max) => [
                min.as_ref()
                    .map(|min| quote_spanned!(span=> .min_length(#min))),
                max.as_ref()
                    .map(|max| quote_spanned!(span=> .max_length(#max))),
            ]
            .into_iter()
            .flatten()
            .collect(),
            Check::Range(min, max) => [
                min.as_ref().map(|min| quote_spanned!(span=> .min(#min))),
                max.as_ref().map(|max| quote_spanned!(span=> .max(#max))),
            ]
            .into_iter()
            .flatten()
            .collect(),
            Check::OneOf(allowed) => vec![quote_spanned!(span=> .one_of(&[#(#allowed),*]))],
            Check::Matches(predicate) => {
                // The message is an argument of `matches`, not a replacement.
                let text = self
                    .message
                    .as_ref()
                    .map_or_else(|| quote!("Invalid format"), |text| quote!(#text));
                return quote_spanned!(span=> .matches(#predicate, #text));
            }
            Check::Custom(check) => vec![quote_spanned!(span=> .custom(#check))],
        };
        quote!(#(#calls #message)*)
    }
}

pub(crate) fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`Validate` can only be derived for structs",
        ));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`Validate` requires named fields",
        ));
    };
    let container = SerdeAttrs::parse(&input.attrs)?;

    let mut statements = Vec::new();
    for field in &fields.named {
        let rules = FieldRules::parse(&field.attrs)?;
        if rules.rules.is_empty() && rules.each.is_empty() {
            continue;
        }

        let ident = field.ident.as_ref().expect("named field");
        let serde = SerdeAttrs::parse(&field.attrs)?;
        let name = serde.rename.unwrap_or_else(|| {
            let name = ident.to_string();
            let name = name.trim_start_matches("r#");
            container
                .rename_all
                .map_or_else(|| name.to_owned(), |rule| rule.field(name))
        });

        if !rules.rules.is_empty() {
            let chain = chain(&rules.rules);
            let value = quote_spanned!(field.ty.span()=> &self.#ident);
            statements.push(quote! {
                validator.field(#name, #value) #chain;
            });
        }
        if !rules.each.is_empty() {
            let chain = chain(&rules.each);
            let span = rules.each_span.unwrap_or_else(Span::call_site);
            let apply = |items: TokenStream| {
                quote_spanned! {span=>
                    validator.each(#name, #items, |item| { item #chain; });
                }
            };
            statements.push(if is_option(&field.ty) {
                let apply = apply(quote!(items));
                quote! {
                    if let ::core::option::Option::Some(items) = &self.#ident {
                        #apply
                    }
                }
            } else {
                apply(quote!(&self.#ident))
            });
        }
    }

    for attr in input
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("validate"))
    {
        attr.parse_nested_meta(|meta| {
            if !meta.path.is_ident("custom") {
                return Err(meta.error("only `custom = path` is allowed on the struct"));
            }
            let check = function(&meta)?;
            statements.push(quote_spanned!(check.span()=> #check(self, &mut validator);));
            Ok(())
        })?;
    }

    let ident = &input.ident;
    let (impl_generics, type_generics, where_clause) = input.generics.split_for_impl();
    let mutability = (!statements.is_empty()).then(|| quote!(mut));
    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::forgeapi::validation::Validate for #ident #type_generics #where_clause {
            fn validate(
                &self,
            ) -> ::core::result::Result<(), ::forgeapi::validation::ValidationErrors> {
                let #mutability validator = ::forgeapi::validation::Validator::new();
                #(#statements)*
                validator.finish()
            }
        }
    })
}

fn chain(rules: &[Rule]) -> TokenStream {
    let calls = rules.iter().map(Rule::calls);
    quote!(#(#calls)*)
}

fn parse_field_rule(meta: &ParseNestedMeta<'_>, field: &mut FieldRules) -> syn::Result<()> {
    if meta.path.is_ident("each") {
        field.each_span = Some(meta.path.span());
        return meta.parse_nested_meta(|nested| parse_rule(&nested, &mut field.each));
    }
    parse_rule(meta, &mut field.rules)
}

fn parse_rule(meta: &ParseNestedMeta<'_>, rules: &mut Vec<Rule>) -> syn::Result<()> {
    let span = meta.path.span();
    let name = meta
        .path
        .get_ident()
        .map(ToString::to_string)
        .unwrap_or_default();
    let mut message = None;
    let check = match name.as_str() {
        "message" => {
            let text: LitStr = meta.value()?.parse()?;
            let Some(previous) = rules.last_mut() else {
                return Err(meta.error("`message` must follow the rule it describes"));
            };
            previous.message = Some(text);
            return Ok(());
        }
        "required" | "email" | "url" | "nested" => {
            if meta.input.peek(syn::token::Paren) {
                meta.parse_nested_meta(|nested| set_message(&nested, &mut message))?;
            }
            match name.as_str() {
                "required" => Check::Required,
                "email" => Check::Email,
                "url" => Check::Url,
                _ => Check::Nested,
            }
        }
        "length" | "range" => {
            let (mut min, mut max) = (None, None);
            meta.parse_nested_meta(|nested| {
                if nested.path.is_ident("min") {
                    min = Some(nested.value()?.parse::<Expr>()?);
                } else if nested.path.is_ident("max") {
                    max = Some(nested.value()?.parse::<Expr>()?);
                } else {
                    set_message(&nested, &mut message)?;
                }
                Ok(())
            })?;
            if min.is_none() && max.is_none() {
                return Err(meta.error(format!("`{name}` needs `min`, `max` or both")));
            }
            if name == "length" {
                Check::Length(min, max)
            } else {
                Check::Range(min, max)
            }
        }
        "one_of" => {
            let content;
            syn::parenthesized!(content in meta.input);
            let allowed = Punctuated::<Expr, Token![,]>::parse_terminated(&content)?;
            Check::OneOf(allowed.into_iter().collect())
        }
        "matches" => {
            let (predicate, text) = function_and_message(meta)?;
            message = text;
            Check::Matches(predicate)
        }
        "custom" => {
            let (check, text) = function_and_message(meta)?;
            message = text;
            Check::Custom(check)
        }
        _ => {
            return Err(meta.error(
                "unknown rule; expected `required`, `email`, `url`, `length`, `range`, \
                 `one_of`, `matches`, `custom`, `nested`, `each` or `message`",
            ));
        }
    };
    rules.push(Rule {
        check,
        span,
        message,
    });
    Ok(())
}

fn set_message(meta: &ParseNestedMeta<'_>, message: &mut Option<LitStr>) -> syn::Result<()> {
    if !meta.path.is_ident("message") {
        return Err(meta.error("unknown option"));
    }
    *message = Some(meta.value()?.parse()?);
    Ok(())
}

/// Parses `name = path`.
fn function(meta: &ParseNestedMeta<'_>) -> syn::Result<Path> {
    meta.value()?.parse()
}

/// Parses `name = path` or `name(path, message = "..")`.
fn function_and_message(meta: &ParseNestedMeta<'_>) -> syn::Result<(Path, Option<LitStr>)> {
    if meta.input.peek(Token![=]) {
        return Ok((function(meta)?, None));
    }
    let content;
    syn::parenthesized!(content in meta.input);
    let path = content.parse()?;
    let mut message = None;
    if content.parse::<Option<Token![,]>>()?.is_some() && !content.is_empty() {
        let key: syn::Ident = content.parse()?;
        if key != "message" {
            return Err(syn::Error::new(key.span(), "expected `message`"));
        }
        content.parse::<Token![=]>()?;
        message = Some(content.parse()?);
    }
    Ok((path, message))
}

fn is_option(ty: &Type) -> bool {
    matches!(ty, Type::Path(path)
        if path.path.segments.last().is_some_and(|segment| segment.ident == "Option"))
}
