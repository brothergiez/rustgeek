# Mail, search, login and other services

GraphQL has its own guide: [GraphQL](GraphQL.md).

These adapters are optional facade features. Enable only the ones the
application uses. Background jobs stay on the memory, database and Redis
queues.

## HTTP client

`rustgeek-http` accepts incoming requests. To call another server, enable
`http-client`.

```toml
rustgeek = { version = "1", features = ["http-client"] }
```

```rust
use rustgeek::http_client::HttpClient;

let http = HttpClient::new()?;
let response = http
    .post("https://api.example.com/v1/charges")
    .bearer_auth("secret")
    .json(&serde_json::json!({ "amount": 15000 }))?
    .send()
    .await?;
let created: serde_json::Value = response.json()?;
```

The default timeout is 30 seconds. A status outside `2xx` is an error. Call
`allow_error_status` to read that response yourself. Converted into
`GeekError`, a failed call becomes a sanitized `500`.

## Email

```toml
rustgeek = { version = "1", features = ["mail"] }
```

```rust
use rustgeek::mail::{Message, SmtpMailer};

let mailer = SmtpMailer::starttls("smtp.example.com", 587, "apikey", "secret")?;
mailer
    .send(Message::new(
        "noreply@example.com",
        "ana@example.com",
        "Welcome",
        "Thanks for signing up.",
    ))
    .await?;
```

`MemoryMailer` records messages and sends nothing. Use it in tests.

## Search

Enable `meilisearch` or `elasticsearch`. OpenSearch uses the Elasticsearch
client.

```rust
use rustgeek::search::Meilisearch;

let search = Meilisearch::new("http://127.0.0.1:7700", master_key)?;
search
    .add("products", &serde_json::json!({ "id": "1", "title": "Blue shirt" }))
    .await?;
let hits = search.search("products", "blue").await?;
```

Live tests run when `RUSTGEEK_TEST_MEILI_URL` or `RUSTGEEK_TEST_ELASTIC_URL`
is set.

## Third-party login

```rust
use rustgeek::oauth::OAuthClient;

let login = OAuthClient::google(client_id, client_secret, redirect_uri)?;
let url = login.authorize_url(&state);
// After the callback, check that `state` matches the value you stored.
let user = login.login(&code).await?;
```

`OAuthClient::github` uses the same methods. The result is the provider
profile: subject, email and name. Create your own session after that.

## Cloud queues

Enable `sqs`, `pubsub` or `servicebus`. Each client can send a message,
receive one and delete or acknowledge it. With the `jobs` feature, `[queue]
connection = "sqs"` uses SQS as the background job queue. Pub/Sub and Service
Bus stay message clients.

## Push notifications

```rust
use rustgeek::push::{Fcm, Notification};

let push = Fcm::new(project_id, access_token)?;
push.send(&Notification::new(device_token, "Shipped", "Your order is on the way."))
    .await?;
```

`access_token` is a Google OAuth token with the Firebase Messaging scope.
`MemoryPush` records notifications for tests.

## Payments

`stripe` creates a payment intent. `verify_webhook` checks the
`Stripe-Signature` header against the raw body. `xendit` creates an invoice.
`verify_callback` checks `x-callback-token`.

## Metrics export

```rust
use rustgeek::telemetry::OtlpExporter;

let exporter = OtlpExporter::datadog(api_key)?;
exporter.export("orders-api", &metrics.render()).await?;
```

`OtlpExporter::new_relic` uses the New Relic OTLP endpoint. Any other
collector uses `OtlpExporter::new`. The `/metrics` route stays available for
Prometheus scrapes.
