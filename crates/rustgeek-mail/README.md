# rustgeek-mail

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["mail"] }
rustgeek-mail = "=1.2.0"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Email for the [RustGeek](https://github.com/brothergiez/rustgeek) framework.
Send a message over SMTP, or keep it in memory while testing.

```rust,ignore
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

`MemoryMailer` records messages and sends nothing. Use it in tests and in jobs
that should not reach a real mailbox.

The facade feature is `mail`.
