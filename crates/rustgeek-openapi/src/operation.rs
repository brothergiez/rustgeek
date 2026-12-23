//! What a route accepts and returns.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use rustgeek_controller::{Path, Query, Valid};
use rustgeek_core::{Html, StatusCode};
use rustgeek_serializer::Json;
use serde_json::{Map, Value, json};

use crate::schema::{ApiSchema, Components};

/// The media type of JSON bodies.
const JSON: &str = "application/json";

/// The parts of an operation contributed by a handler's arguments and output.
#[derive(Debug, Default)]
pub struct Operation {
    pub(crate) query: Vec<Value>,
    pub(crate) path_scalar: Option<Value>,
    pub(crate) path_properties: Map<String, Value>,
    pub(crate) request_body: Option<Value>,
    pub(crate) content: Option<(&'static str, Value)>,
    pub(crate) responses: BTreeMap<u16, Value>,
    pub(crate) validates: bool,
}

impl Operation {
    /// Declares the request body.
    pub fn request_body(&mut self, content_type: &str, schema: Value, required: bool) {
        self.request_body = Some(json!({
            "required": required,
            "content": { content_type: { "schema": schema } },
        }));
    }

    /// Declares a query parameter.
    pub fn query_parameter(&mut self, name: &str, schema: Value, required: bool) {
        self.query.push(json!({
            "name": name,
            "in": "query",
            "required": required,
            "schema": schema,
        }));
    }

    /// Declares the type of the only path parameter.
    pub fn path_value(&mut self, schema: Value) {
        self.path_scalar = Some(schema);
    }

    /// Declares the type of a named path parameter.
    pub fn path_parameter(&mut self, name: &str, schema: Value) {
        self.path_properties.insert(name.to_owned(), schema);
    }

    /// Declares the body of the successful response.
    pub fn success(&mut self, content_type: &'static str, schema: Value) {
        self.content = Some((content_type, schema));
    }

    /// Declares another response.
    pub fn response(&mut self, status: u16, description: &str, schema: Option<Value>) {
        let mut response = json!({ "description": description });
        if let Some(schema) = schema {
            response["content"] = json!({ JSON: { "schema": schema } });
        }
        self.responses.insert(status, response);
    }

    /// Records that invalid input is rejected with `422`.
    pub fn validates(&mut self) {
        self.validates = true;
    }
}

/// An extractor that documents what it reads from the request.
///
/// Implemented for `Json`, `Query`, `Path` and `Valid` of types implementing
/// [`ApiSchema`]. Implement it for custom extractors.
pub trait DescribeInput {
    /// Adds the input to the operation.
    fn describe(operation: &mut Operation, components: &mut Components);
}

/// A response type that documents what it returns.
pub trait DescribeOutput {
    /// Adds the output to the operation.
    fn describe(operation: &mut Operation, components: &mut Components);
}

impl<T: ApiSchema> DescribeInput for Json<T> {
    fn describe(operation: &mut Operation, components: &mut Components) {
        let schema = T::schema(components);
        operation.request_body(JSON, schema, T::is_required());
    }
}

/// Each property of an object becomes a query parameter.
impl<T: ApiSchema> DescribeInput for Query<T> {
    fn describe(operation: &mut Operation, components: &mut Components) {
        let schema = T::schema(components);
        for (name, schema, required) in properties(components, &schema) {
            operation.query_parameter(&name, schema, required);
        }
    }
}

impl<T: ApiSchema> DescribeInput for Path<T> {
    fn describe(operation: &mut Operation, components: &mut Components) {
        let schema = T::schema(components);
        let fields = properties(components, &schema);
        if fields.is_empty() {
            operation.path_value(schema);
        }
        for (name, schema, _) in fields {
            operation.path_parameter(&name, schema);
        }
    }
}

impl<E: DescribeInput> DescribeInput for Valid<E> {
    fn describe(operation: &mut Operation, components: &mut Components) {
        E::describe(operation, components);
        operation.validates();
    }
}

impl<E: DescribeInput> DescribeInput for Option<E> {
    fn describe(operation: &mut Operation, components: &mut Components) {
        let had_body = operation.request_body.is_some();
        E::describe(operation, components);
        if !had_body && let Some(body) = &mut operation.request_body {
            body["required"] = false.into();
        }
    }
}

/// The `(name, schema, required)` of each property of an object schema.
fn properties(components: &Components, schema: &Value) -> Vec<(String, Value, bool)> {
    let schema = components.resolve(schema);
    if let Some(parts) = schema.get("allOf").and_then(Value::as_array) {
        return parts
            .iter()
            .flat_map(|part| properties(components, part))
            .collect();
    }
    let required = schema.get("required").and_then(Value::as_array);
    schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(name, property)| {
            let required =
                required.is_some_and(|required| required.iter().any(|item| item == name));
            (name.clone(), property.clone(), required)
        })
        .collect()
}

