//! Format checks for common string types.

/// Whether `value` looks like an email address: a local part of at most 64
/// characters, an `@`, and a domain made of at least two dot-separated labels.
pub fn is_email(value: &str) -> bool {
    if value.len() > 254 {
        return false;
    }
    let Some((local, domain)) = value.rsplit_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~.".contains(c));
    local_ok && is_hostname(domain) && domain.contains('.')
}

/// Whether `value` is an absolute `http` or `https` URL with a valid host.
pub fn is_url(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match host_port.strip_prefix('[') {
        Some(ipv6) => {
            return ipv6.split_once(']').is_some_and(|(ip, port)| {
                ip.parse::<std::net::Ipv6Addr>().is_ok() && is_port_suffix(port)
            });
        }
        None => match host_port.rsplit_once(':') {
            Some((host, port)) if is_port_suffix(&format!(":{port}")) => host,
            Some(_) => return false,
            None => host_port,
        },
    };
    host.parse::<std::net::Ipv4Addr>().is_ok() || is_hostname(host)
}

fn is_port_suffix(suffix: &str) -> bool {
    suffix.is_empty()
        || suffix
            .strip_prefix(':')
            .is_some_and(|port| port.parse::<u16>().is_ok())
}

fn is_hostname(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_emails() {
        for valid in ["ana@example.com", "a.b+tag@sub.example.co.id", "x_y@a-b.io"] {
            assert!(is_email(valid), "{valid}");
        }
        for invalid in [
            "",
            "ana",
            "ana@",
            "@example.com",
            "ana@localhost",
            "ana@exa mple.com",
            "a..b@example.com",
            ".ana@example.com",
            "ana@-example.com",
            "ana@example..com",
        ] {
            assert!(!is_email(invalid), "{invalid}");
        }
    }

    #[test]
    fn validates_urls() {
        for valid in [
            "https://example.com",
            "http://localhost:3000/path?q=1#top",
            "https://user:pw@api.example.com/v1",
            "http://127.0.0.1",
            "http://[::1]:8080/",
        ] {
            assert!(is_url(valid), "{valid}");
        }
        for invalid in [
            "example.com",
            "ftp://example.com",
            "https://",
            "https://exa mple.com",
            "https://example.com:99999",
            "https://[nope]/",
            "javascript:alert(1)",
        ] {
            assert!(!is_url(invalid), "{invalid}");
        }
    }
}
