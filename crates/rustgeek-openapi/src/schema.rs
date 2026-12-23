//! JSON Schema generation from Rust types.

use std::any::type_name;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use serde_json::{Map, Value, json};

/// The prefix of references to component schemas.
const REFERENCE: &str = "#/components/schemas/";

/// A type with a JSON Schema.
///
/// Derive it with `#[derive(ApiSchema)]` from the `rustgeek` facade, or implement
/// it by hand:
///
/// ```
/// use rustgeek_openapi::{ApiSchema, Components};
/// use serde_json::{Value, json};
///
/// struct Slug(String);
///
/// impl ApiSchema for Slug {
///     fn schema(_: &mut Components) -> Value {
///         json!({ "type": "string", "pattern": "^[a-z-]+$" })
///     }
/// }
/// ```
pub trait ApiSchema {
    /// The schema of the type. Named types register themselves with
    /// [`Components::define`] and return a reference.
    fn schema(components: &mut Components) -> Value;

    /// Whether a property of this type must be present.
    fn is_required() -> bool {
        true
    }
}

/// The named schemas of a document.
#[derive(Debug, Default)]
pub struct Components {
    schemas: BTreeMap<String, Value>,
    names: HashMap<&'static str, String>,
}

impl Components {
    /// An empty set of components.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the schema of `T` once, under a name derived from the type, and
    /// returns a reference to it. Recursive types are supported.
    pub fn define<T: ?Sized>(&mut self, build: impl FnOnce(&mut Self) -> Value) -> Value {
        let key = type_name::<T>();
        if let Some(name) = self.names.get(key) {
            return reference(name);
        }
        let name = self.unused_name(&short_name(key));
        self.names.insert(key, name.clone());
        // Reserved before building, so that recursion finds the name.
        self.schemas.insert(name.clone(), Value::Null);
        let schema = build(self);
        self.schemas.insert(name.clone(), schema);
        reference(&name)
    }

    /// Follows `schema` when it is a reference to a component.
    pub fn resolve<'a>(&'a self, schema: &'a Value) -> &'a Value {
        schema
            .get("$ref")
            .and_then(Value::as_str)
            .and_then(|reference| reference.strip_prefix(REFERENCE))
            .and_then(|name| self.schemas.get(name))
            .unwrap_or(schema)
    }

    /// The registered schemas by name.
    pub fn schemas(&self) -> &BTreeMap<String, Value> {
        &self.schemas
    }

    fn unused_name(&self, base: &str) -> String {
        if !self.schemas.contains_key(base) {
            return base.to_owned();
        }
        (2..)
            .map(|suffix| format!("{base}{suffix}"))
            .find(|name| !self.schemas.contains_key(name))
            .expect("an unused suffix")
    }
}

fn reference(name: &str) -> Value {
    json!({ "$ref": format!("{REFERENCE}{name}") })
}

