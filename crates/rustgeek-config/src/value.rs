use serde_json::{Map, Value};

/// Appends `key` to a dotted path.
pub(crate) fn join_key(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

/// Splits a dotted key into its segments; the empty key addresses the root.
pub(crate) fn segments(key: &str) -> impl Iterator<Item = &str> {
    key.split('.').filter(|segment| !segment.is_empty())
}

/// Looks up a dotted key. Numeric segments index into arrays.
pub(crate) fn lookup<'v>(root: &'v Value, key: &str) -> Option<&'v Value> {
    segments(key).try_fold(root, |current, segment| match current {
        Value::Object(map) => map.get(segment),
        Value::Array(items) => segment.parse::<usize>().ok().and_then(|i| items.get(i)),
        _ => None,
    })
}

/// Sets a value at a dotted path, creating intermediate tables and replacing
/// non-table values along the way.
pub(crate) fn insert<'k>(root: &mut Value, path: impl IntoIterator<Item = &'k str>, value: Value) {
    let mut current = root;
    for segment in path {
        if !current.is_object() {
            *current = Value::Object(Map::new());
        }
        current = match current {
            Value::Object(map) => map.entry(segment.to_owned()).or_insert(Value::Null),
            _ => unreachable!("value was just replaced with a table"),
        };
    }
    *current = value;
}

/// Deep-merges `overlay` into `base`. Tables merge key by key; any other value
/// in `overlay`, including arrays, replaces the value in `base`.
pub(crate) fn merge(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(base), Value::Object(overlay)) => {
            for (key, value) in overlay {
                match base.get_mut(&key) {
                    Some(existing) => merge(existing, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (base, overlay) => *base = overlay,
    }
}

/// Collects the dotted keys of every leaf value.
pub(crate) fn leaf_keys(value: &Value, path: &str, keys: &mut Vec<String>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, child) in map {
                leaf_keys(child, &join_key(path, key), keys);
            }
        }
        _ if path.is_empty() => {}
        _ => keys.push(path.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn looks_up_nested_keys() {
        let root = json!({ "server": { "port": 3000 }, "hosts": ["a", "b"] });
        assert_eq!(lookup(&root, "server.port"), Some(&json!(3000)));
        assert_eq!(lookup(&root, "hosts.1"), Some(&json!("b")));
        assert_eq!(lookup(&root, ""), Some(&root));
        assert_eq!(lookup(&root, "server.host"), None);
    }

    #[test]
    fn inserts_and_replaces_scalars() {
        let mut root = json!({ "server": "oops" });
        insert(&mut root, segments("server.port"), json!(8080));
        insert(&mut root, segments("logging.level"), json!("debug"));
        assert_eq!(
            root,
            json!({ "server": { "port": 8080 }, "logging": { "level": "debug" } })
        );
    }

    #[test]
    fn merges_tables_deeply() {
        let mut base = json!({ "server": { "host": "127.0.0.1", "port": 3000 }, "tags": [1, 2] });
        merge(
            &mut base,
            json!({ "server": { "port": 8080 }, "tags": [3] }),
        );
        assert_eq!(
            base,
            json!({ "server": { "host": "127.0.0.1", "port": 8080 }, "tags": [3] })
        );
    }

    #[test]
    fn lists_leaf_keys() {
        let mut keys = Vec::new();
        leaf_keys(
            &json!({ "a": { "b": 1, "c": {} }, "d": [1] }),
            "",
            &mut keys,
        );
        assert_eq!(keys, ["a.b", "a.c", "d"]);
    }
}
