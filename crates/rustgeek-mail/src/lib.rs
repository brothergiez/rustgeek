//! Email delivery for RustGeek.
//!
//! [`SmtpMailer`] sends through an SMTP server. [`MemoryMailer`] keeps
//! messages in memory for tests. Both implement [`Mailer`].

use std::fmt;
use std::sync::{Arc, Mutex};

use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message as SmtpMessage, Tokio1Executor};
use rustgeek_core::BoxError;
use rustgeek_error::GeekError;

/// One email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Sender address.
    pub from: String,
    /// Recipient address.
    pub to: String,
    /// Subject line.
    pub subject: String,
    /// Plain-text body.
    pub text: String,
    /// Optional HTML body.
    pub html: Option<String>,
}

impl Message {
    /// A plain-text message.
    pub fn new(
        from: impl Into<String>,
        to: impl Into<String>,
        subject: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            subject: subject.into(),
            text: text.into(),
            html: None,
        }
    }

    /// Adds an HTML body.
    #[must_use]
    pub fn html(mut self, html: impl Into<String>) -> Self {
        self.html = Some(html.into());
        self
    }
}

/// Why sending failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum MailError {
    /// The message or the server settings are not usable.
    Invalid(String),
    /// The SMTP server rejected the message or could not be reached.
    Transport(BoxError),
}

impl MailError {
    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl fmt::Display for MailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => write!(f, "invalid email: {message}"),
            Self::Transport(error) => write!(f, "cannot send email: {error}"),
        }
    }
}

impl std::error::Error for MailError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Invalid(_) => None,
            Self::Transport(error) => Some(&**error),
        }
    }
}

impl From<MailError> for GeekError {
    fn from(error: MailError) -> Self {
        match error {
            MailError::Invalid(_) => GeekError::bad_request("Invalid email"),
            MailError::Transport(error) => {
                GeekError::internal("cannot send email").with_source(error)
            }
        }
    }
}

/// Sends email.
pub trait Mailer: Send + Sync + 'static {
    /// Delivers `message`.
    fn send<'a>(&'a self, message: Message) -> rustgeek_core::BoxFuture<'a, Result<(), MailError>>;
}

/// Sends mail through SMTP with STARTTLS.
#[derive(Clone)]
pub struct SmtpMailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
}

impl fmt::Debug for SmtpMailer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpMailer").finish_non_exhaustive()
    }
}

impl SmtpMailer {
    /// Connects to `host`:`port` with STARTTLS and the given credentials.
    ///
    /// # Errors
    ///
    /// Returns [`MailError::Invalid`] when the host is empty or the transport
    /// cannot be built.
    pub fn starttls(
        host: &str,
        port: u16,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<Self, MailError> {
        let host = host.trim();
        if host.is_empty() {
            return Err(MailError::invalid("SMTP host must not be empty"));
        }
        let transport = AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)
            .map_err(|error| MailError::Transport(Box::new(error)))?
            .port(port)
            .credentials(Credentials::new(username.into(), password.into()))
            .build();
        Ok(Self { transport })
    }
}

impl Mailer for SmtpMailer {
    fn send<'a>(&'a self, message: Message) -> rustgeek_core::BoxFuture<'a, Result<(), MailError>> {
        Box::pin(async move {
            let email = build(&message)?;
            self.transport
                .send(email)
                .await
                .map_err(|error| MailError::Transport(Box::new(error)))?;
            Ok(())
        })
    }
}

fn build(message: &Message) -> Result<SmtpMessage, MailError> {
    if message.to.trim().is_empty() || message.from.trim().is_empty() {
        return Err(MailError::invalid("from and to are required"));
    }
    let from: Mailbox = message
        .from
        .parse()
        .map_err(|error| MailError::invalid(format!("from: {error}")))?;
    let to: Mailbox = message
        .to
        .parse()
        .map_err(|error| MailError::invalid(format!("to: {error}")))?;
    let builder = SmtpMessage::builder()
        .from(from)
        .to(to)
        .subject(&message.subject);
    let built = if let Some(html) = &message.html {
        builder.multipart(lettre::message::MultiPart::alternative_plain_html(
            message.text.clone(),
            html.clone(),
        ))
    } else {
        builder.body(message.text.clone())
    };
    built.map_err(|error| MailError::invalid(error.to_string()))
}

/// Records messages instead of sending them.
#[derive(Debug, Clone, Default)]
pub struct MemoryMailer {
    sent: Arc<Mutex<Vec<Message>>>,
}

impl MemoryMailer {
    /// An empty mailbox.
    pub fn new() -> Self {
        Self::default()
    }

    /// Messages sent so far, oldest first.
    pub fn sent(&self) -> Vec<Message> {
        self.sent.lock().expect("mail lock").clone()
    }
}

impl Mailer for MemoryMailer {
    fn send<'a>(&'a self, message: Message) -> rustgeek_core::BoxFuture<'a, Result<(), MailError>> {
        Box::pin(async move {
            build(&message)?;
            self.sent.lock().expect("mail lock").push(message);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_mailer_records_a_message() {
        let mailer = MemoryMailer::new();
        mailer
            .send(Message::new(
                "noreply@example.com",
                "ana@example.com",
                "Welcome",
                "Hello",
            ))
            .await
            .unwrap();
        let sent = mailer.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].subject, "Welcome");
    }

    #[tokio::test]
    async fn rejects_a_bad_address() {
        let mailer = MemoryMailer::new();
        let error = mailer
            .send(Message::new(
                "not-an-address",
                "ana@example.com",
                "Hi",
                "Hello",
            ))
            .await
            .unwrap_err();
        assert!(matches!(error, MailError::Invalid(_)));
    }

    #[test]
    fn hides_smtp_credentials() {
        let mailer = SmtpMailer::starttls("smtp.example.com", 587, "user", "secret").unwrap();
        let debug = format!("{mailer:?}");
        assert!(!debug.contains("secret"), "{debug}");
    }
}
