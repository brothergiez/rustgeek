//! Procedural macros for ForgeApi.
//!
//! These macros generate code that refers to `::forgeapi`, so use them through
//! the facade crate, which re-exports them (feature `macros`, on by default).

mod injectable;
mod serde_names;
mod validate;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

/// Implements `Validate` from `#[validate(...)]` attributes.
///
/// | Rule | Meaning |
/// |---|---|
/// | `required` | `Some`, a non-blank string or a non-empty collection |
/// | `email`, `url` | a well-formed address |
/// | `length(min = 3, max = 20)` | characters or items |
/// | `range(min = 1, max = 10)` | numbers |
/// | `one_of("a", "b")` | one of the listed strings |
/// | `matches = path` | `fn(&str) -> bool` returns `true` |
/// | `custom = path` | `fn(&FieldType) -> Result<(), impl Into<String>>` |
/// | `nested` | the value implements `Validate` |
/// | `each(...)` | the rules above, for every item of a collection |
/// | `message = "..."` | replaces the message of the preceding rule |
///
/// On the struct, `#[validate(custom = path)]` runs
/// `fn(&Self, &mut Validator)` for rules spanning several fields. Error keys
/// follow `#[serde(rename)]` and `#[serde(rename_all)]`.
///
/// ```ignore
/// #[derive(Deserialize, Validate)]
/// struct CreateUser {
///     #[validate(required, length(min = 3))]
///     name: String,
///     #[validate(email)]
///     email: String,
/// }
/// ```
#[proc_macro_derive(Validate, attributes(validate))]
pub fn derive_validate(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    validate::derive(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Implements `Injectable`, resolving every field from the container.
///
/// Fields are `Arc<T>`, or `Option<Arc<T>>` for a dependency that may be
/// missing. Fields marked `#[inject(default)]` use `Default::default()` instead.
///
/// ```ignore
/// #[derive(Injectable)]
/// struct UserService {
///     repository: Arc<UserRepository>,
///     #[inject(default)]
///     hits: AtomicU64,
/// }
/// ```
#[proc_macro_derive(Injectable, attributes(inject))]
pub fn derive_injectable(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    injectable::derive(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
