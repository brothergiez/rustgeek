# rustgeek-mail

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
