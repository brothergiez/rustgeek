use std::any::type_name;
use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use rustgeek_context::{RequestContext, RequestId};
use rustgeek_core::{
    Body, Bytes, GeekError, GeekResult, HeaderMap, Method, PathParams, Uri, Version,
};
use rustgeek_serializer::{Json, from_slice, is_json_content_type};
use serde::de::DeserializeOwned;

use crate::path::PathDeserializer;

/// Types that can be extracted from a [`RequestContext`].
///
/// Implement this trait to create custom extractors:
///
/// ```
/// use rustgeek_context::RequestContext;
/// use rustgeek_controller::FromContext;
/// use rustgeek_core::GeekError;
///
/// struct ApiKey(String);
///
/// impl FromContext for ApiKey {
///     async fn from_context(ctx: &mut RequestContext) -> Result<Self, GeekError> {
///         ctx.header("x-api-key")
///             .map(|key| ApiKey(key.to_owned()))
///             .ok_or_else(|| GeekError::unauthorized("Missing API key"))
///     }
/// }
/// ```
pub trait FromContext: Sized {
    /// Performs the extraction. A returned error is rendered as the response.
    fn from_context(
        ctx: &mut RequestContext,
    ) -> impl Future<Output = Result<Self, GeekError>> + Send;
}

macro_rules! newtype_extractor {
    ($name:ident) => {
        impl<T> Deref for $name<T> {
            type Target = T;

            fn deref(&self) -> &T {
                &self.0
            }
        }

        impl<T> DerefMut for $name<T> {
            fn deref_mut(&mut self) -> &mut T {
                &mut self.0
            }
        }

        impl<T> $name<T> {
            /// Unwraps the extracted value.
            pub fn into_inner(self) -> T {
                self.0
            }
        }
    };
}

/// Extracts path parameters.
///
/// - A single parameter deserializes into a scalar: `Path<u64>`, `Path<String>`.
/// - Several parameters deserialize into a tuple in declaration order:
///   `Path<(String, u32)>`.
/// - Any number of parameters deserialize into a struct by name.
///
/// A value that cannot be parsed (for example `abc` for a `u64`) produces
/// `400 Bad Request`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Path<T>(pub T);

newtype_extractor!(Path);

impl<T: DeserializeOwned> FromContext for Path<T> {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        T::deserialize(PathDeserializer::new(ctx.params()))
            .map(Path)
            .map_err(Into::into)
    }
}

/// Extracts and deserializes the query string. Fails with `400 Bad Request`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Query<T>(pub T);

newtype_extractor!(Query);

impl<T: DeserializeOwned> FromContext for Query<T> {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        ctx.query().map(Query)
    }
}

/// Extracts a value from the shared application state.
///
/// The value must have been registered with `GeekApp::state`; otherwise the
/// request fails with `500 Internal Server Error`.
#[derive(Debug)]
pub struct State<T>(pub Arc<T>);

impl<T> Clone for State<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Deref for State<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Send + Sync + 'static> FromContext for State<T> {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        ctx.require_state().map(State)
    }
}

/// Extracts a clone of a request-scoped extension, typically inserted by
/// middleware. Fails with `500 Internal Server Error` when it is missing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Extension<T>(pub T);

newtype_extractor!(Extension);

impl<T: Clone + Send + Sync + 'static> FromContext for Extension<T> {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        ctx.extensions()
            .get::<T>()
            .cloned()
            .map(Extension)
            .ok_or_else(|| {
                GeekError::internal(format!(
                    "request extension `{}` is missing",
                    type_name::<T>()
                ))
            })
    }
}

/// Extracts the request context itself.
///
/// The context is moved out of the handler pipeline. Extract this first, or as
/// the only argument: later extractors see an empty request.
impl FromContext for RequestContext {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        Ok(ctx.take())
    }
}

/// Extracts the id assigned by the request id middleware.
///
/// Fails with `500 Internal Server Error` when no id was assigned; use
/// `Option<RequestId>` when the middleware is optional.
impl FromContext for RequestId {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        ctx.request_id().cloned().ok_or_else(|| {
            GeekError::internal(
                "no request id assigned; register `RequestIdMiddleware` before this handler",
            )
        })
    }
}

