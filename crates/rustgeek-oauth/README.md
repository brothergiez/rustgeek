# rustgeek-oauth

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["oauth"] }
rustgeek-oauth = "=1.2.0"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Third-party login for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework. Google and GitHub use the authorization-code flow.

```rust,ignore
let google = OAuthClient::google(client_id, client_secret, redirect_uri)?;
let url = google.authorize_url("random-state");
// send the browser to `url`, then on the callback:
let user = google.login(&code).await?;
```

`login` exchanges the code and loads the profile: subject, email and name.
The application then creates its own session. Store `state` and check it on
the callback.

The facade feature is `oauth`.
