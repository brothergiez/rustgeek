//! The OpenAPI document.

use std::collections::{BTreeMap, HashSet};
use std::str::FromStr;

use rustgeek_core::{Method, StatusCode};
use rustgeek_router::Constraint;
use serde_json::{Map, Value, json};

use crate::operation::{Operation, OperationDoc};
use crate::schema::{Components, ObjectSchema};

const BEARER: &str = "bearerAuth";
const API_KEY: &str = "apiKeyAuth";

/// A route to document.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct RouteDoc<'a> {
    /// The HTTP method.
    pub method: &'a Method,
    /// The route pattern, such as `/users/:id<uint>`.
    pub pattern: &'a str,
    /// The route name.
    pub name: Option<&'a str>,
    /// The route's documentation.
    pub doc: Option<&'a OperationDoc>,
    /// Whether authentication middleware protects the route.
    pub secured: bool,
}

impl<'a> RouteDoc<'a> {
    /// Describes an unnamed, undocumented and public route.
    pub fn new(method: &'a Method, pattern: &'a str) -> Self {
        Self {
            method,
            pattern,
            name: None,
            doc: None,
            secured: false,
        }
    }
}

/// The description of an API: its information and where to serve it.
///
/// ```
/// use rustgeek_openapi::{OpenApi, RouteDoc};
/// use rustgeek_core::Method;
///
/// let api = OpenApi::new("Bookstore", "1.0.0").bearer_auth();
/// let mut route = RouteDoc::new(&Method::GET, "/books/:id<uint>");
/// route.name = Some("books.show");
/// route.secured = true;
/// let document = api.generate([route]);
///
/// assert_eq!(document["openapi"], "3.1.0");
/// let operation = &document["paths"]["/books/{id}"]["get"];
/// assert_eq!(operation["operationId"], "books.show");
/// assert_eq!(operation["parameters"][0]["schema"]["type"], "integer");
/// ```
#[derive(Debug, Clone)]
pub struct OpenApi {
    title: String,
    version: String,
    description: Option<String>,
    servers: Vec<String>,
    tags: Vec<(String, String)>,
    bearer: bool,
    api_key: Option<String>,
    spec_path: String,
    docs_path: Option<String>,
}

