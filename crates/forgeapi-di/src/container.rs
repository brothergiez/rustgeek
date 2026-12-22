use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use crate::builder::{Registration, ServiceInfo};
use crate::{DiError, Lifetime};

pub(crate) type Instance = Arc<dyn Any + Send + Sync>;

pub(crate) struct Inner {
    pub(crate) services: HashMap<TypeId, Registration>,
    pub(crate) singletons: HashMap<TypeId, Instance>,
    pub(crate) order: Vec<TypeId>,
}

/// A validated dependency injection container.
///
/// Containers are cheap to clone and safe to share between threads. Resolve
/// singleton and transient services with [`Container::resolve`], and
/// request-scoped services through a [`Scope`].
#[derive(Clone)]
pub struct Container {
    inner: Arc<Inner>,
}

impl Container {
    /// Starts registering services.
    pub fn builder() -> crate::ContainerBuilder {
        crate::ContainerBuilder::new()
    }

    pub(crate) fn from_inner(inner: Inner) -> Self {
        Self {
            inner: Arc::new(inner),
        }
    }

    /// Resolves a singleton or transient service.
    ///
    /// Fails with [`DiError::ScopeRequired`] for request-scoped services.
    pub fn resolve<T: ?Sized + Send + Sync + 'static>(&self) -> Result<Arc<T>, DiError> {
        self.resolver().resolve::<T>()
    }

    /// Whether a service of type `T` is registered.
    pub fn contains<T: ?Sized + 'static>(&self) -> bool {
        self.inner.services.contains_key(&TypeId::of::<T>())
    }

    /// Creates a scope, typically one per request. Scoped services are created at
    /// most once per scope and dropped with it.
    pub fn scope(&self) -> Scope {
        Scope {
            inner: Arc::clone(&self.inner),
            cache: Arc::default(),
        }
    }

    /// Describes the registered services in registration order.
    pub fn services(&self) -> impl Iterator<Item = ServiceInfo<'_>> {
        self.inner
            .order
            .iter()
            .map(|id| self.inner.services[id].info())
    }

    fn resolver(&self) -> Resolver<'_> {
        Resolver {
            services: &self.inner.services,
            singletons: &self.inner.singletons,
            scope: None,
        }
    }
}

impl fmt::Debug for Container {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Container")
            .field("services", &self.inner.services.len())
            .finish_non_exhaustive()
    }
}

/// A resolution scope, typically spanning one request.
///
/// Scopes are cheap to clone; clones share the same scoped instances.
#[derive(Clone)]
pub struct Scope {
    inner: Arc<Inner>,
    cache: Arc<Mutex<HashMap<TypeId, Instance>>>,
}

impl Scope {
    /// Resolves a service of any lifetime.
    pub fn resolve<T: ?Sized + Send + Sync + 'static>(&self) -> Result<Arc<T>, DiError> {
        Resolver {
            services: &self.inner.services,
            singletons: &self.inner.singletons,
            scope: Some(&self.cache),
        }
        .resolve::<T>()
    }

    /// The container this scope belongs to.
    pub fn container(&self) -> Container {
        Container {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl fmt::Debug for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cached = self
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        f.debug_struct("Scope")
            .field("instances", &cached)
            .finish_non_exhaustive()
    }
}

/// Resolves dependencies while constructing a service.
pub struct Resolver<'a> {
    pub(crate) services: &'a HashMap<TypeId, Registration>,
    pub(crate) singletons: &'a HashMap<TypeId, Instance>,
    pub(crate) scope: Option<&'a Mutex<HashMap<TypeId, Instance>>>,
}

impl Resolver<'_> {
    /// Resolves a registered service.
    pub fn resolve<T: ?Sized + Send + Sync + 'static>(&self) -> Result<Arc<T>, DiError> {
        self.resolve_optional::<T>()?.ok_or(DiError::Missing {
            service: None,
            dependency: type_name::<T>(),
        })
    }

    /// Resolves a service, or returns `None` when it is not registered.
    pub fn resolve_optional<T: ?Sized + Send + Sync + 'static>(
        &self,
    ) -> Result<Option<Arc<T>>, DiError> {
        let id = TypeId::of::<T>();
        let Some(registration) = self.services.get(&id) else {
            return Ok(None);
        };
        let instance = match registration.lifetime {
            Lifetime::Singleton => match self.singletons.get(&id) {
                Some(instance) => Arc::clone(instance),
                None => registration.construct(self)?,
            },
            Lifetime::Transient => registration.construct(self)?,
            Lifetime::Scoped => self.scoped(id, registration)?,
        };
        instance
            .downcast_ref::<Arc<T>>()
            .cloned()
            .map(Some)
            .ok_or_else(|| DiError::Factory {
                service: registration.type_name,
                source: "registered instance has an unexpected type".into(),
            })
    }

    fn scoped(&self, id: TypeId, registration: &Registration) -> Result<Instance, DiError> {
        let scope = self.scope.ok_or(DiError::ScopeRequired {
            service: registration.type_name,
        })?;
        let cached = scope
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .cloned();
        if let Some(instance) = cached {
            return Ok(instance);
        }
        let instance = registration.construct(self)?;
        let mut cache = scope.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(Arc::clone(cache.entry(id).or_insert(instance)))
    }
}

impl fmt::Debug for Resolver<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resolver")
            .field("scoped", &self.scope.is_some())
            .finish_non_exhaustive()
    }
}
