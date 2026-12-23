//! OpenAPI 3.1 documents and Swagger UI, from `forgeapi-openapi`.
//!
//! Register an [`OpenApi`] to serve the document at `/openapi.json` and Swagger UI
//! at `/docs`. Controllers declared with `#[routes]` describe their inputs,
//! outputs and doc comments automatically; other routes use
//! [`RouteBuilder::doc`].
//!
//! ```
//! use forgeapi::openapi::{OpenApi, OperationDoc};
//! use forgeapi::prelude::*;
//!
//! #[derive(Serialize, ApiSchema)]
//! struct User {
//!     id: u64,
//!     name: String,
//! }
//!
//! async fn list_users() -> Json<Vec<User>> {
//!     Json(Vec::new())
//! }
//!
//! let mut app = ForgeApp::new();
//! app.openapi(OpenApi::new("Users", "1.0.0"));
//! app.get("/users", list_users)
//!     .doc(OperationDoc::new().summary("List users").output::<Json<Vec<User>>>());
//!
//! let document = app.openapi_document();
//! assert_eq!(document["paths"]["/users"]["get"]["summary"], "List users");
//! ```

use forgeapi_core::{Body, Bytes, HeaderName, HeaderValue, IntoResponse, Response, header};

pub use forgeapi_openapi::*;

use crate::{ForgeApp, RouteBuilder};

impl ForgeApp {
    /// Serves the OpenAPI document and documentation page described by `api`.
    ///
    /// The document is generated when the application is finalized, so it
    /// includes routes registered later. Routes you register at the same paths
    /// take precedence. Global middleware, such as authentication, applies to
    /// these pages too.
    pub fn openapi(&mut self, api: OpenApi) -> &mut Self {
        self.openapi = Some(api);
        self
    }

    /// The OpenAPI document of the routes registered so far, using the settings
    /// given to [`ForgeApp::openapi`].
    pub fn openapi_document(&self) -> Value {
        let default;
        let api = match &self.openapi {
            Some(api) => api,
            None => {
                default = OpenApi::new("API", "0.1.0");
                &default
            }
        };
        api.generate(self.route_table().map(|(route, endpoint)| {
            let mut doc = RouteDoc::new(route.method(), route.pattern());
            doc.name = route.name();
            doc.doc = endpoint.meta.get::<OperationDoc>();
            doc.secured = self.is_secured(endpoint);
            doc
        }))
    }

    pub(crate) fn serve_openapi(&mut self) {
        let Some(api) = self.openapi.clone() else {
            return;
        };
        let document = Bytes::from(self.openapi_document().to_string());
        self.serve_static(api.get_spec_path(), "application/json", document, None);

        if let Some(path) = api.get_docs_path() {
            let script_path = docs::script_path(path);
            let policy = docs::content_security_policy(&api);
            self.serve_static(
                path,
                "text/html; charset=utf-8",
                Bytes::from(docs::page(&api, &script_path)),
                Some(policy),
            );
            self.serve_static(
                &script_path,
                "text/javascript; charset=utf-8",
                Bytes::from(docs::script(&api)),
                None,
            );
        }
    }

    fn serve_static(
        &mut self,
        path: &str,
        content_type: &'static str,
        body: Bytes,
        policy: Option<String>,
    ) {
        let taken = self
            .routes()
            .any(|route| route.method() == forgeapi_core::Method::GET && route.pattern() == path);
        if taken {
            return;
        }
        let policy = policy.and_then(|policy| HeaderValue::from_str(&policy).ok());
        self.get(path, move || {
            let response = static_response(content_type, body.clone(), policy.clone());
            async move { response }
        })
        .doc(OperationDoc::new().hidden());
    }
}

fn static_response(
    content_type: &'static str,
    body: Bytes,
    policy: Option<HeaderValue>,
) -> Response {
    let mut response = Body::from(body).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    if let Some(policy) = policy {
        headers.insert(HeaderName::from_static("content-security-policy"), policy);
    }
    response
}

impl RouteBuilder<'_> {
    /// Documents the route.
    pub fn doc(self, doc: OperationDoc) -> Self {
        self.meta(doc)
    }
}

/// Documents a controller route from the types of its method, used by the code
/// that `#[routes]` generates.
#[doc(hidden)]
#[macro_export]
macro_rules! __describe_route {
    (
        $route:ident,
        [$($input:ty),*],
        $output:ty,
        { $($option:ident($($value:expr),*))* }
    ) => {{
        #[allow(unused_imports)]
        use $crate::openapi::probe::{
            DocumentedInput as _, DocumentedOutput as _, Probe, UndocumentedInput as _,
            UndocumentedOutput as _,
        };
        let doc = $crate::openapi::OperationDoc::new();
        $(let doc = (&&Probe::<$input>::new()).add_input(doc);)*
        let doc = (&&Probe::<$output>::new()).add_output(doc);
        $(let doc = doc.$option($($value),*);)*
        $route.meta(doc);
    }};
}
