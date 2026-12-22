# forgeapi-validation

Request validation for the [ForgeApi](https://github.com/brothergiez/forge-api) framework.

```rust,ignore
use forgeapi_validation::{Validate, ValidationErrors, Validator};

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

Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
