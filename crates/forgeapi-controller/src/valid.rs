use std::ops::{Deref, DerefMut};

use forgeapi_context::RequestContext;
use forgeapi_core::ForgeResult;
use forgeapi_serializer::Json;
use forgeapi_validation::{Validate, ValidationErrors};

use crate::{FromContext, Path, Query};

/// Extracts a value with the inner extractor `E`, then validates it.
///
/// Failed validation produces the standard `422 Unprocessable Entity` response
/// with the errors grouped by field.
///
/// ```
/// use forgeapi_controller::{Json, Valid};
/// use forgeapi_validation::{Validate, ValidationErrors, Validator};
/// use serde::Deserialize;
///
/// #[derive(Deserialize)]
/// struct CreateUser {
///     email: String,
/// }
///
/// impl Validate for CreateUser {
///     fn validate(&self) -> Result<(), ValidationErrors> {
///         let mut v = Validator::new();
///         v.field("email", &self.email).required().email();
///         v.finish()
///     }
/// }
///
/// async fn create_user(Valid(Json(input)): Valid<Json<CreateUser>>) -> String {
///     format!("created {}", input.email)
/// }
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Valid<E>(pub E);

impl<E> Valid<E> {
    /// Unwraps the inner extractor.
    pub fn into_inner(self) -> E {
        self.0
    }
}

impl<E> Deref for Valid<E> {
    type Target = E;

    fn deref(&self) -> &E {
        &self.0
    }
}

impl<E> DerefMut for Valid<E> {
    fn deref_mut(&mut self) -> &mut E {
        &mut self.0
    }
}

/// Extractors whose extracted value can be validated by [`Valid`].
pub trait ValidatedExtractor {
    /// Validates the extracted value.
    fn validate_extracted(&self) -> Result<(), ValidationErrors>;
}

macro_rules! validated_extractors {
    ($($name:ident),*) => {$(
        impl<T: Validate> ValidatedExtractor for $name<T> {
            fn validate_extracted(&self) -> Result<(), ValidationErrors> {
                self.0.validate()
            }
        }
    )*};
}

validated_extractors!(Json, Query, Path);

impl<E> FromContext for Valid<E>
where
    E: FromContext + ValidatedExtractor + Send,
{
    async fn from_context(ctx: &mut RequestContext) -> ForgeResult<Self> {
        let extracted = E::from_context(ctx).await?;
        extracted.validate_extracted()?;
        Ok(Valid(extracted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forgeapi_core::{Body, Request, StatusCode, header};
    use forgeapi_validation::Validator;
    use serde::Deserialize;

    #[derive(Debug, Deserialize)]
    struct Signup {
        email: String,
        age: u8,
    }

    impl Validate for Signup {
        fn validate(&self) -> Result<(), ValidationErrors> {
            let mut v = Validator::new();
            v.field("email", &self.email).email();
            v.field("age", &self.age).min(18);
            v.finish()
        }
    }

    fn context(uri: &str, body: &'static str) -> RequestContext {
        let request = Request::builder()
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap();
        RequestContext::from_request(request)
    }

    #[tokio::test]
    async fn accepts_valid_values() {
        let mut ctx = context("/", r#"{"email":"ana@example.com","age":30}"#);
        let Valid(Json(signup)) = Valid::<Json<Signup>>::from_context(&mut ctx).await.unwrap();
        assert_eq!(signup.age, 30);
    }

    #[tokio::test]
    async fn rejects_invalid_bodies_and_queries() {
        let mut ctx = context("/", r#"{"email":"nope","age":12}"#);
        let error = Valid::<Json<Signup>>::from_context(&mut ctx)
            .await
            .unwrap_err();
        assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error.code(), "VALIDATION_ERROR");
        let details = error.details().unwrap();
        assert_eq!(details["email"][0], "Invalid email format");
        assert_eq!(details["age"][0], "Must be at least 18");

        let mut ctx = context("/?email=ana@example.com&age=1", "");
        let error = Valid::<Query<Signup>>::from_context(&mut ctx)
            .await
            .unwrap_err();
        assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn reports_extraction_errors_first() {
        let mut ctx = context("/", "{not json");
        let error = Valid::<Json<Signup>>::from_context(&mut ctx)
            .await
            .unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
    }
}
