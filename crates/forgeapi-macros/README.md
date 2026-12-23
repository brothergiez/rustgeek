# forgeapi-macros

Procedural macros for the [ForgeApi](https://github.com/brothergiez/forge-api)
framework. They generate code that refers to `::forgeapi`, so use them through
the facade crate (feature `macros`, on by default).

- `#[derive(Validate)]`: request validation rules as field attributes.
- `#[derive(Injectable)]`: constructor injection for services.
- `#[controller]` and `#[routes]`: controllers with `#[get]`, `#[post]` and the
  other method attributes.
