//! A typed dependency injection container for RustGeek.
//!
//! Services are registered on a [`ContainerBuilder`] with a lifetime:
//!
//! | Lifetime | Instances |
//! |---|---|
//! | [`Lifetime::Singleton`] | one per container, created at startup |
//! | [`Lifetime::Transient`] | a new one every time it is resolved |
//! | [`Lifetime::Scoped`] | one per [`Scope`], typically one per request |
//!
//! Constructors declare their dependencies by type, either as the argument of a
//! factory closure or through [`Injectable`]. No runtime reflection is involved:
//! the container knows the complete dependency graph before it constructs
//! anything, and [`ContainerBuilder::build`] rejects missing dependencies,
//! circular dependencies and singletons that capture request-scoped services.
//!
//! ```
//! use std::sync::Arc;
//! use rustgeek_di::{Container, Injectable, Lifetime};
//!
//! struct Clock;
//!
//! struct Greeter {
//!     clock: Arc<Clock>,
//! }
//!
//! impl Injectable for Greeter {
//!     type Dependencies = Arc<Clock>;
//!
//!     fn inject(clock: Arc<Clock>) -> Self {
//!         Greeter { clock }
//!     }
//! }
//!
//! let mut builder = Container::builder();
//! builder.instance(Clock).add::<Greeter>(Lifetime::Scoped);
//! let container = builder.build()?;
//!
//! let scope = container.scope();
//! let first = scope.resolve::<Greeter>()?;
//! let second = scope.resolve::<Greeter>()?;
//! assert!(Arc::ptr_eq(&first, &second));
//! assert!(!Arc::ptr_eq(&first, &container.scope().resolve::<Greeter>()?));
//! # Ok::<(), rustgeek_di::DiError>(())
//! ```

mod builder;
mod container;
mod deps;
mod error;

pub use builder::{ContainerBuilder, ServiceInfo};
pub use container::{Container, Resolver, Scope};
pub use deps::{Dependencies, Dependency, DependencyInfo};
pub use error::DiError;

/// How long a service instance lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lifetime {
    /// One instance per container, created when the container is built.
    Singleton,
    /// A new instance every time the service is resolved.
    Transient,
    /// One instance per scope, such as a request.
    Scoped,
}

