# forgeapi-macros

Procedural macros for the [ForgeApi](https://github.com/brothergiez/forge-api)
framework. They generate code that refers to `::forgeapi`, so use them through
the facade crate (feature `macros`, on by default).

- `#[derive(Validate)]`: request validation rules as field attributes.
- `#[derive(Injectable)]`: constructor injection for services.
- `#[derive(ApiSchema)]`: JSON Schema for OpenAPI documents (feature `openapi`).
- `#[controller]` and `#[routes]`: controllers with `#[get]`, `#[post]` and the
  other method attributes.
