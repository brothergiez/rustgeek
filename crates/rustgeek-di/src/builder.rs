use std::any::{TypeId, type_name};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use rustgeek_error::BoxError;

use crate::container::{Inner, Instance};
use crate::{Container, Dependencies, DependencyInfo, DiError, Injectable, Lifetime, Resolver};

type Factory = Arc<dyn Fn(&Resolver<'_>) -> Result<Instance, DiError> + Send + Sync>;

pub(crate) struct Registration {
    pub(crate) type_name: &'static str,
    pub(crate) lifetime: Lifetime,
    pub(crate) dependencies: Vec<DependencyInfo>,
    factory: Factory,
}

impl Registration {
    pub(crate) fn construct(&self, resolver: &Resolver<'_>) -> Result<Instance, DiError> {
        (self.factory)(resolver)
    }

    pub(crate) fn info(&self) -> ServiceInfo<'_> {
        ServiceInfo {
            type_name: self.type_name,
            lifetime: self.lifetime,
            dependencies: &self.dependencies,
        }
    }
}

/// Describes a registered service.
#[derive(Debug, Clone, Copy)]
pub struct ServiceInfo<'a> {
    type_name: &'static str,
    lifetime: Lifetime,
    dependencies: &'a [DependencyInfo],
}

impl ServiceInfo<'_> {
    /// The service type.
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    /// The service lifetime.
    pub fn lifetime(&self) -> Lifetime {
        self.lifetime
    }

    /// The service's dependencies.
    pub fn dependencies(&self) -> &[DependencyInfo] {
        self.dependencies
    }
}

/// Registers services and builds a validated [`Container`].
///
/// A factory declares its dependencies through its argument: `()`, a single
/// `Arc<T>`, an `Option<Arc<T>>` for optional dependencies, or a tuple of them.
/// Factories return an `Arc<T>`, so a service can be registered under a trait
/// object type:
///
/// ```
/// use std::sync::Arc;
/// use rustgeek_di::Container;
///
/// trait UserRepository: Send + Sync {
///     fn count(&self) -> usize;
/// }
///
/// struct InMemoryUsers;
///
/// impl UserRepository for InMemoryUsers {
///     fn count(&self) -> usize {
///         42
///     }
/// }
///
/// struct UserService {
///     users: Arc<dyn UserRepository>,
/// }
///
/// let mut builder = Container::builder();
/// builder
///     .singleton(|()| Arc::new(InMemoryUsers) as Arc<dyn UserRepository>)
///     .singleton(|users: Arc<dyn UserRepository>| Arc::new(UserService { users }));
/// let container = builder.build()?;
///
/// let service = container.resolve::<UserService>()?;
/// assert_eq!(service.users.count(), 42);
/// # Ok::<(), rustgeek_di::DiError>(())
/// ```
///
/// Registering a type again replaces the previous registration, which lets tests
/// override services.
#[derive(Default)]
pub struct ContainerBuilder {
    services: HashMap<TypeId, Registration>,
    order: Vec<TypeId>,
    registering: Vec<TypeId>,
}

impl ContainerBuilder {
    /// Creates an empty builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a service created once, when the container is built.
    pub fn singleton<T, D, F>(&mut self, factory: F) -> &mut Self
    where
        T: ?Sized + Send + Sync + 'static,
        D: Dependencies,
        F: Fn(D) -> Arc<T> + Send + Sync + 'static,
    {
        self.register(Lifetime::Singleton, move |deps| Ok(factory(deps)))
    }

    /// Registers a service created every time it is resolved.
    pub fn transient<T, D, F>(&mut self, factory: F) -> &mut Self
    where
        T: ?Sized + Send + Sync + 'static,
        D: Dependencies,
        F: Fn(D) -> Arc<T> + Send + Sync + 'static,
    {
        self.register(Lifetime::Transient, move |deps| Ok(factory(deps)))
    }

    /// Registers a service created once per scope, such as a request.
    pub fn scoped<T, D, F>(&mut self, factory: F) -> &mut Self
    where
        T: ?Sized + Send + Sync + 'static,
        D: Dependencies,
        F: Fn(D) -> Arc<T> + Send + Sync + 'static,
    {
        self.register(Lifetime::Scoped, move |deps| Ok(factory(deps)))
    }

    /// Registers a service with a fallible factory.
    pub fn try_register<T, D, F, E>(&mut self, lifetime: Lifetime, factory: F) -> &mut Self
    where
        T: ?Sized + Send + Sync + 'static,
        D: Dependencies,
        F: Fn(D) -> Result<Arc<T>, E> + Send + Sync + 'static,
        E: Into<BoxError>,
    {
        self.register(lifetime, move |deps| factory(deps).map_err(Into::into))
    }

