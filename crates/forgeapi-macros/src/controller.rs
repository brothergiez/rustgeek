//! `#[controller]` on a struct and `#[routes]` on its `impl` block.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::meta::ParseNestedMeta;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{
    Attribute, Expr, FnArg, ImplItem, ImplItemFn, Item, ItemImpl, ItemStruct, LitInt, LitStr, Meta,
    ReceiverKind, ReturnType, Token,
};

use crate::injectable;
use crate::serde_names::doc_comment;

/// The most extractors a method can take besides `self`.
const MAX_EXTRACTORS: usize = 11;

const METHODS: [&str; 7] = ["get", "post", "put", "patch", "delete", "options", "head"];

/// `#[controller("/prefix", middleware = expr)]`.
#[derive(Default)]
pub(crate) struct ControllerArgs {
    prefix: Option<LitStr>,
    tag: Option<LitStr>,
    middleware: Vec<Expr>,
}

impl Parse for ControllerArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut args = Self::default();
        if input.peek(LitStr) {
            args.prefix = Some(input.parse()?);
            input.parse::<Option<Token![,]>>()?;
        }
        let parser = syn::meta::parser(|meta| {
            if meta.path.is_ident("middleware") {
                args.middleware.push(meta.value()?.parse()?);
                Ok(())
            } else if meta.path.is_ident("tag") {
                args.tag = Some(meta.value()?.parse()?);
                Ok(())
            } else {
                Err(meta.error("expected `tag = \"...\"` or `middleware = ...`"))
            }
        });
        syn::parse::Parser::parse2(parser, input.parse()?)?;
        Ok(args)
    }
}