impl<T: ApiSchema> DescribeOutput for Json<T> {
    fn describe(operation: &mut Operation, components: &mut Components) {
        let schema = T::schema(components);
        operation.success(JSON, schema);
    }
}

impl DescribeOutput for String {
    fn describe(operation: &mut Operation, _: &mut Components) {
        operation.success("text/plain", json!({ "type": "string" }));
    }
}

impl DescribeOutput for &str {
    fn describe(operation: &mut Operation, components: &mut Components) {
        String::describe(operation, components);
    }
}

impl<T> DescribeOutput for Html<T> {
    fn describe(operation: &mut Operation, _: &mut Components) {
        operation.success("text/html", json!({ "type": "string" }));
    }
}

impl DescribeOutput for () {
    fn describe(_: &mut Operation, _: &mut Components) {}
}

/// The status is chosen at run time: set it with [`OperationDoc::status`].
impl DescribeOutput for StatusCode {
    fn describe(_: &mut Operation, _: &mut Components) {}
}

impl<T: DescribeOutput> DescribeOutput for (StatusCode, T) {
    fn describe(operation: &mut Operation, components: &mut Components) {
        T::describe(operation, components);
    }
}

impl<T: DescribeOutput, E> DescribeOutput for Result<T, E> {
    fn describe(operation: &mut Operation, components: &mut Components) {
        T::describe(operation, components);
    }
}

type Part = Arc<dyn Fn(&mut Operation, &mut Components) + Send + Sync>;

/// The documentation of one route.
///
/// Controllers declared with `#[routes]` build it from method signatures and doc
/// comments. Other routes can describe themselves:
///
/// ```
/// use rustgeek_openapi::OperationDoc;
///
/// let doc = OperationDoc::new()
///     .summary("Create a user")
///     .tag("users")
///     .request::<String>()
///     .response::<u64>(201)
///     .error(409, "The email is taken");
/// ```
#[derive(Clone, Default)]
pub struct OperationDoc {
    pub(crate) summary: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) operation_id: Option<String>,
    pub(crate) tags: Vec<String>,
    pub(crate) status: Option<u16>,
    pub(crate) secured: Option<bool>,
    pub(crate) deprecated: bool,
    pub(crate) hidden: bool,
    parts: Vec<Part>,
}

impl OperationDoc {
    /// Empty documentation.
    pub fn new() -> Self {
        Self::default()
    }

    /// A short title.
    #[must_use]
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// A longer explanation, in Markdown.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// The unique identifier used by client generators. Defaults to the route
    /// name, or one made from the method and path.
    #[must_use]
    pub fn operation_id(mut self, id: impl Into<String>) -> Self {
        self.operation_id = Some(id.into());
        self
    }

    /// Groups the route. Defaults to the first path segment.
    #[must_use]
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    /// Uses `tag` when no other tag was given, such as the controller's.
    #[doc(hidden)]
    #[must_use]
    pub fn fallback_tag(mut self, tag: Option<&str>) -> Self {
        if self.tags.is_empty()
            && let Some(tag) = tag
        {
            self.tags.push(tag.to_owned());
        }
        self
    }

    /// Marks the route as deprecated.
    #[must_use]
    pub fn deprecated(mut self) -> Self {
        self.deprecated = true;
        self
    }