impl OpenApi {
    /// An API with a title and version, served at `/openapi.json` and `/docs`.
    pub fn new(title: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            version: version.into(),
            description: None,
            servers: Vec::new(),
            tags: Vec::new(),
            bearer: false,
            api_key: None,
            spec_path: "/openapi.json".to_owned(),
            docs_path: Some("/docs".to_owned()),
        }
    }

    /// Describes the API, in Markdown.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Adds a base URL of the API.
    #[must_use]
    pub fn server(mut self, url: impl Into<String>) -> Self {
        self.servers.push(url.into());
        self
    }

    /// Describes a tag.
    #[must_use]
    pub fn tag(mut self, name: impl Into<String>, description: impl Into<String>) -> Self {
        self.tags.push((name.into(), description.into()));
        self
    }

    /// Declares JWT bearer authentication.
    #[must_use]
    pub fn bearer_auth(mut self) -> Self {
        self.bearer = true;
        self
    }

    /// Declares authentication by an API key in `header`, such as `x-api-key`.
    #[must_use]
    pub fn api_key(mut self, header: impl Into<String>) -> Self {
        self.api_key = Some(header.into());
        self
    }

    /// Serves the document at another path.
    #[must_use]
    pub fn spec_path(mut self, path: impl Into<String>) -> Self {
        self.spec_path = path.into();
        self
    }

    /// Serves the documentation page at another path.
    #[must_use]
    pub fn docs_path(mut self, path: impl Into<String>) -> Self {
        self.docs_path = Some(path.into());
        self
    }

    /// Serves the document without a documentation page.
    #[must_use]
    pub fn without_docs(mut self) -> Self {
        self.docs_path = None;
        self
    }

    /// The path of the document.
    pub fn get_spec_path(&self) -> &str {
        &self.spec_path
    }

    /// The path of the documentation page, if any.
    pub fn get_docs_path(&self) -> Option<&str> {
        self.docs_path.as_deref()
    }

    /// The title of the API.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The servers of the API.
    pub fn servers(&self) -> &[String] {
        &self.servers
    }

    /// Builds the OpenAPI 3.1 document describing `routes`.
    pub fn generate<'a>(&self, routes: impl IntoIterator<Item = RouteDoc<'a>>) -> Value {
        let mut components = Components::new();
        let mut paths: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
        let mut ids = HashSet::new();
        let mut secured_any = false;

        for route in routes {
            if route.doc.is_some_and(|doc| doc.hidden) {
                continue;
            }
            let (path, parameters) = template(route.pattern);
            let method = route.method.as_str().to_ascii_lowercase();
            let item = paths.entry(path).or_default();
            if item.contains_key(&method) {
                continue;
            }
            let secured = route
                .doc
                .and_then(|doc| doc.secured)
                .unwrap_or(route.secured);
            secured_any |= secured;
            let operation = self.operation(&route, parameters, secured, &mut components, &mut ids);
            item.insert(method, operation);
        }

        let mut info = json!({ "title": self.title, "version": self.version });
        if let Some(description) = &self.description {
            info["description"] = description.as_str().into();
        }
        let mut document = json!({ "openapi": "3.1.0", "info": info, "paths": paths });
        if !self.servers.is_empty() {
            document["servers"] = self
                .servers
                .iter()
                .map(|url| json!({ "url": url }))
                .collect();
        }
        if !self.tags.is_empty() {
            document["tags"] = self
                .tags
                .iter()
                .map(|(name, description)| json!({ "name": name, "description": description }))
                .collect();
        }

        let mut schemes = Map::new();
        if self.bearer || (secured_any && self.api_key.is_none()) {
            schemes.insert(
                BEARER.to_owned(),
                json!({ "type": "http", "scheme": "bearer", "bearerFormat": "JWT" }),
            );
        }
        if let Some(header) = &self.api_key {
            schemes.insert(
                API_KEY.to_owned(),
                json!({ "type": "apiKey", "in": "header", "name": header }),
            );
        }
        let mut all = json!({});
        if !components.schemas().is_empty() {
            all["schemas"] = json!(components.schemas());
        }
        if !schemes.is_empty() {
            all["securitySchemes"] = Value::Object(schemes);
        }
        if all.as_object().is_some_and(|all| !all.is_empty()) {
            document["components"] = all;
        }
        document
    }

    fn operation(
        &self,
        route: &RouteDoc<'_>,
        parameters: Vec<(String, Value)>,
        secured: bool,
        components: &mut Components,
        ids: &mut HashSet<String>,
    ) -> Value {
        let empty = OperationDoc::new();
        let doc = route.doc.unwrap_or(&empty);
        let mut described = doc.describe(components);

        let base = doc
            .operation_id
            .clone()
            .or_else(|| route.name.map(str::to_owned))
            .unwrap_or_else(|| generated_id(route.method, route.pattern));
        let mut id = base.clone();
        let mut suffix = 1;
        while !ids.insert(id.clone()) {
            suffix += 1;
            id = format!("{base}{suffix}");
        }

        let mut operation = json!({ "operationId": id });
        if let Some(summary) = &doc.summary {
            operation["summary"] = summary.as_str().into();
        }
        if let Some(description) = &doc.description {
            operation["description"] = description.as_str().into();
        }
        let tags = if doc.tags.is_empty() {
            default_tag(route.pattern).into_iter().collect()
        } else {
            doc.tags.clone()
        };
        if !tags.is_empty() {
            operation["tags"] = json!(tags);
        }
        if doc.deprecated {
            operation["deprecated"] = true.into();
        }

        let parameters = path_parameters(parameters, &mut described);
        if !parameters.is_empty() {
            operation["parameters"] = Value::Array(parameters);
        }
        if let Some(body) = described.request_body.take() {
            operation["requestBody"] = body;
        }
        operation["responses"] = responses(doc, described, secured, components);

        if secured {
            let mut requirements = Vec::new();
            if self.bearer || self.api_key.is_none() {
                requirements.push(json!({ BEARER: [] }));
            }
            if self.api_key.is_some() {
                requirements.push(json!({ API_KEY: [] }));
            }
            operation["security"] = Value::Array(requirements);
        }
        operation
    }
}

fn path_parameters(parameters: Vec<(String, Value)>, operation: &mut Operation) -> Vec<Value> {
    let single = parameters.len() == 1;
    let mut all: Vec<Value> = parameters
        .into_iter()
        .map(|(name, mut schema)| {
            // The handler's type is more precise than an unconstrained segment.
            let typed = operation
                .path_properties
                .get(&name)
                .or_else(|| operation.path_scalar.as_ref().filter(|_| single));
            if schema == json!({ "type": "string" })
                && let Some(typed) = typed
            {
                schema = typed.clone();
            }
            json!({ "name": name, "in": "path", "required": true, "schema": schema })
        })
        .collect();
    all.append(&mut operation.query);
    all
}

