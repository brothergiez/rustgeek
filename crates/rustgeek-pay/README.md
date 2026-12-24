# rustgeek-pay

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
