//! Push notifications for RustGeek.
//!
//! [`Fcm`] sends a notification through Firebase Cloud Messaging.
//! [`MemoryPush`] keeps notifications in memory for tests.

use std::fmt;
use std::sync::{Arc, Mutex};

use rustgeek_core::BoxError;
use rustgeek_error::GeekError;
use serde::Serialize;

/// One push notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notification {
    /// Device registration token.
    pub token: String,
    /// Notification title.
    pub title: String,
    /// Notification body.
    pub body: String,
}

impl Notification {
    /// A notification for one device.
    pub fn new(
        token: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            token: token.into(),
            title: title.into(),
            body: body.into(),
        }
    }
}

/// A push delivery failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum PushError {
    /// Firebase could not be reached or rejected the message.
    Backend(BoxError),
    /// A setting or notification is not usable.
    Invalid(String),
}

impl PushError {
    fn backend(error: impl Into<BoxError>) -> Self {
        Self::Backend(error.into())
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl fmt::Display for PushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(error) => write!(f, "push notification failed: {error}"),
            Self::Invalid(message) => write!(f, "invalid push notification: {message}"),
        }
    }
}

impl std::error::Error for PushError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Backend(error) => Some(&**error),
            Self::Invalid(_) => None,
        }
    }
}

impl From<PushError> for GeekError {
    fn from(error: PushError) -> Self {
        match error {
            PushError::Invalid(_) => GeekError::bad_request("Invalid notification"),
            PushError::Backend(error) => {
                GeekError::internal("push notification failed").with_source(error)
            }
        }
    }
}

/// Sends notifications to Firebase Cloud Messaging.
#[derive(Clone)]
pub struct Fcm {
    http: reqwest::Client,
    project: String,
    access_token: String,
}

impl fmt::Debug for Fcm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fcm")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

impl Fcm {
    /// `access_token` is a Google OAuth token for the Firebase Messaging scope.
    pub fn new(
        project: impl Into<String>,
        access_token: impl Into<String>,
    ) -> Result<Self, PushError> {
        let project = project.into();
        let access_token = access_token.into();
        if project.trim().is_empty() {
            return Err(PushError::invalid("project must not be empty"));
        }
        if access_token.trim().is_empty() {
            return Err(PushError::invalid("access token must not be empty"));
        }
        let http = reqwest::Client::builder()
            .build()
            .map_err(PushError::backend)?;
        Ok(Self {
            http,
            project,
            access_token,
        })
    }

    /// Sends `notification` to its device token.
    pub async fn send(&self, notification: &Notification) -> Result<(), PushError> {
        check(notification)?;
        let url = format!(
            "https://fcm.googleapis.com/v1/projects/{}/messages:send",
            self.project
        );
        let payload = serde_json::json!({
            "message": {
                "token": notification.token,
                "notification": {
                    "title": notification.title,
                    "body": notification.body
                }
            }
        });
        let response = self
            .http
            .post(url)
            .bearer_auth(&self.access_token)
            .json(&payload)
            .send()
            .await
            .map_err(PushError::backend)?;
        if !response.status().is_success() {
            return Err(PushError::backend(format!(
                "FCM returned {}",
                response.status()
            )));
        }
        Ok(())
    }
}

/// Records notifications instead of sending them.
#[derive(Clone, Default)]
pub struct MemoryPush {
    sent: Arc<Mutex<Vec<Notification>>>,
}

impl fmt::Debug for MemoryPush {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryPush").finish_non_exhaustive()
    }
}

impl MemoryPush {
    /// An empty recorder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `notification`.
    pub fn send(&self, notification: &Notification) -> Result<(), PushError> {
        check(notification)?;
        self.sent
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(notification.clone());
        Ok(())
    }

    /// Notifications recorded so far.
    pub fn sent(&self) -> Vec<Notification> {
        self.sent
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }
}

fn check(notification: &Notification) -> Result<(), PushError> {
    if notification.token.trim().is_empty() {
        return Err(PushError::invalid("token must not be empty"));
    }
    if notification.title.trim().is_empty() {
        return Err(PushError::invalid("title must not be empty"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_records_a_notification() {
        let push = MemoryPush::new();
        let note = Notification::new("device", "Hi", "Hello");
        push.send(&note).unwrap();
        assert_eq!(push.sent(), vec![note]);
    }

    #[test]
    fn rejects_an_empty_token() {
        let push = MemoryPush::new();
        let error = push
            .send(&Notification::new("", "Hi", "Hello"))
            .unwrap_err();
        assert!(matches!(error, PushError::Invalid(_)));
    }

    #[test]
    fn hides_the_access_token() {
        let push = Fcm::new("demo", "secret-token").unwrap();
        let debug = format!("{push:?}");
        assert!(!debug.contains("secret-token"));
        assert!(Fcm::new("", "token").is_err());
    }
}