fn responses(
    doc: &OperationDoc,
    described: Operation,
    secured: bool,
    components: &mut Components,
) -> Value {
    let mut responses: BTreeMap<u16, Value> = BTreeMap::new();

    let status = doc.status.unwrap_or(200);
    let mut success = json!({ "description": reason(status) });
    if let Some((content_type, schema)) = described.content
        && status != 204
    {
        success["content"] = json!({ content_type: { "schema": schema } });
    }
    responses.insert(status, success);
    responses.extend(described.responses);

    let mut error = |status: u16, description: &str| {
        responses.entry(status).or_insert_with(|| {
            json!({
                "description": description,
                "content": { "application/json": { "schema": error_schema(components) } },
            })
        });
    };
    if described.validates {
        error(422, "Request validation failed");
    }
    if secured {
        error(401, "Missing or invalid credentials");
        error(403, "Insufficient permissions");
    }

    Value::Object(
        responses
            .into_iter()
            .map(|(status, response)| (status.to_string(), response))
            .collect(),
    )
}

/// The body of every RustGeek error.
pub(crate) fn error_schema(components: &mut Components) -> Value {
    struct ApiError;
    components.define::<ApiError>(|_| {
        let mut error = ObjectSchema::new();
        error
            .property("status", json!({ "type": "integer" }), true)
            .property("code", json!({ "type": "string" }), true)
            .property("message", json!({ "type": "string" }), true)
            .property(
                "errors",
                json!({ "type": "object", "description": "Messages by field" }),
                false,
            );
        error.build()
    })
}

fn reason(status: u16) -> &'static str {
    StatusCode::from_u16(status)
        .ok()
        .and_then(|status| status.canonical_reason())
        .unwrap_or("Response")
}

/// Converts `/users/:id<uint>` into `/users/{id}` and the parameter schemas.
fn template(pattern: &str) -> (String, Vec<(String, Value)>) {
    let mut path = String::new();
    let mut parameters = Vec::new();
    for segment in pattern.split('/').filter(|segment| !segment.is_empty()) {
        path.push('/');
        let (name, constraint) = if let Some(rest) = segment.strip_prefix(':') {
            match rest.split_once('<') {
                Some((name, constraint)) => {
                    let constraint = Constraint::from_str(constraint.trim_end_matches('>'));
                    (name, constraint.unwrap_or(Constraint::Any))
                }
                None => (rest, Constraint::Any),
            }
        } else if let Some(name) = segment.strip_prefix('*') {
            (
                if name.is_empty() { "wildcard" } else { name },
                Constraint::Any,
            )
        } else {
            path.push_str(segment);
            continue;
        };
        path.push('{');
        path.push_str(name);
        path.push('}');
        parameters.push((name.to_owned(), constraint_schema(constraint)));
    }
    if path.is_empty() {
        path.push('/');
    }
    (path, parameters)
}

fn constraint_schema(constraint: Constraint) -> Value {
    match constraint {
        Constraint::Any => json!({ "type": "string" }),
        Constraint::Int => json!({ "type": "integer", "format": "int64" }),
        Constraint::Uint => json!({ "type": "integer", "format": "int64", "minimum": 0 }),
        Constraint::Alpha => json!({ "type": "string", "pattern": "^[A-Za-z]+$" }),
        Constraint::Alnum => json!({ "type": "string", "pattern": "^[A-Za-z0-9]+$" }),
        Constraint::Slug => json!({ "type": "string", "pattern": "^[a-z0-9-]+$" }),
        Constraint::Uuid => json!({ "type": "string", "format": "uuid" }),
        _ => json!({ "type": "string" }),
    }
}

/// The first static segment that is not an `api` or version prefix.
fn default_tag(pattern: &str) -> Option<String> {
    pattern
        .split('/')
        .find(|segment| {
            let version = segment
                .strip_prefix('v')
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()));
            !segment.is_empty() && !segment.starts_with([':', '*']) && *segment != "api" && !version
        })
        .map(str::to_owned)
}

/// `GET /books/:id` becomes `getBooksById`.
fn generated_id(method: &Method, pattern: &str) -> String {
    let mut id = method.as_str().to_ascii_lowercase();
    for segment in pattern.split('/').filter(|segment| !segment.is_empty()) {
        let name = segment.trim_start_matches([':', '*']);
        if name.len() != segment.len() {
            id.push_str("By");
        }
        let name = name.split('<').next().unwrap_or_default();
        for word in name.split(|c: char| !c.is_ascii_alphanumeric()) {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                id.push(first.to_ascii_uppercase());
                id.push_str(chars.as_str());
            }
        }
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_patterns() {
        assert_eq!(template("/").0, "/");
        let (path, parameters) = template("/files/:owner/*path");
        assert_eq!(path, "/files/{owner}/{path}");
        assert_eq!(parameters.len(), 2);
    }

    #[test]
    fn names_operations_and_tags() {
        assert_eq!(
            generated_id(&Method::GET, "/api/v1/book-lists/:id<uint>"),
            "getApiV1BookListsById"
        );
        assert_eq!(default_tag("/api/v1/books/:id"), Some("books".to_owned()));
        assert_eq!(default_tag("/:id"), None);
    }
}
