//! JSON serialization for ForgeApi.
//!
//! [`Json`] is both a response type and (through `rustgeek-controller`) a request
//! extractor:
//!
//! ```
//! use rustgeek_core::IntoResponse;
//! use rustgeek_serializer::Json;
//! use serde::Serialize;
//!
//! #[derive(Serialize)]
//! struct Hello { message: &'static str }
//!
//! let response = Json(Hello { message: "hi" }).into_response();
//! assert_eq!(response.headers()["content-type"], "application/json");
//! ```

use std::ops::{Deref, DerefMut};

use rustgeek_core::{
    Body, Bytes, ForgeError, ForgeResult, HeaderMap, HeaderValue, IntoResponse, Response,
    StatusCode, header,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use serde_json::{Value, json};

/// The `application/json` media type.
pub const APPLICATION_JSON: &str = "application/json";

/// A JSON request body or response.
///
/// As a response, `Json<T>` serializes `T` and sets
/// `Content-Type: application/json`. Serialization failures produce a
/// `500 Internal Server Error`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Json<T>(pub T);

impl<T> Json<T> {
    /// Unwraps the inner value.
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> Deref for Json<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Json<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T> From<T> for Json<T> {
    fn from(value: T) -> Self {
        Self(value)
    }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        match to_bytes(&self.0) {
            Ok(bytes) => {
                let mut response = Response::new(Body::from(bytes));
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static(APPLICATION_JSON),
                );
                response
            }
            Err(err) => err.into_response(),
        }
    }
}

/// Serializes `value` to JSON bytes.
pub fn to_bytes<T: Serialize + ?Sized>(value: &T) -> ForgeResult<Bytes> {
    serde_json::to_vec(value)
        .map(Bytes::from)
        .map_err(|err| ForgeError::internal("Failed to serialize JSON response").with_source(err))
}

/// Deserializes a JSON payload.
///
/// Syntax errors produce `400 Bad Request` (`INVALID_JSON`); payloads that are valid
/// JSON but do not match `T` produce `422 Unprocessable Entity` (`VALIDATION_ERROR`).
pub fn from_slice<T: DeserializeOwned>(bytes: &[u8]) -> ForgeResult<T> {
    serde_json::from_slice(bytes).map_err(|err| {
        use serde_json::error::Category;
        match err.classify() {
            Category::Data => ForgeError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "VALIDATION_ERROR",
                format!("Invalid JSON body: {err}"),
            ),
            Category::Syntax | Category::Eof | Category::Io => {
                ForgeError::bad_request(format!("Malformed JSON body: {err}"))
                    .with_code("INVALID_JSON")
            }
        }
    })
}

/// Returns `true` when the `Content-Type` header denotes JSON
/// (`application/json` or any `application/*+json` type).
pub fn is_json_content_type(headers: &HeaderMap) -> bool {
    let Some(content_type) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };

    let essence = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();

    essence == APPLICATION_JSON
        || essence
            .strip_prefix("application/")
            .is_some_and(|subtype| subtype.ends_with("+json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Deserialize, PartialEq)]
    struct User {
        name: String,
        age: u8,
    }

    #[test]
    fn decodes_valid_payloads() {
        let user: User = from_slice(br#"{"name":"ana","age":30}"#).unwrap();
        assert_eq!(
            user,
            User {
                name: "ana".into(),
                age: 30
            }
        );
    }

    #[test]
    fn classifies_errors() {
        let syntax = from_slice::<User>(b"{not json").unwrap_err();
        assert_eq!(syntax.status(), StatusCode::BAD_REQUEST);
        assert_eq!(syntax.code(), "INVALID_JSON");

        let data = from_slice::<User>(br#"{"name":"ana"}"#).unwrap_err();
        assert_eq!(data.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn detects_json_content_types() {
        let mut headers = HeaderMap::new();
        for (value, expected) in [
            ("application/json", true),
            ("application/json; charset=utf-8", true),
            ("Application/JSON", true),
            ("application/problem+json", true),
            ("text/plain", false),
            ("application/jsonx", false),
        ] {
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(value));
            assert_eq!(is_json_content_type(&headers), expected, "{value}");
        }
    }

    #[test]
    fn serializes_responses() {
        let response = Json(json!({ "ok": true })).into_response();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], APPLICATION_JSON);
    }
}
