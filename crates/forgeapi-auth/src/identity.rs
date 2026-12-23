use std::collections::BTreeSet;

use forgeapi_context::RequestContext;
use forgeapi_controller::FromContext;
use forgeapi_core::{ForgeError, ForgeResult};
use serde_json::{Map, Value};

use crate::{AuthError, Claims};

/// The authenticated caller of a request.
///
/// [`Authenticate`](crate::Authenticate) stores it on the request; handlers
/// receive it as an argument. A handler asking for `Identity` answers `401` when
/// nobody is authenticated; ask for `Option<Identity>` to serve both.
///
/// ```
/// use forgeapi_auth::{AuthError, Identity};
///
/// async fn delete_report(user: Identity) -> Result<&'static str, AuthError> {
///     user.require_permission("reports:delete")?;
///     Ok("deleted")
/// }
/// ```
///
/// # Permissions
///
/// A granted permission matches itself, `*` matches everything, and `reports:*`
/// matches every permission starting with `reports:`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Identity {
    subject: String,
    roles: BTreeSet<String>,
    permissions: BTreeSet<String>,
    claims: Map<String, Value>,
    session: Option<String>,
}

impl Identity {
    /// An identity without roles or permissions.
    pub fn new(subject: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            ..Self::default()
        }
    }

    /// Adds a role.
    #[must_use]
    pub fn role(mut self, role: impl Into<String>) -> Self {
        self.roles.insert(role.into());
        self
    }

    /// Adds a permission.
    #[must_use]
    pub fn permission(mut self, permission: impl Into<String>) -> Self {
        self.permissions.insert(permission.into());
        self
    }

    /// Who the caller is: the token's `sub` claim or the API key's owner.
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// The caller's roles.
    pub fn roles(&self) -> impl Iterator<Item = &str> {
        self.roles.iter().map(String::as_str)
    }

    /// The caller's permissions.
    pub fn permissions(&self) -> impl Iterator<Item = &str> {
        self.permissions.iter().map(String::as_str)
    }

    /// A custom token claim.
    pub fn claim(&self, name: &str) -> Option<&Value> {
        self.claims.get(name)
    }

    /// The session of the token, when it belongs to one.
    pub fn session_id(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// Whether the caller has `role`.
    pub fn has_role(&self, role: &str) -> bool {
        self.roles.contains(role)
    }

    /// Whether the caller has `permission`, directly or through a wildcard.
    pub fn has_permission(&self, permission: &str) -> bool {
        self.permissions.iter().any(|granted| {
            granted == permission
                || granted == "*"
                || granted
                    .strip_suffix('*')
                    .is_some_and(|prefix| prefix.ends_with(':') && permission.starts_with(prefix))
        })
    }

    /// Fails with [`AuthError::Forbidden`] without `role`.
    pub fn require_role(&self, role: &str) -> Result<(), AuthError> {
        if self.has_role(role) {
            Ok(())
        } else {
            Err(AuthError::Forbidden)
        }
    }

    /// Fails with [`AuthError::Forbidden`] without `permission`.
    pub fn require_permission(&self, permission: &str) -> Result<(), AuthError> {
        if self.has_permission(permission) {
            Ok(())
        } else {
            Err(AuthError::Forbidden)
        }
    }
}

impl From<Claims> for Identity {
    fn from(claims: Claims) -> Self {
        Self {
            subject: claims.sub,
            roles: claims.roles.into_iter().collect(),
            permissions: claims.permissions.into_iter().collect(),
            claims: claims.extra,
            session: claims.sid,
        }
    }
}

impl FromContext for Identity {
    async fn from_context(ctx: &mut RequestContext) -> ForgeResult<Self> {
        ctx.extensions()
            .get::<Identity>()
            .cloned()
            .ok_or_else(|| ForgeError::from(AuthError::MissingCredentials))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_permissions_and_wildcards() {
        let identity = Identity::new("1")
            .permission("posts:read")
            .permission("users:*");
        assert!(identity.has_permission("posts:read"));
        assert!(!identity.has_permission("posts:write"));
        assert!(identity.has_permission("users:delete"));
        assert!(!identity.has_permission("users"));
        assert!(!identity.has_permission("usersettings:read"));
        assert!(Identity::new("2").permission("*").has_permission("x"));
        // Only a whole segment may be a wildcard.
        assert!(!Identity::new("3").permission("us*").has_permission("users"));
    }
}
