# rustgeek-pay

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["stripe"] }
rustgeek-pay = "=1.2.1"
```

Use feature `xendit` for Xendit. The crate pin stays the same.

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Payments for the [RustGeek](https://github.com/brothergiez/rustgeek) framework.

| Feature | Type | Service |
|---|---|---|
| `stripe` | `Stripe` | Stripe payment intents |
| `xendit` | `Xendit` | Xendit invoices |

```rust,ignore
let stripe = Stripe::new(secret_key)?;
let intent = stripe.create_payment_intent(2000, "usd").await?;
stripe.verify_webhook(raw_body, signature_header, webhook_secret)?;
```

```rust,ignore
let xendit = Xendit::new(secret_key)?;
let invoice = xendit.create_invoice("order-1", 150000, "Order 1").await?;
xendit.verify_callback(callback_token, expected_token)?;
```

Amounts use the provider's smallest currency unit for Stripe and whole rupiah
for Xendit invoices. Webhook and callback checks reject a bad signature.

The facade features are `stripe` and `xendit`.