    /// Leaves the route out of the document.
    #[must_use]
    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }

    /// Requires authentication. Routes behind authentication middleware are
    /// detected automatically.
    #[must_use]
    pub fn secured(mut self) -> Self {
        self.secured = Some(true);
        self
    }

    /// Accessible without authentication.
    #[must_use]
    pub fn public(mut self) -> Self {
        self.secured = Some(false);
        self
    }

    /// The status of the successful response. Defaults to `200`.
    #[must_use]
    pub fn status(mut self, status: u16) -> Self {
        self.status = Some(status);
        self
    }

    /// Documents the input read by the extractor `E`.
    #[must_use]
    pub fn input<E: DescribeInput + 'static>(mut self) -> Self {
        self.parts.push(Arc::new(E::describe));
        self
    }

    /// Documents the response type `R`.
    #[must_use]
    pub fn output<R: DescribeOutput + 'static>(mut self) -> Self {
        self.parts.push(Arc::new(R::describe));
        self
    }

    /// A JSON request body.
    #[must_use]
    pub fn request<T: ApiSchema + 'static>(self) -> Self {
        self.input::<Json<T>>()
    }

    /// Query parameters, from the fields of `T`.
    #[must_use]
    pub fn query<T: ApiSchema + 'static>(self) -> Self {
        self.input::<Query<T>>()
    }

    /// A successful JSON response with `status`.
    #[must_use]
    pub fn response<T: ApiSchema + 'static>(self, status: u16) -> Self {
        self.status(status).output::<Json<T>>()
    }

    /// An error response with the standard error body.
    #[must_use]
    pub fn error(mut self, status: u16, description: impl Into<String>) -> Self {
        let description = description.into();
        self.parts.push(Arc::new(move |operation, components| {
            let schema = crate::document::error_schema(components);
            operation.response(status, &description, Some(schema));
        }));
        self
    }

    pub(crate) fn describe(&self, components: &mut Components) -> Operation {
        let mut operation = Operation::default();
        for part in &self.parts {
            part(&mut operation, components);
        }
        operation
    }
}

impl fmt::Debug for OperationDoc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationDoc")
            .field("summary", &self.summary)
            .field("tags", &self.tags)
            .field("hidden", &self.hidden)
            .finish_non_exhaustive()
    }
}

/// Documents arguments and outputs when their type supports it, used by the code
/// that `#[routes]` generates.
///
/// Method resolution picks the implementation for `&Probe<T>` when `T` can be
/// described, and falls back to the one that does nothing otherwise.
#[doc(hidden)]
pub mod probe {
    use std::marker::PhantomData;

    use super::{DescribeInput, DescribeOutput, OperationDoc};

    pub struct Probe<T>(PhantomData<T>);

    impl<T> Probe<T> {
        #[allow(clippy::new_without_default)]
        pub fn new() -> Self {
            Self(PhantomData)
        }
    }

    pub trait DocumentedInput {
        fn add_input(&self, doc: OperationDoc) -> OperationDoc;
    }

    impl<T: DescribeInput + 'static> DocumentedInput for &Probe<T> {
        fn add_input(&self, doc: OperationDoc) -> OperationDoc {
            doc.input::<T>()
        }
    }

    pub trait UndocumentedInput {
        fn add_input(&self, doc: OperationDoc) -> OperationDoc;
    }

    impl<T> UndocumentedInput for Probe<T> {
        fn add_input(&self, doc: OperationDoc) -> OperationDoc {
            doc
        }
    }

    pub trait DocumentedOutput {
        fn add_output(&self, doc: OperationDoc) -> OperationDoc;
    }

    impl<T: DescribeOutput + 'static> DocumentedOutput for &Probe<T> {
        fn add_output(&self, doc: OperationDoc) -> OperationDoc {
            doc.output::<T>()
        }
    }

    pub trait UndocumentedOutput {
        fn add_output(&self, doc: OperationDoc) -> OperationDoc;
    }

    impl<T> UndocumentedOutput for Probe<T> {
        fn add_output(&self, doc: OperationDoc) -> OperationDoc {
            doc
        }
    }
}
