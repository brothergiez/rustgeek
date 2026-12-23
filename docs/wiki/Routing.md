# Routing

## Registering routes

```rust
app.get("/users", list_users);
app.post("/users", create_user);
app.get("/users/:id", get_user);
app.put("/users/:id", replace_user);
app.patch("/users/:id", update_user);
app.delete("/users/:id", delete_user);
app.options("/users", users_options);
app.head("/users", users_head);
app.route(Method::from_bytes(b"PURGE").unwrap(), "/cache", purge);
app.any("/echo", echo); // GET, POST, PUT, PATCH, DELETE and OPTIONS
```

Each call returns a route builder, so `.name(..)` and `.middleware(..)` can
follow it.

## Path syntax

Parameters use `:name`, not `{name}`.

| Segment | Example | Matches |
|---|---|---|
| Static | `/users` | exactly `users` |
| Parameter | `/users/:id` | any single segment, such as `42` or `ana` |
| Constrained parameter | `/users/:id<uint>` | a segment that satisfies the constraint |
| Wildcard | `/files/*path` | one or more remaining segments, including slashes |

Constraints: `int` (signed), `uint` (unsigned), `alpha`, `alnum`, `slug`
(letters, digits, `-` and `_`) and `uuid`.

```rust
app.get("/posts/:id<uint>", show_post);
app.get("/articles/:slug<slug>", show_article);
app.get("/files/*path", download);
```

Wildcards must be the last segment.

## Which route wins

For each segment, the router tries static segments first, then parameters
(constrained ones before unconstrained ones), then wildcards. If a branch fails
further along the path, it goes back and tries the next one. The most specific
route therefore wins, whatever order routes were registered in:

```rust
app.get("/users/me", current_user);    // GET /users/me
app.get("/users/:id<uint>", get_user); // GET /users/42
app.get("/users/:name", profile);      // GET /users/ana
app.get("/users/*rest", users_misc);   // GET /users/42/posts
```

Two routes that match exactly the same paths conflict, and a malformed route is
an error. Both stop the application at startup with a message that names the
route. `try_route` returns the error instead of panicking.

## Built-in behaviour

- `HEAD` is served by the `GET` handler, without the body.
- `OPTIONS` on a known path returns `204 No Content` with an `Allow` header,
  unless you registered an `OPTIONS` handler.
- A known path with another method returns `405 Method Not Allowed` with
  `Allow`.
- An unknown path returns a JSON `404`, or goes to your fallback.
- Trailing and duplicate slashes are ignored: `/users/` and `//users` reach
  `/users`.
- Paths are canonicalized before any middleware runs: `//%61dmin/` becomes
  `/admin`. Paths with `.` or `..` segments, or with broken percent-encoding, are
  rejected with `400`.
- Path parameters are percent-decoded.

## Named routes

Give a route a name, then build URLs from it:

```rust
app.get("/users/:id", get_user).name("users.show");

let url = app.url_for("users.show", &[("id", "42")])?; // "/users/42"
```

`url_for` percent-encodes the values and returns an error when a parameter is
missing.

## Fallback

The fallback handles requests that match no route:

```rust
app.fallback(|uri: Uri| async move {
    (StatusCode::NOT_FOUND, format!("Nothing at {}", uri.path()))
});
```

## Route groups

A group shares a path prefix and middleware, and groups can nest:

```rust
app.group("/api/v1", |api| {
    api.middleware(rate_limit());
    api.get("/status", status);

    api.group("/users", |users| {
        users.get("/", list_users);            // GET /api/v1/users
        users.get("/:id<uint>", get_user);     // GET /api/v1/users/42

        users.group("", |writes| {             // same prefix, extra middleware
            writes.middleware(require_api_key());
            writes.post("/", create_user);
            writes.delete("/:id<uint>", delete_user);
        });
    });
});
```

Group middleware runs only for the group's routes, outside the middleware of the
routes themselves. See [Middleware](Middleware.md) for the complete order.

[Controllers](Controllers.md) are groups whose handlers are methods of a struct.

## Listing routes

`geek routes` prints every route of the application, which is the quickest way to
check prefixes and names.
