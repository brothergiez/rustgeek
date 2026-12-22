use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// Typed application state shared by every request.
///
/// State is populated while the application is being configured and becomes
/// read-only once the application starts serving: the kernel wraps it in an `Arc`
/// and hands out shared references. Values are keyed by their type, so each type
/// can be registered at most once.
///
/// ```
/// use forgeapi_core::AppState;
///
/// struct Config { name: &'static str }
///
/// let mut state = AppState::new();
/// state.insert(Config { name: "forge" });
///
/// assert_eq!(state.get::<Config>().unwrap().name, "forge");
/// ```
#[derive(Clone, Default)]
pub struct AppState {
    values: HashMap<TypeId, Entry>,
}

#[derive(Clone)]
struct Entry {
    value: Arc<dyn Any + Send + Sync>,
    type_name: &'static str,
}

impl AppState {
    /// Creates empty state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a value, returning the previously registered value of the same type.
    pub fn insert<T: Send + Sync + 'static>(&mut self, value: T) -> Option<Arc<T>> {
        self.insert_arc(Arc::new(value))
    }

    /// Registers an already shared value.
    pub fn insert_arc<T: Send + Sync + 'static>(&mut self, value: Arc<T>) -> Option<Arc<T>> {
        let entry = Entry {
            value,
            type_name: type_name::<T>(),
        };
        self.values
            .insert(TypeId::of::<T>(), entry)
            .and_then(|old| old.value.downcast::<T>().ok())
    }

    /// Returns a shared handle to the value of type `T`.
    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.values
            .get(&TypeId::of::<T>())
            .and_then(|entry| entry.value.clone().downcast::<T>().ok())
    }

    /// Returns a reference to the value of type `T`.
    pub fn get_ref<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.values
            .get(&TypeId::of::<T>())
            .and_then(|entry| entry.value.downcast_ref::<T>())
    }

    /// Returns `true` when a value of type `T` is registered.
    pub fn contains<T: 'static>(&self) -> bool {
        self.values.contains_key(&TypeId::of::<T>())
    }

    /// Number of registered values.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Returns `true` when no value is registered.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

impl fmt::Debug for AppState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set()
            .entries(self.values.values().map(|entry| entry.type_name))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    struct Counter(u32);

    #[test]
    fn stores_values_by_type() {
        let mut state = AppState::new();
        assert!(state.insert(Counter(1)).is_none());
        assert_eq!(state.insert(Counter(2)).as_deref(), Some(&Counter(1)));
        assert_eq!(state.get_ref::<Counter>(), Some(&Counter(2)));
        assert!(state.get::<String>().is_none());
        assert_eq!(state.len(), 1);
    }
}