pub(crate) fn controller(args: ControllerArgs, mut item: ItemStruct) -> syn::Result<TokenStream> {
    let prefix = args
        .prefix
        .unwrap_or_else(|| LitStr::new("", Span::call_site()));
    let injectable = injectable::implement(
        &item.ident,
        &item.generics,
        &syn::DataStruct {
            struct_token: item.struct_token,
            fields: item.fields.clone(),
            semi_token: item.semi_token,
        },
    )?;
    // `#[inject]` was consumed by the implementation above.
    for field in &mut item.fields {
        field.attrs.retain(|attr| !attr.path().is_ident("inject"));
    }

    let middleware = args
        .middleware
        .iter()
        .map(|middleware| quote_spanned!(middleware.span()=> routes.middleware(#middleware);));
    let tag = args.tag.as_ref().map(|tag| {
        quote!(const TAG: ::core::option::Option<&'static str> = ::core::option::Option::Some(#tag);)
    });
    let ident = &item.ident;
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    let routes = if args.middleware.is_empty() {
        quote!(_routes)
    } else {
        quote!(routes)
    };

    Ok(quote! {
        #item
        #injectable

        #[automatically_derived]
        impl #impl_generics ::forgeapi::controller::ControllerDefinition
            for #ident #type_generics #where_clause
        {
            const PREFIX: &'static str = #prefix;
            #tag

            fn configure(#routes: &mut ::forgeapi::controller::ControllerRoutes<Self>) {
                #(#middleware)*
            }
        }
    })
}

/// A `#[get("/path", ...)]` attribute.
struct Route {
    method: syn::Ident,
    path: LitStr,
    name: Option<LitStr>,
    middleware: Vec<Expr>,
    /// Calls on `OperationDoc`, such as `status(201)`.
    documentation: Vec<TokenStream>,
}

impl Route {
    fn parse(method: syn::Ident, attr: &Attribute) -> syn::Result<Self> {
        let mut route = Self {
            path: LitStr::new("", method.span()),
            method,
            name: None,
            middleware: Vec::new(),
            documentation: Vec::new(),
        };
        if matches!(attr.meta, Meta::Path(_)) {
            return Ok(route);
        }
        attr.parse_args_with(|input: ParseStream<'_>| {
            if input.peek(LitStr) {
                route.path = input.parse()?;
                input.parse::<Option<Token![,]>>()?;
            }
            let parser = syn::meta::parser(|meta| route.option(&meta));
            syn::parse::Parser::parse2(parser, input.parse()?)
        })?;
        Ok(route)
    }

    fn option(&mut self, meta: &ParseNestedMeta<'_>) -> syn::Result<()> {
        if meta.path.is_ident("name") {
            self.name = Some(meta.value()?.parse()?);
        } else if meta.path.is_ident("middleware") {
            self.middleware.push(meta.value()?.parse()?);
        } else if meta.path.is_ident("errors") {
            let content;
            syn::parenthesized!(content in meta.input);
            while !content.is_empty() {
                let status: LitInt = content.parse()?;
                content.parse::<Token![=]>()?;
                let description: LitStr = content.parse()?;
                self.documentation
                    .push(quote!(error(#status, #description)));
                if !content.is_empty() {
                    content.parse::<Token![,]>()?;
                }
            }
        } else if let Some(option) = meta.path.get_ident().filter(|option| {
            ["summary", "description", "tag", "operation_id", "status"]
                .iter()
                .any(|known| option == known)
        }) {
            let value: Expr = meta.value()?.parse()?;
            self.documentation.push(quote!(#option(#value)));
        } else if let Some(flag) = meta.path.get_ident().filter(|flag| {
            ["deprecated", "hidden", "secured", "public"]
                .iter()
                .any(|known| flag == known)
        }) {
            self.documentation.push(quote!(#flag()));
        } else {
            return Err(meta.error(
                "expected `name`, `middleware`, `summary`, `description`, `status`, `tag`, \
                 `operation_id`, `errors(...)`, `deprecated`, `hidden`, `secured` or `public`",
            ));
        }
        Ok(())
    }
}

pub(crate) fn routes(mut item: ItemImpl) -> syn::Result<TokenStream> {
    if let Some((path, _)) = &item.trait_ {
        return Err(syn::Error::new_spanned(
            path,
            "`#[routes]` goes on an inherent `impl` block of the controller",
        ));
    }

    let mut registrations = Vec::new();
    for impl_item in &mut item.items {
        let ImplItem::Fn(function) = impl_item else {
            continue;
        };
        let mut declared = Vec::new();
        let mut kept = Vec::new();
        for attr in std::mem::take(&mut function.attrs) {
            let method = attr
                .path()
                .get_ident()
                .filter(|ident| METHODS.iter().any(|method| *ident == method));
            match method {
                Some(method) => declared.push(Route::parse(method.clone(), &attr)?),
                None => kept.push(attr),
            }
        }
        function.attrs = kept;
        for route in declared {
            registrations.push(register(function, &route)?);
        }
    }

    let self_ty = &item.self_ty;
    let (impl_generics, _, where_clause) = item.generics.split_for_impl();
    let definition = quote!(<Self as ::forgeapi::controller::ControllerDefinition>);
    // Point a missing `#[controller]` at the type rather than at the macro.
    let prefix = quote_spanned!(self_ty.span()=> #definition::PREFIX);
    let item_tokens = Item::Impl(item.clone()).into_token_stream();

    Ok(quote! {
        #item_tokens

        #[automatically_derived]
        impl #impl_generics ::forgeapi::controller::Controller for #self_ty #where_clause {
            const PREFIX: &'static str = #prefix;

            fn routes(routes: &mut ::forgeapi::controller::ControllerRoutes<Self>) {
                #definition::configure(routes);
                #(#registrations)*
            }
        }
    })
}

/// Registers one method, adapting it into a handler function.
fn register(function: &ImplItemFn, route: &Route) -> syn::Result<TokenStream> {
    let signature = &function.sig;
    let ident = &signature.ident;
    if !signature.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &signature.generics,
            "handlers cannot be generic",
        ));
    }

    let mut has_receiver = false;
    let mut types = Vec::new();
    for input in &signature.inputs {
        match input {
            FnArg::Receiver(receiver) => {
                let shared = match &receiver.kind {
                    ReceiverKind::Reference(_, _, mutability) => mutability.is_none(),
                    ReceiverKind::Typed(..) => true,
                    _ => false,
                };
                if !shared {
                    return Err(syn::Error::new_spanned(
                        receiver,
                        "controllers are shared: take `&self` or `self: Arc<Self>`",
                    ));
                }
                has_receiver = true;
            }
            FnArg::Typed(argument) => types.push(&argument.ty),
        }
    }
    if types.len() > MAX_EXTRACTORS {
        return Err(syn::Error::new_spanned(
            ident,
            "a handler can take at most 11 extractors besides `self`",
        ));
    }

    let arguments: Vec<_> = (0..types.len())
        .map(|index| format_ident!("argument_{index}"))
        .collect();
    let receiver_parameter = has_receiver.then(|| quote!(this: ::std::sync::Arc<Self>,));
    let callee = if has_receiver {
        quote!(this.#ident)
    } else {
        quote!(Self::#ident)
    };
    let await_call = signature.asyncness.map(|_| quote!(.await));
    let call = quote_spanned!(ident.span()=> #callee(#(#arguments),*) #await_call);
    let opaque = matches!(&signature.output, ReturnType::Type(_, ty)
        if mentions_impl(ty.to_token_stream()));
    // An `impl Trait` result borrows `self` in Rust 2024, so convert it while
    // the controller is still alive.
    let body = if opaque {
        quote! {
            let response = ::forgeapi::IntoResponse::into_response(#call);
            response
        }
    } else {
        call
    };
    let handler = quote_spanned! {ident.span()=>
        |#receiver_parameter #(#arguments: #types),*| async move { #body }
    };

    let Route {
        method,
        path,
        name,
        middleware,
        documentation,
    } = route;
    let inputs = &types;
    let output = match &signature.output {
        ReturnType::Type(_, ty) if !opaque => quote!(#ty),
        _ => quote!(()),
    };
    // The doc comment provides the summary and description, unless given.
    let mut comment = Vec::new();
    if let Some(text) = doc_comment(&function.attrs) {
        let (summary, description) = match text.split_once("\n\n") {
            Some((summary, description)) => (summary.replace('\n', " "), Some(description)),
            None => (text.replace('\n', " "), None),
        };
        comment.push(quote!(summary(#summary)));
        if let Some(description) = description {
            comment.push(quote!(description(#description)));
        }
    }
    let name = name.as_ref().map(|name| quote!(route.name(#name);));
    let middleware = middleware
        .iter()
        .map(|middleware| quote_spanned!(middleware.span()=> route.middleware(#middleware);));

    Ok(quote! {
        {
            let route = routes.#method(#path, #handler);
            #name
            #(#middleware)*
            // Later calls override earlier ones, so options beat the doc comment.
            ::forgeapi::__describe_route!(
                route,
                [#(#inputs),*],
                #output,
                {
                    #(#comment)*
                    #(#documentation)*
                    fallback_tag(<Self as ::forgeapi::controller::ControllerDefinition>::TAG)
                }
            );
        }
    })
}

/// Whether a type uses `impl Trait`, which cannot be named elsewhere.
fn mentions_impl(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == "impl",
        TokenTree::Group(group) => mentions_impl(group.stream()),
        _ => false,
    })
}
