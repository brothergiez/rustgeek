//! One spelling for every request path.
//!
//! The router ignores empty segments and decodes parameters, so without this a
//! check on [`RequestContext::path`](rustgeek_context::RequestContext::path)
//! such as `starts_with("/admin")` could be sidestepped with `//admin` or
//! `/%61dmin`.

use std::borrow::Cow;

use rustgeek_core::{ForgeError, Request, Uri};

/// Rewrites the path of `request` in canonical form.
///
/// Empty segments and trailing slashes are removed, needless percent-encoding is
/// decoded and the remaining escapes are written in upper case.
pub(crate) fn canonicalize(request: &mut Request) -> Result<(), ForgeError> {
    let uri = request.uri();
    let Cow::Owned(mut path) = canonical_path(uri.path())? else {
        return Ok(());
    };
    if let Some(query) = uri.query() {
        path.push('?');
        path.push_str(query);
    }
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = Some(path.parse().map_err(|_| invalid())?);
    *request.uri_mut() = Uri::from_parts(parts).map_err(|_| invalid())?;
    Ok(())
}

fn invalid() -> ForgeError {
    ForgeError::bad_request("Invalid request path").with_code("INVALID_PATH")
}

fn canonical_path(path: &str) -> Result<Cow<'_, str>, ForgeError> {
    // `OPTIONS *` and `CONNECT` targets are not paths.
    let Some(rest) = path.strip_prefix('/') else {
        return Ok(Cow::Borrowed(path));
    };
    let mut canonical = String::with_capacity(path.len());
    for segment in rest.split('/').filter(|segment| !segment.is_empty()) {
        canonical.push('/');
        let start = canonical.len();
        push_segment(&mut canonical, segment)?;
        // Servers and proxies disagree on what these mean.
        if matches!(&canonical[start..], "." | "..") {
            return Err(invalid());
        }
    }
    if canonical.is_empty() {
        canonical.push('/');
    }
    Ok(if canonical == path {
        Cow::Borrowed(path)
    } else {
        Cow::Owned(canonical)
    })
}

fn push_segment(out: &mut String, segment: &str) -> Result<(), ForgeError> {
    let mut parts = segment.split('%');
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let byte = part
            .get(..2)
            .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            // A stray `%` could form a new escape once others are decoded.
            .ok_or_else(invalid)?;
        // Characters that mean the same escaped or not (RFC 3986 `pchar`).
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
        out.push_str(&part[2..]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical(path: &str) -> Option<String> {
        canonical_path(path).ok().map(Cow::into_owned)
    }

    #[test]
    fn spells_paths_one_way() {
        for (path, expected) in [
            ("/", "/"),
            ("*", "*"),
            ("//", "/"),
            ("//admin///users/", "/admin/users"),
            ("/%61dmin/%6d%65", "/admin/me"),
            ("/a%2fb/%3f%23%25", "/a%2Fb/%3F%23%25"),
            ("/caf%c3%a9", "/caf%C3%A9"),
            ("/a%40b%3Ac", "/a@b:c"),
            ("/.well-known/x..y", "/.well-known/x..y"),
        ] {
            assert_eq!(canonical(path).as_deref(), Some(expected), "{path}");
        }
    }

    #[test]
    fn rejects_ambiguous_paths() {
        for path in [
            "/a/../admin",
            "/./a",
            "/%2e%2E/a",
            "/%",
            "/%4",
            "/%zz",
            "/%%36D",
            "/%+1",
        ] {
            assert_eq!(canonical(path), None, "{path}");
        }
    }
}
