# rustgeek-macros

Procedural macros for the [ForgeApi](https://github.com/brothergiez/rustgeek)
framework. They generate code that refers to `::rustgeek`, so use them through
the facade crate (feature `macros`, on by default).

- `#[derive(Validate)]`: request validation rules as field attributes.
- `#[derive(Injectable)]`: constructor injection for services.
- `#[derive(ApiSchema)]`: JSON Schema for OpenAPI documents (feature `openapi`).
- `#[controller]` and `#[routes]`: controllers with `#[get]`, `#[post]` and the
  other method attributes.
