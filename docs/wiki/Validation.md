# Validation

Validation rejects bad input before a handler runs. A payload implements
`Validate`, and the handler extracts it through `Valid`:

```rust
async fn create_user(Valid(Json(input)): Valid<Json<CreateUser>>) -> GeekResult<Json<User>> {
    // `input` passed every rule.
}
```

When a rule fails, the response is `422 VALIDATION_ERROR`, with every failed rule
listed per field (see [Errors](Errors.md)). `Valid` works with `Json`, `Query`
and `Path`.

## Derived rules

With the `macros` feature (on by default), rules are attributes:

```rust
#[derive(Deserialize, Validate)]
struct CreateUser {
    #[validate(required, length(min = 3, max = 50))]
    name: String,
    #[validate(required, email)]
    email: String,
    #[validate(range(min = 18, max = 120))]
    age: u8,
    #[validate(url)]
    website: Option<String>,
    #[validate(one_of("admin", "member"))]
    role: String,
    #[validate(length(max = 5), each(required, length(max = 20)))]
    tags: Vec<String>,
    #[validate(nested)]
    address: Address,
}
```

| Attribute | Checks |
|---|---|
| `required` | Not empty |
| `length(min = .., max = ..)` | Characters of a string, items of a collection |
| `range(min = .., max = ..)` | Numbers |
| `email`, `url` | Format |
| `one_of("a", "b")` | One of the listed values |
| `matches(predicate, message = "..")` | Your function returns `true` |
| `custom = function` | Your function returns `Ok(())` or an error message |
| `nested` | Validates a field that implements `Validate` |
| `each(..)` | Applies rules to every item of a collection |
| `message = ".."` | Replaces the message of the rule before it |

`#[validate(custom = function)]` on the struct itself checks several fields
together, such as a password and its confirmation. Error keys follow serde's
`rename` and `rename_all`.

## Rules written by hand

`Validate` can also be implemented directly, which suits rules that depend on
runtime data:

```rust
impl Validate for CreateUser {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("name", &self.name).required().length(3, 50);
        v.field("email", &self.email).required().email();
        v.field("age", &self.age).range(18, 120);
        v.field("website", &self.website).url();
        v.field("tags", &self.tags).max_length(5);
        v.each("tags", &self.tags, |tag| {
            tag.required().max_length(20);
        });
        v.check(
            self.password == self.password_confirmation,
            "password_confirmation",
            "Does not match the password",
        );
        v.finish()
    }
}
```

| Rule | Applies to | Default message |
|---|---|---|
| `required()` | Strings, collections, `Option` | `This field is required` |
| `length(min, max)`, `min_length`, `max_length` | Strings and collections | `Must contain at least 3 characters` |
| `range(min, max)`, `min`, `max` | Integers and floats | `Must be at least 18` |
| `email()`, `url()` | Strings | `Invalid email format`, `Invalid URL` |
| `one_of(&[..])` | Strings | `Must be one of: draft, published` |
| `matches(predicate, message)` | Strings | Your message |
| `custom(check)` | Any value | Your message |
| `nested()` | Nested `Validate` types | Errors keyed as `address.city` |

`.message("...")` replaces the message of the rule just added.

## Optional fields and partial updates

Rules on an absent `Option` are skipped, so a `PATCH` payload whose fields are
all `Option` validates only the fields the client sent.

## Validation is not authorization

Validation checks the shape of the input. Whether the user may perform the
action is decided by [guards](Security.md#guards-and-roles) and in the handler,
for example by checking that the user owns the resource.
