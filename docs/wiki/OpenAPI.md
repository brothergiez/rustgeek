# OpenAPI

With the `openapi` feature, RustGeek generates an OpenAPI 3.1 document from your
types and serves it with Swagger UI.

```toml
rustgeek = { git = "https://github.com/brothergiez/rustgeek", features = ["openapi"] }
```

Projects made with `geek new` already enable it.

## Describing the API

```rust
#[derive(Deserialize, Validate, ApiSchema)]
struct CreateUser {
    /// Shown on the profile page.
    #[validate(required, length(max = 50))]
    name: String,
    #[validate(email)]
    email: String,
}

#[derive(Serialize, ApiSchema)]
struct User {
    id: u64,
    name: String,
}

#[controller("/api/v1/users", tag = "Users")]
struct UserController;

#[routes]
impl UserController {
    /// Register a user.
    #[post(status = 201, errors(409 = "The email is already registered"))]
    async fn store(
        &self,
        Valid(Json(input)): Valid<Json<CreateUser>>,
    ) -> GeekResult<(StatusCode, Json<User>)> {
        Ok((StatusCode::CREATED, Json(User { id: 1, name: input.name })))
    }
}

app.openapi(OpenApi::new("Users API", "1.0.0").bearer_auth());
app.controller::<UserController>();
```

- The document is served at `/openapi.json`, Swagger UI at `/docs`.
- `OpenApi::new(..).without_docs()` serves only the document.

## What is documented automatically

- **Schemas.** `#[derive(ApiSchema)]` follows serde attributes, `///` comments
  and `#[validate]` rules, so a required field with a length limit appears that
  way in the document. `#[schema(description = "..", format = "..", example = .., with = ..)]`
  refines a field.
- **Controller routes.** The argument types give the parameters and the request
  body, the return type gives the response, and `///` comments give the summary
  and description.
- **Other routes** are listed with their method and path; details are missing
  until you add them.
- **Security.** Routes behind `Authenticate` or `Require` are marked as
  protected.

## Refining an operation

Route attributes in `#[routes]`:

| Attribute | Effect |
|---|---|
| `summary = ".."`, `description = ".."` | Replace the text from the doc comment |
| `status = 201` | Status of the successful response |
| `errors(404 = "..", 409 = "..")` | Error responses the operation can return |
| `tag = ".."` | Group in Swagger UI |
| `operation_id = ".."` | Identifier used by client generators |
| `deprecated` | Marks the operation as deprecated |
| `hidden` | Leaves the operation out of the document |
| `secured` | Marks a route with custom authentication as protected |
| `public` | Marks a route as public although its group authenticates |

On the controller, `tag = ".."` applies to all its routes.

Routes registered without macros get details from the route builder:

```rust
app.get("/users/:id", get_user)
    .doc(OperationDoc::new().summary("Show a user").output::<Json<User>>());
```

## Security schemes

```rust
OpenApi::new("My API", "1.0.0").bearer_auth();        // Authorization: Bearer
OpenApi::new("My API", "1.0.0").api_key("x-api-key"); // API keys
```

Swagger UI then offers an **Authorize** button, so you can try protected
endpoints from the browser.

## Exporting the document

```bash
geek openapi:generate                 # writes openapi.json
geek openapi:generate --output -      # prints it
```

Use the file to generate clients or to publish the documentation elsewhere.

## Production

Swagger UI loads its assets from a CDN, with integrity hashes. If your
deployment should not depend on that, or should not expose the UI, call
`without_docs()` and keep serving the document, or protect `/docs` and
`/openapi.json` behind authentication.
