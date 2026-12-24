//! `#[derive(Injectable)]`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Attribute, Data, DataStruct, DeriveInput, Fields, Generics, Ident, Index, Member};

/// The most dependencies a tuple of `Dependencies` supports.
const MAX_DEPENDENCIES: usize = 12;

pub(crate) fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`Injectable` can only be derived for structs",
        ));
    };
    implement(&input.ident, &input.generics, data)
}

/// Implements `Injectable` for a struct, resolving every field except those
/// marked `#[inject(default)]`.
pub(crate) fn implement(
    ident: &Ident,
    generics: &Generics,
    data: &DataStruct,
) -> syn::Result<TokenStream> {
    let mut types = Vec::new();
    let mut bindings = Vec::new();
    let mut members = Vec::new();
    let mut values = Vec::new();
    let mut concrete = Vec::new();

    let fields: Vec<_> = match &data.fields {
        Fields::Unit => Vec::new(),
        fields => fields.iter().collect(),
    };
    for (index, field) in fields.into_iter().enumerate() {
        members.push(match &field.ident {
            Some(ident) => Member::Named(ident.clone()),
            None => Member::Unnamed(Index::from(index)),
        });
        if uses_default(&field.attrs)? {
            values.push(quote!(::core::default::Default::default()));
        } else {
            let binding = format_ident!("dependency_{index}");
            values.push(quote!(#binding));
            bindings.push(binding);
            types.push(&field.ty);
            if let Some(service) = concrete_service(&field.ty) {
                concrete.push(register_concrete(&service));
            }
        }
    }

    if types.len() > MAX_DEPENDENCIES {
        return Err(syn::Error::new(
            ident.span(),
            "a service can have at most 12 dependencies; group some of them into another service",
        ));
    }
    // A single dependency is not wrapped in a tuple.
    let (dependencies, pattern) = match types.as_slice() {
        [single] => {
            let binding = &bindings[0];
            (quote!(#single), quote!(#binding))
        }
        _ => (quote!((#(#types,)*)), quote!((#(#bindings,)*))),
    };

    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::rustgeek::di::Injectable for #ident #type_generics #where_clause {
            type Dependencies = #dependencies;

            fn inject(#pattern: Self::Dependencies) -> Self {
                Self { #(#members: #values,)* }
            }

            fn register_dependencies(services: &mut ::rustgeek::di::ContainerBuilder) {
                #(#concrete)*
                let _ = services;
            }
        }
    })
}

/// The concrete service inside `Arc<T>`. Trait objects and `Option<Arc<T>>` are
/// not registered automatically.
fn concrete_service(ty: &syn::Type) -> Option<syn::Type> {
    let syn::Type::Path(path) = ty else {
        return None;
    };
    let segment = path.path.segments.last()?;
    if segment.ident != "Arc" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    let mut types = arguments.args.iter().filter_map(|argument| match argument {
        syn::GenericArgument::Type(ty) => Some(ty),
        _ => None,
    });
    let inner = types.next()?;
    if types.next().is_some() || matches!(inner, syn::Type::TraitObject(_)) {
        return None;
    }
    Some(inner.clone())
}

/// Registers `service` when that concrete type implements `Injectable`.
fn register_concrete(service: &syn::Type) -> TokenStream {
    quote! {
        {
            trait __GeekFallback {
                fn __geek_register(&self, _services: &mut ::rustgeek::di::ContainerBuilder) {}
            }
            trait __GeekInjectable {
                fn __geek_register(&self, services: &mut ::rustgeek::di::ContainerBuilder);
            }
            struct __GeekProbe<T: ?Sized>(::core::marker::PhantomData<T>);
            impl<T: ?Sized> __GeekFallback for __GeekProbe<T> {}
            impl<T: ::rustgeek::di::Injectable> __GeekInjectable for &__GeekProbe<T> {
                fn __geek_register(&self, services: &mut ::rustgeek::di::ContainerBuilder) {
                    if services.begin_injectable::<T>() {
                        <T as ::rustgeek::di::Injectable>::register_dependencies(services);
                        services.finish_injectable::<T>();
                    }
                }
            }
            let __geek_probe = __GeekProbe::<#service>(::core::marker::PhantomData);
            (&&__geek_probe).__geek_register(services);
        }
    }
}

fn uses_default(attrs: &[Attribute]) -> syn::Result<bool> {
    let mut default = false;
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("inject")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("default") {
                default = true;
                Ok(())
            } else {
                Err(syn::Error::new(meta.path.span(), "expected `default`"))
            }
        })?;
    }
    Ok(default)
}
