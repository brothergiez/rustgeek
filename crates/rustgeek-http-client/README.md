# rustgeek-http-client

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["http-client"] }
rustgeek-http-client = "=1.2.3"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Outbound HTTP for the [RustGeek](https://github.com/brothergiez/rustgeek) framework.
Send `GET`, `POST` and other requests to another server, with JSON, form bodies,
bearer tokens and a request timeout.

```rust,ignore
let http = HttpClient::new()?;
let response = http
    .post("https://api.example.com/v1/charges")
    .bearer_auth("secret")
    .json(&Charge { amount: 15000 })?
    .send()
    .await?;
let created: ChargeResponse = response.json()?;
```

A status outside `2xx` is an error. Call `allow_error_status` when the caller
wants to inspect that response. Transport failures become a sanitized error
when they are converted into `GeekError`.

The facade feature is `http-client`. `rustgeek-http` remains the server
transport.