/// A type that can construct itself from its dependencies.
///
/// This is constructor injection: register the type with
/// [`ContainerBuilder::add`] and the container resolves `Dependencies` and calls
/// [`Injectable::inject`].
pub trait Injectable: Send + Sync + Sized + 'static {
    /// The dependencies: `()`, an `Arc<T>`, an `Option<Arc<T>>`, or a tuple of them.
    type Dependencies: Dependencies;

    /// Constructs the service.
    fn inject(dependencies: Self::Dependencies) -> Self;

    /// Registers concrete [`Injectable`] dependencies that are not registered yet.
    ///
    /// The default implementation registers nothing. `#[derive(Injectable)]` and
    /// `#[controller]` replace it, so a controller can bring its own services
    /// with it. Trait objects and values registered by hand are left alone.
    fn register_dependencies(_services: &mut ContainerBuilder) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    trait Repository: Send + Sync {
        fn name(&self) -> &'static str;
    }

    struct Memory;

    impl Repository for Memory {
        fn name(&self) -> &'static str {
            "memory"
        }
    }

    struct Service {
        repository: Arc<dyn Repository>,
    }

    struct Counter(AtomicUsize);

    struct Request {
        id: usize,
    }

    #[test]
    fn resolves_trait_objects_and_constructor_dependencies() {
        let mut builder = Container::builder();
        builder
            .singleton(|repository: Arc<dyn Repository>| Arc::new(Service { repository }))
            .singleton(|()| Arc::new(Memory) as Arc<dyn Repository>);
        let container = builder.build().unwrap();

        let service = container.resolve::<Service>().unwrap();
        assert_eq!(service.repository.name(), "memory");
        assert!(Arc::ptr_eq(
            &service,
            &container.resolve::<Service>().unwrap()
        ));
    }

    #[test]
    fn honours_lifetimes() {
        let mut builder = Container::builder();
        builder
            .instance(Counter(AtomicUsize::new(0)))
            .transient(|counter: Arc<Counter>| {
                Arc::new(Request {
                    id: counter.0.fetch_add(1, Ordering::Relaxed),
                })
            })
            .scoped(|(request, _counter): (Arc<Request>, Arc<Counter>)| {
                Arc::new(Service {
                    repository: Arc::new(Fixed(request.id)),
                })
            });
        let container = builder.build().unwrap();

        let first = container.resolve::<Request>().unwrap();
        let second = container.resolve::<Request>().unwrap();
        assert_ne!(first.id, second.id);

        let scope = container.scope();
        let a = scope.resolve::<Service>().unwrap();
        let b = scope.clone().resolve::<Service>().unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        let other = container.scope().resolve::<Service>().unwrap();
        assert!(!Arc::ptr_eq(&a, &other));

        let error = container.resolve::<Service>().err().unwrap();
        assert!(matches!(error, DiError::ScopeRequired { .. }), "{error}");
    }

    struct Fixed(usize);

    impl Repository for Fixed {
        fn name(&self) -> &'static str {
            if self.0 == 0 { "first" } else { "other" }
        }
    }

    #[test]
    fn supports_optional_dependencies() {
        struct Mailer;
        struct Notifier {
            mailer: Option<Arc<Mailer>>,
        }

        let mut builder = Container::builder();
        builder.singleton(|mailer: Option<Arc<Mailer>>| Arc::new(Notifier { mailer }));
        let container = builder.build().unwrap();
        assert!(container.resolve::<Notifier>().unwrap().mailer.is_none());
    }

    #[test]
    fn rejects_missing_dependencies_at_build_time() {
        let mut builder = Container::builder();
        builder.singleton(|repository: Arc<dyn Repository>| Arc::new(Service { repository }));
        let error = builder.build().unwrap_err();
        assert!(matches!(error, DiError::Missing { .. }));
        assert!(error.to_string().contains("dyn"), "{error}");
        assert!(error.to_string().contains("Service"), "{error}");
    }

    #[test]
    fn rejects_circular_dependencies() {
        struct A;
        struct B;
        struct C;

        let mut builder = Container::builder();
        builder
            .singleton(|_: Arc<B>| Arc::new(A))
            .singleton(|_: Arc<C>| Arc::new(B))
            .transient(|_: Arc<A>| Arc::new(C));
        let error = builder.build().unwrap_err();
        let DiError::Circular { cycle } = &error else {
            panic!("unexpected error: {error}");
        };
        assert_eq!(cycle.len(), 4);
        assert_eq!(cycle.first(), cycle.last());
        assert!(
            error.to_string().starts_with("circular dependency: "),
            "{error}"
        );
    }

    #[test]
    fn rejects_singletons_capturing_scoped_services() {
        struct Session;
        struct Wrapper;
        struct Cache;

        let mut builder = Container::builder();
        builder
            .scoped(|()| Arc::new(Session))
            .transient(|_: Arc<Session>| Arc::new(Wrapper))
            .singleton(|_: Arc<Wrapper>| Arc::new(Cache));
        let error = builder.build().unwrap_err();
        assert!(matches!(error, DiError::LifetimeMismatch { .. }), "{error}");
    }

    #[test]
    fn reports_factory_failures_at_build_time() {
        struct Pool;

        let mut builder = Container::builder();
        builder.try_register(Lifetime::Singleton, |()| {
            Err::<Arc<Pool>, _>("connection refused")
        });
        let error = builder.build().unwrap_err();
        assert!(error.to_string().contains("connection refused"), "{error}");
    }

    #[test]
    fn later_registrations_replace_earlier_ones() {
        let mut builder = Container::builder();
        builder
            .singleton(|()| Arc::new(Memory) as Arc<dyn Repository>)
            .singleton(|()| Arc::new(Fixed(0)) as Arc<dyn Repository>);
        let container = builder.build().unwrap();
        assert_eq!(
            container.resolve::<dyn Repository>().unwrap().name(),
            "first"
        );
        assert_eq!(container.services().count(), 1);
    }

    #[test]
    fn registers_a_missing_injectable_service_once() {
        struct Ready;

        impl Injectable for Ready {
            type Dependencies = ();

            fn inject((): ()) -> Self {
                Ready
            }
        }

        struct Plain;

        let mut builder = Container::builder();
        assert!(builder.begin_injectable::<Ready>());
        builder.finish_injectable::<Ready>();
        assert!(!builder.begin_injectable::<Ready>());
        assert!(builder.contains::<Ready>());
        assert!(!builder.contains::<Plain>());
        let container = builder.build().unwrap();
        assert!(container.resolve::<Ready>().is_ok());
    }

    #[test]
    fn converts_into_internal_errors() {
        let error: rustgeek_error::GeekError = DiError::ScopeRequired { service: "X" }.into();
        assert_eq!(error.code(), "DEPENDENCY_ERROR");
        assert_eq!(error.status().as_u16(), 500);
    }
}