/// `app::models::Page<app::User>` becomes `Page_User`.
fn short_name(type_name: &str) -> String {
    type_name
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
        .filter_map(|path| path.rsplit("::").next())
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

/// Allows `null` in addition to what `schema` accepts.
fn nullable(mut schema: Value) -> Value {
    match schema.get("type").cloned() {
        Some(Value::String(kind)) => {
            schema["type"] = json!([kind, "null"]);
            if let Some(Value::Array(values)) = schema.get_mut("enum") {
                values.push(Value::Null);
            }
            schema
        }
        Some(_) => schema,
        // Anything already accepts `null`.
        None if schema.as_object().is_some_and(Map::is_empty) => schema,
        None => json!({ "anyOf": [schema, { "type": "null" }] }),
    }
}

macro_rules! primitive {
    ($schema:tt => $($ty:ty),+) => {$(
        impl ApiSchema for $ty {
            fn schema(_: &mut Components) -> Value {
                json!($schema)
            }
        }
    )+};
}

primitive!({ "type": "boolean" } => bool);
primitive!({ "type": "string" } => str, String);
primitive!({ "type": "string", "minLength": 1, "maxLength": 1 } => char);
primitive!({ "type": "integer", "format": "int32" } => i8, i16, i32);
primitive!({ "type": "integer", "format": "int64" } => i64, i128, isize);
primitive!({ "type": "integer", "format": "int32", "minimum": 0 } => u8, u16, u32);
primitive!({ "type": "integer", "format": "int64", "minimum": 0 } => u64, u128, usize);
primitive!({ "type": "number", "format": "float" } => f32);
primitive!({ "type": "number", "format": "double" } => f64);
primitive!({ "type": "null" } => ());
primitive!({} => Value);
primitive!({ "type": "string", "format": "ipv4" } => Ipv4Addr);
primitive!({ "type": "string", "format": "ipv6" } => Ipv6Addr);
primitive!({ "type": "string" } => IpAddr, SocketAddr);

impl<T: ApiSchema + ?Sized> ApiSchema for &T {
    fn schema(components: &mut Components) -> Value {
        T::schema(components)
    }

    fn is_required() -> bool {
        T::is_required()
    }
}

impl<T: ApiSchema + ?Sized> ApiSchema for Box<T> {
    fn schema(components: &mut Components) -> Value {
        T::schema(components)
    }

    fn is_required() -> bool {
        T::is_required()
    }
}

impl<T: ApiSchema + ?Sized> ApiSchema for Arc<T> {
    fn schema(components: &mut Components) -> Value {
        T::schema(components)
    }

    fn is_required() -> bool {
        T::is_required()
    }
}

impl<T: ApiSchema> ApiSchema for Option<T> {
    fn schema(components: &mut Components) -> Value {
        nullable(T::schema(components))
    }

    fn is_required() -> bool {
        false
    }
}

macro_rules! sequence {
    ($($ty:ident),+) => {$(
        impl<T: ApiSchema> ApiSchema for $ty<T> {
            fn schema(components: &mut Components) -> Value {
                json!({ "type": "array", "items": T::schema(components) })
            }
        }
    )+};
}

sequence!(Vec, VecDeque);

impl<T: ApiSchema> ApiSchema for [T] {
    fn schema(components: &mut Components) -> Value {
        Vec::<T>::schema(components)
    }
}

impl<T: ApiSchema, const N: usize> ApiSchema for [T; N] {
    fn schema(components: &mut Components) -> Value {
        json!({
            "type": "array",
            "items": T::schema(components),
            "minItems": N,
            "maxItems": N,
        })
    }
}

macro_rules! set {
    ($($ty:ident),+) => {$(
        impl<T: ApiSchema, S> ApiSchema for $ty<T, S> {
            fn schema(components: &mut Components) -> Value {
                json!({ "type": "array", "items": T::schema(components), "uniqueItems": true })
            }
        }
    )+};
}

set!(HashSet);

impl<T: ApiSchema> ApiSchema for BTreeSet<T> {
    fn schema(components: &mut Components) -> Value {
        json!({ "type": "array", "items": T::schema(components), "uniqueItems": true })
    }
}

impl<K: AsRef<str>, V: ApiSchema, S> ApiSchema for HashMap<K, V, S> {
    fn schema(components: &mut Components) -> Value {
        json!({ "type": "object", "additionalProperties": V::schema(components) })
    }
}

impl<K: AsRef<str>, V: ApiSchema> ApiSchema for BTreeMap<K, V> {
    fn schema(components: &mut Components) -> Value {
        json!({ "type": "object", "additionalProperties": V::schema(components) })
    }
}

/// Builds the schema of an object, as `#[derive(ApiSchema)]` does.
#[derive(Debug, Default)]
pub struct ObjectSchema {
    properties: Map<String, Value>,
    required: Vec<Value>,
    flattened: Vec<Value>,
    description: Option<String>,
}

impl ObjectSchema {
    /// An object without properties.
    pub fn new() -> Self {
        Self::default()
    }

    /// Describes the object.
    pub fn description(&mut self, description: &str) -> &mut Self {
        self.description = Some(description.to_owned());
        self
    }

    /// Adds a property.
    pub fn property(&mut self, name: &str, schema: Value, required: bool) -> &mut Self {
        if required {
            self.required.push(name.into());
        }
        self.properties.insert(name.to_owned(), schema);
        self
    }

    /// Merges the properties of another object, as `#[serde(flatten)]` does.
    pub fn flatten(&mut self, schema: Value) -> &mut Self {
        self.flattened.push(schema);
        self
    }

    /// The finished schema.
    pub fn build(self) -> Value {
        let mut object = json!({ "type": "object", "properties": self.properties });
        if !self.required.is_empty() {
            object["required"] = Value::Array(self.required);
        }
        let mut schema = if self.flattened.is_empty() {
            object
        } else {
            let mut all = self.flattened;
            all.push(object);
            json!({ "allOf": all })
        };
        if let Some(description) = self.description {
            schema["description"] = description.into();
        }
        schema
    }
}

/// Adds validation keywords to a schema, matching the schema's type.
#[doc(hidden)]
pub mod constraint {
    use serde_json::{Value, json};

    fn is(schema: &Value, kind: &str) -> bool {
        match schema.get("type") {
            Some(Value::String(value)) => value == kind,
            Some(Value::Array(values)) => values.iter().any(|value| value == kind),
            _ => false,
        }
    }

    /// The value must be present: `null` is not allowed, and strings, arrays
    /// and objects must not be empty.
    pub fn required(schema: &mut Value) {
        if let Some(Value::Array(types)) = schema.get_mut("type") {
            types.retain(|kind| kind != "null");
            if let [kind] = types.as_slice() {
                schema["type"] = kind.clone();
            }
        }
        if let Some(Value::Array(values)) = schema.get_mut("enum") {
            values.retain(|value| !value.is_null());
        }
        length(schema, Some(1), None);
    }

    /// `minLength`, `minItems` or `minProperties`, and their maximums.
    pub fn length(schema: &mut Value, min: Option<u64>, max: Option<u64>) {
        let unit = if is(schema, "string") {
            "Length"
        } else if is(schema, "array") {
            "Items"
        } else if is(schema, "object") {
            "Properties"
        } else {
            return;
        };
        if let Some(min) = min {
            schema[format!("min{unit}")] = json!(min);
        }
        if let Some(max) = max {
            schema[format!("max{unit}")] = json!(max);
        }
    }

    /// `minimum` and `maximum` of numbers.
    pub fn range(schema: &mut Value, min: Option<Value>, max: Option<Value>) {
        if !(is(schema, "integer") || is(schema, "number")) {
            return;
        }
        if let Some(min) = min {
            schema["minimum"] = min;
        }
        if let Some(max) = max {
            schema["maximum"] = max;
        }
    }

    /// The `format` of a string, such as `email`.
    pub fn format(schema: &mut Value, format: &str) {
        if is(schema, "string") {
            schema["format"] = format.into();
        }
    }

    /// The allowed values of a string.
    pub fn one_of(schema: &mut Value, allowed: &[&str]) {
        if !is(schema, "string") {
            return;
        }
        let mut values: Vec<Value> = allowed.iter().map(|value| json!(value)).collect();
        if is(schema, "null") {
            values.push(Value::Null);
        }
        schema["enum"] = Value::Array(values);
    }

    /// The schema of the items of an array.
    pub fn items(schema: &mut Value) -> Option<&mut Value> {
        schema.get_mut("items")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Node;

    impl ApiSchema for Node {
        fn schema(components: &mut Components) -> Value {
            components.define::<Self>(|components| {
                let mut object = ObjectSchema::new();
                object.property("children", <Vec<Node>>::schema(components), true);
                object.property("name", <Option<String>>::schema(components), false);
                object.build()
            })
        }
    }

    #[test]
    fn defines_recursive_types_once() {
        let mut components = Components::new();
        let schema = <Option<Node>>::schema(&mut components);
        assert_eq!(
            schema,
            json!({ "anyOf": [{ "$ref": "#/components/schemas/Node" }, { "type": "null" }] })
        );
        assert_eq!(
            components.schemas()["Node"],
            json!({
                "type": "object",
                "properties": {
                    "children": { "type": "array", "items": { "$ref": "#/components/schemas/Node" } },
                    "name": { "type": ["string", "null"] },
                },
                "required": ["children"],
            })
        );
    }

    #[test]
    fn shortens_type_names() {
        assert_eq!(short_name("app::models::User"), "User");
        assert_eq!(
            short_name("app::Page<alloc::vec::Vec<app::User>>"),
            "Page_Vec_User"
        );
    }

    #[test]
    fn constrains_by_type() {
        let mut schema = json!({ "type": ["string", "null"] });
        constraint::length(&mut schema, Some(1), Some(3));
        constraint::range(&mut schema, Some(json!(1)), None);
        constraint::one_of(&mut schema, &["a"]);
        assert_eq!(
            schema,
            json!({ "type": ["string", "null"], "minLength": 1, "maxLength": 3, "enum": ["a", null] })
        );
        constraint::required(&mut schema);
        assert_eq!(
            schema,
            json!({ "type": "string", "minLength": 1, "maxLength": 3, "enum": ["a"] })
        );
    }
}
