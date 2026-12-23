use std::sync::Arc;

/// Path parameters captured by the router, in route declaration order.
///
/// Parameter names are shared with the route definition, so capturing a parameter
/// only allocates for its (percent-decoded) value.
///
/// ```
/// use rustgeek_core::PathParams;
///
/// let mut params = PathParams::new();
/// params.push("id".into(), "42".to_owned());
/// assert_eq!(params.get("id"), Some("42"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathParams {
    entries: Vec<(Arc<str>, String)>,
}

impl PathParams {
    /// Creates an empty parameter list.
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Appends a parameter.
    pub fn push(&mut self, name: Arc<str>, value: String) {
        self.entries.push((name, value));
    }

    /// Returns the value of the parameter called `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(key, _)| &**key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Iterates over `(name, value)` pairs in declaration order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &str)> {
        self.entries
            .iter()
            .map(|(key, value)| (&**key, value.as_str()))
    }

    /// Number of captured parameters.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no parameter was captured.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Removes the most recently pushed parameter.
    pub fn pop(&mut self) -> Option<(Arc<str>, String)> {
        self.entries.pop()
    }

    /// Truncates the list to `len` parameters.
    pub fn truncate(&mut self, len: usize) {
        self.entries.truncate(len);
    }
}

impl<'a> IntoIterator for &'a PathParams {
    type Item = (&'a str, &'a str);
    type IntoIter = Box<dyn Iterator<Item = (&'a str, &'a str)> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}
