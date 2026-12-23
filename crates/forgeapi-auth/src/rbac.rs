use std::collections::{BTreeMap, BTreeSet};

use crate::Identity;

/// Role-based access control: which permissions each role grants.
///
/// Keeping this mapping on the server means tokens only carry role names, and a
/// change takes effect for tokens already issued.
///
/// ```
/// use forgeapi_auth::{Identity, Rbac};
///
/// let rbac = Rbac::new()
///     .role("viewer", ["posts:read"])
///     .role("editor", ["posts:write"])
///     .role("admin", ["users:*"])
///     .inherits("editor", "viewer")
///     .inherits("admin", "editor");
///
/// let admin = rbac.expand(Identity::new("1").role("admin"));
/// assert!(admin.has_permission("posts:read"));
/// assert!(admin.has_permission("users:delete"));
/// ```
///
/// Attach it to authentication with
/// [`Authenticate::rbac`](crate::Authenticate::rbac).
#[derive(Debug, Clone, Default)]
pub struct Rbac {
    permissions: BTreeMap<String, BTreeSet<String>>,
    parents: BTreeMap<String, BTreeSet<String>>,
}

impl Rbac {
    /// A policy without roles.
    pub fn new() -> Self {
        Self::default()
    }

    /// Grants `permissions` to `role`, in addition to any granted before.
    #[must_use]
    pub fn role<P: Into<String>>(
        mut self,
        role: impl Into<String>,
        permissions: impl IntoIterator<Item = P>,
    ) -> Self {
        self.permissions
            .entry(role.into())
            .or_default()
            .extend(permissions.into_iter().map(Into::into));
        self
    }

    /// Makes `role` include everything `parent` has, including the role itself:
    /// a `Require::role(parent)` guard admits `role`.
    #[must_use]
    pub fn inherits(mut self, role: impl Into<String>, parent: impl Into<String>) -> Self {
        self.parents
            .entry(role.into())
            .or_default()
            .insert(parent.into());
        self
    }

    /// Adds the inherited roles and granted permissions to `identity`.
    #[must_use]
    pub fn expand(&self, mut identity: Identity) -> Identity {
        let mut pending: Vec<String> = identity.roles().map(str::to_owned).collect();
        let mut seen = BTreeSet::new();
        while let Some(role) = pending.pop() {
            // Visiting each role once also ends inheritance cycles.
            if !seen.insert(role.clone()) {
                continue;
            }
            pending.extend(self.parents.get(&role).into_iter().flatten().cloned());
            for permission in self.permissions.get(&role).into_iter().flatten() {
                identity = identity.permission(permission.clone());
            }
            identity = identity.role(role);
        }
        identity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_inherited_roles_even_with_cycles() {
        let rbac = Rbac::new()
            .role("a", ["a:read"])
            .role("b", ["b:read"])
            .inherits("a", "b")
            .inherits("b", "a");

        let identity = rbac.expand(Identity::new("1").role("a").permission("own"));
        assert_eq!(identity.roles().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(
            identity.permissions().collect::<Vec<_>>(),
            ["a:read", "b:read", "own"]
        );

        let unknown = rbac.expand(Identity::new("2").role("c"));
        assert_eq!(unknown.permissions().count(), 0);
    }
}
