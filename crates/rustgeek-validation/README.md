# rustgeek-validation

## Install

`rustgeek` already depends on this crate. Applications should pin the facade:

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Depend on this crate directly only when the application uses it without the facade:

```toml
[dependencies]
rustgeek-validation = "=1.2.0"
```

See [Install each crate](../../docs/wiki/Install.md).

Request validation for the [RustGeek](https://github.com/brothergiez/rustgeek) framework.

```rust,ignore
use rustgeek_validation::{Validate, ValidationErrors, Validator};

impl Validate for CreateUser {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("name", &self.name).required().length(3, 50);
        v.field("email", &self.email).required().email();
        v.field("password", &self.password).min_length(8);
        v.finish()
    }
}
```

Failed validation converts into a `422 Unprocessable Entity` response:

```json
{
  "status": 422,
  "code": "VALIDATION_ERROR",
  "message": "Request validation failed",
  "errors": { "email": ["Invalid email format"] }
}
```

Most applications should depend on the [`rustgeek`](../rustgeek) facade instead.