/// Decodes a JSON body.
///
/// Requires a JSON `Content-Type` (`415` otherwise), respects the body limit
/// (`413`), and reports malformed (`400`) or mismatched (`422`) payloads.
impl<T: DeserializeOwned> FromContext for Json<T> {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        if !is_json_content_type(ctx.headers()) {
            return Err(GeekError::unsupported_media_type(
                "Expected request with `Content-Type: application/json`",
            ));
        }
        let bytes = ctx.body_bytes().await?;
        from_slice(&bytes).map(Json)
    }
}

impl FromContext for Bytes {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        ctx.body_bytes().await
    }
}

impl FromContext for String {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        ctx.body_text().await
    }
}

impl FromContext for Body {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        ctx.take_body().ok_or_else(|| {
            GeekError::internal("request body was already consumed by another extractor")
        })
    }
}

impl FromContext for HeaderMap {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        Ok(ctx.headers().clone())
    }
}

impl FromContext for Method {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        Ok(ctx.method().clone())
    }
}

impl FromContext for Uri {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        Ok(ctx.uri().clone())
    }
}

impl FromContext for Version {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        Ok(ctx.version())
    }
}

impl FromContext for PathParams {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        Ok(ctx.params().clone())
    }
}

/// Makes any extractor optional: failures become `None`.
impl<T: FromContext + Send> FromContext for Option<T> {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        Ok(T::from_context(ctx).await.ok())
    }
}

/// Lets the handler inspect extraction failures itself.
impl<T: FromContext + Send> FromContext for Result<T, GeekError> {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        Ok(T::from_context(ctx).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustgeek_core::{AppState, Request, StatusCode, header};
    use serde::Deserialize;

    fn json_request(content_type: &str, body: &'static str) -> RequestContext {
        let request = Request::builder()
            .method(Method::POST)
            .uri("/users")
            .header(header::CONTENT_TYPE, content_type)
            .body(Body::from(body))
            .unwrap();
        RequestContext::from_request(request)
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct NewUser {
        name: String,
    }

    #[tokio::test]
    async fn extracts_json_bodies() {
        let mut ctx = json_request("application/json", r#"{"name":"ana"}"#);
        let Json(user) = Json::<NewUser>::from_context(&mut ctx).await.unwrap();
        assert_eq!(user.name, "ana");
    }

    #[tokio::test]
    async fn rejects_non_json_content_types() {
        let mut ctx = json_request("text/plain", r#"{"name":"ana"}"#);
        let err = Json::<NewUser>::from_context(&mut ctx).await.unwrap_err();
        assert_eq!(err.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[tokio::test]
    async fn optional_extractors_swallow_errors() {
        let mut ctx = json_request("text/plain", "");
        let value = Option::<Json<NewUser>>::from_context(&mut ctx)
            .await
            .unwrap();
        assert!(value.is_none());
    }

    #[tokio::test]
    async fn extracts_request_ids() {
        let mut ctx = json_request("application/json", "");
        assert!(RequestId::from_context(&mut ctx).await.is_err());

        ctx.extensions_mut().insert(RequestId::new("abc"));
        let id = RequestId::from_context(&mut ctx).await.unwrap();
        assert_eq!(id.as_str(), "abc");
    }

    #[tokio::test]
    async fn extracts_the_request_context() {
        let mut ctx = json_request("application/json", "{}");
        let taken = RequestContext::from_context(&mut ctx).await.unwrap();
        assert_eq!(taken.path(), "/users");
        assert_eq!(ctx.path(), "/");
    }

    #[tokio::test]
    async fn extracts_state() {
        let mut state = AppState::new();
        state.insert(String::from("shared"));
        let mut ctx = RequestContext::new(Request::new(Body::empty()), Arc::new(state));

        let State(value) = State::<String>::from_context(&mut ctx).await.unwrap();
        assert_eq!(*value, "shared");

        let err = State::<u8>::from_context(&mut ctx).await.unwrap_err();
        assert_eq!(err.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
