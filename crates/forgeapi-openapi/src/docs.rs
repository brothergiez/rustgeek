//! The interactive documentation page, powered by Swagger UI.
//!
//! Swagger UI is loaded from jsDelivr at a pinned version with subresource
//! integrity hashes, so the browser refuses a modified file.

use serde_json::Value;

use crate::document::OpenApi;

const VERSION: &str = "5.36.0";
const CSS_INTEGRITY: &str =
    "sha384-z/AtSaOHGn5MJ5auAHXUypohywlIWLBZo1jeGmhdpVIbCnFhxAH92cwdV41oyINc";
const JS_INTEGRITY: &str =
    "sha384-fUpRgC19yPykTqzdrUbdAg8NTiu16NEKf9U12J+IJWCg8/1mEI8f2+PEIz60Wyd+";

/// The path of the script that starts Swagger UI, below the documentation page.
pub fn script_path(docs_path: &str) -> String {
    format!("{}/ui.js", docs_path.trim_end_matches('/'))
}

/// The HTML of the documentation page.
pub fn page(api: &OpenApi, script_path: &str) -> String {
    let title = escape(api.title());
    let script = escape(script_path);
    let base = format!("https://cdn.jsdelivr.net/npm/swagger-ui-dist@{VERSION}");
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<link rel="stylesheet" href="{base}/swagger-ui.css" integrity="{CSS_INTEGRITY}" crossorigin="anonymous">
</head>
<body>
<div id="swagger-ui"></div>
<script src="{base}/swagger-ui-bundle.js" integrity="{JS_INTEGRITY}" crossorigin="anonymous"></script>
<script src="{script}"></script>
</body>
</html>
"#
    )
}

/// The script that renders the document.
pub fn script(api: &OpenApi) -> String {
    let url = Value::from(api.get_spec_path());
    format!(
        "SwaggerUIBundle({{ url: {url}, dom_id: \"#swagger-ui\", deepLinking: true, validatorUrl: null }});\n"
    )
}

/// The `content-security-policy` the page needs.
pub fn content_security_policy(api: &OpenApi) -> String {
    let mut connect = "'self'".to_owned();
    // "Try it out" sends requests to the declared servers.
    for server in api.servers() {
        if let Some((scheme, rest)) = server.split_once("://")
            && let Some(host) = rest.split('/').next()
            && !host.contains([';', ',', ' '])
        {
            connect.push_str(&format!(" {scheme}://{host}"));
        }
    }
    format!(
        "default-src 'none'; script-src 'self' https://cdn.jsdelivr.net; \
         style-src 'unsafe-inline' https://cdn.jsdelivr.net; img-src 'self' data:; \
         font-src data:; connect-src {connect}; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'"
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_the_title_and_limits_the_policy() {
        let api = OpenApi::new("<script>alert(1)</script>", "1")
            .server("https://api.example.com/v1")
            .server("/relative");
        let html = page(&api, &script_path("/docs/"));
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("src=\"/docs/ui.js\""));
        let policy = content_security_policy(&api);
        assert!(
            policy.contains("connect-src 'self' https://api.example.com;"),
            "{policy}"
        );
    }
}
