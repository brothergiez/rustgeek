//! Procedural macros for ForgeApi.
//!
//! These macros generate code that refers to `::forgeapi`, so use them through
//! the facade crate, which re-exports them (feature `macros`, on by default).

mod controller;
mod injectable;
mod schema;
mod serde_names;
mod validate;

use proc_macro::TokenStream;
use syn::{DeriveInput, ItemImpl, ItemStruct, parse_macro_input};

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

/// Implements `ApiSchema`, the JSON Schema used in OpenAPI documents (feature
/// `openapi`).
///
/// The schema follows serde's `rename`, `rename_all`, `skip`, `default`,
/// `flatten`, `tag`, `content` and `untagged` attributes, and turns `///`
/// comments into descriptions and `#[validate]` rules into constraints.
/// `#[schema(description = "..", format = "..", example = .., with = Type)]`
/// refines a field.
///
/// ```ignore
/// #[derive(Serialize, ApiSchema)]
/// struct User {
///     /// Assigned by the server.
///     id: u64,
///     #[schema(format = "date-time", with = String)]
///     created_at: Timestamp,
/// }
/// ```
#[proc_macro_derive(ApiSchema, attributes(schema, validate))]
pub fn derive_api_schema(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    schema::derive(input)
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

/// Declares a controller: injects its fields like `#[derive(Injectable)]` and
/// sets the path prefix of the routes declared by [`macro@routes`].
///
/// `middleware = expr` adds middleware to every route and can be repeated.
/// `tag = "..."` groups the routes in OpenAPI documents.
///
/// ```ignore
/// #[controller("/users", middleware = Require::role("admin"))]
/// struct UserController {
///     users: Arc<UserService>,
/// }
/// ```
#[proc_macro_attribute]
pub fn controller(arguments: TokenStream, item: TokenStream) -> TokenStream {
    let arguments = parse_macro_input!(arguments as controller::ControllerArgs);
    let item = parse_macro_input!(item as ItemStruct);
    controller::controller(arguments, item)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Turns the annotated methods of a [`macro@controller`] into routes.
///
/// Methods marked `#[get]`, `#[post]`, `#[put]`, `#[patch]`, `#[delete]`,
/// `#[options]` or `#[head]` take `&self` (or `self: Arc<Self>`) followed by
/// extractors. Each attribute accepts a path relative to the prefix,
/// `name = "..."` and `middleware = expr`.
///
/// With the `openapi` feature, the argument and return types and the `///`
/// comment of each method document the route. `summary`, `description`,
/// `status`, `tag`, `operation_id`, `errors(404 = "...")`, `deprecated`,
/// `hidden`, `secured` and `public` refine it.
///
/// ```ignore
/// #[routes]
/// impl UserController {
///     #[get("", name = "users.index")]
///     async fn index(&self) -> Json<Vec<User>> {
///         Json(self.users.list())
///     }
///
///     #[delete("/:id<uint>", middleware = Require::permission("users:delete"))]
///     async fn destroy(&self, Path(id): Path<u64>) -> ForgeResult<StatusCode> {
///         self.users.delete(id)?;
///         Ok(StatusCode::NO_CONTENT)
///     }
/// }
/// ```
#[proc_macro_attribute]
pub fn routes(arguments: TokenStream, item: TokenStream) -> TokenStream {
    if !arguments.is_empty() {
        return syn::Error::new(
            proc_macro2::Span::call_site(),
            "`#[routes]` takes no arguments; configure `#[controller]` instead",
        )
        .into_compile_error()
        .into();
    }
    let item = parse_macro_input!(item as ItemImpl);
    controller::routes(item)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