    /// Registers an existing value as a singleton.
    pub fn instance<T: Send + Sync + 'static>(&mut self, value: T) -> &mut Self {
        self.instance_arc(Arc::new(value))
    }

    /// Registers an existing shared value, possibly a trait object, as a singleton.
    pub fn instance_arc<T: ?Sized + Send + Sync + 'static>(&mut self, value: Arc<T>) -> &mut Self {
        self.singleton(move |()| Arc::clone(&value))
    }

    /// Registers a type that knows how to construct itself.
    pub fn add<T: Injectable>(&mut self, lifetime: Lifetime) -> &mut Self {
        self.register(lifetime, |deps| Ok(Arc::new(T::inject(deps))))
    }

    /// Whether a service of type `T` is registered.
    pub fn contains<T: ?Sized + 'static>(&self) -> bool {
        self.services.contains_key(&TypeId::of::<T>())
    }

    /// Starts registering `T` when it is missing and not already being registered.
    ///
    /// Used by the derive macros. Returns `false` when `T` should be left alone.
    #[doc(hidden)]
    pub fn begin_injectable<T: Injectable>(&mut self) -> bool {
        let id = TypeId::of::<T>();
        if self.services.contains_key(&id) || self.registering.contains(&id) {
            return false;
        }
        self.registering.push(id);
        true
    }

    /// Finishes [`begin_injectable`](Self::begin_injectable) by registering `T`
    /// as a singleton.
    #[doc(hidden)]
    pub fn finish_injectable<T: Injectable>(&mut self) {
        let id = TypeId::of::<T>();
        self.registering.retain(|registered| *registered != id);
        self.add::<T>(Lifetime::Singleton);
    }

    fn register<T, D, F>(&mut self, lifetime: Lifetime, factory: F) -> &mut Self
    where
        T: ?Sized + Send + Sync + 'static,
        D: Dependencies,
        F: Fn(D) -> Result<Arc<T>, BoxError> + Send + Sync + 'static,
    {
        let service = type_name::<T>();
        let mut dependencies = Vec::new();
        D::describe(&mut dependencies);
        let factory: Factory = Arc::new(move |resolver: &Resolver<'_>| {
            let deps = D::resolve(resolver).map_err(|error| match error {
                DiError::Missing {
                    service: None,
                    dependency,
                } => DiError::Missing {
                    service: Some(service),
                    dependency,
                },
                other => other,
            })?;
            let instance = factory(deps).map_err(|source| DiError::Factory { service, source })?;
            Ok(Arc::new(instance) as Instance)
        });

        let id = TypeId::of::<T>();
        if !self.services.contains_key(&id) {
            self.order.push(id);
        }
        self.services.insert(
            id,
            Registration {
                type_name: service,
                lifetime,
                dependencies,
                factory,
            },
        );
        self
    }

    /// Validates the dependency graph and constructs the singletons.
    ///
    /// Fails when a dependency is not registered, when services depend on each
    /// other in a cycle, when a singleton depends on a request-scoped service, or
    /// when a singleton factory fails. Singletons are constructed in dependency
    /// order, so construction problems surface at startup.
    pub fn build(self) -> Result<Container, DiError> {
        let order = Graph::new(&self.services).validate(&self.order)?;

        let mut singletons = HashMap::new();
        for id in order {
            let registration = &self.services[&id];
            if registration.lifetime != Lifetime::Singleton {
                continue;
            }
            let instance = registration.construct(&Resolver {
                services: &self.services,
                singletons: &singletons,
                scope: None,
            })?;
            singletons.insert(id, instance);
        }

        Ok(Container::from_inner(Inner {
            services: self.services,
            singletons,
            order: self.order,
        }))
    }
}

impl fmt::Debug for ContainerBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContainerBuilder")
            .field("services", &self.services.len())
            .finish()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Visiting,
    Done,
}

struct Graph<'a> {
    services: &'a HashMap<TypeId, Registration>,
    marks: HashMap<TypeId, Mark>,
    path: Vec<TypeId>,
    order: Vec<TypeId>,
}

impl<'a> Graph<'a> {
    fn new(services: &'a HashMap<TypeId, Registration>) -> Self {
        Self {
            services,
            marks: HashMap::new(),
            path: Vec::new(),
            order: Vec::new(),
        }
    }

    /// Checks for missing dependencies, cycles and lifetime mismatches, and
    /// returns the services in dependency order.
    fn validate(mut self, roots: &[TypeId]) -> Result<Vec<TypeId>, DiError> {
        for root in roots {
            self.visit(*root)?;
        }
        for id in roots {
            let registration = &self.services[id];
            if registration.lifetime == Lifetime::Singleton {
                self.check_captive(registration)?;
            }
        }
        Ok(self.order)
    }

    fn visit(&mut self, id: TypeId) -> Result<(), DiError> {
        match self.marks.get(&id) {
            Some(Mark::Done) => return Ok(()),
            Some(Mark::Visiting) => {
                let start = self.path.iter().position(|step| *step == id).unwrap_or(0);
                let mut cycle: Vec<&'static str> = self.path[start..]
                    .iter()
                    .map(|step| self.services[step].type_name)
                    .collect();
                cycle.push(self.services[&id].type_name);
                return Err(DiError::Circular { cycle });
            }
            None => {}
        }

        let registration = &self.services[&id];
        self.marks.insert(id, Mark::Visiting);
        self.path.push(id);
        for dependency in &registration.dependencies {
            if self.services.contains_key(&dependency.type_id) {
                self.visit(dependency.type_id)?;
            } else if !dependency.optional {
                return Err(DiError::Missing {
                    service: Some(registration.type_name),
                    dependency: dependency.type_name,
                });
            }
        }
        self.path.pop();
        self.marks.insert(id, Mark::Done);
        self.order.push(id);
        Ok(())
    }

    /// Rejects request-scoped services reachable from a singleton through
    /// transient services, which the singleton would capture beyond their scope.
    fn check_captive(&self, registration: &Registration) -> Result<(), DiError> {
        for dependency in &registration.dependencies {
            let Some(target) = self.services.get(&dependency.type_id) else {
                continue;
            };
            match target.lifetime {
                Lifetime::Scoped => {
                    return Err(DiError::LifetimeMismatch {
                        service: registration.type_name,
                        dependency: target.type_name,
                    });
                }
                Lifetime::Transient => self.check_captive(target)?,
                Lifetime::Singleton => {}
            }
        }
        Ok(())
    }
}
