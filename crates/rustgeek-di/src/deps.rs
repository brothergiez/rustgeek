use std::any::{TypeId, type_name};
use std::sync::Arc;

use crate::{DiError, Resolver};

/// Describes one dependency of a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DependencyInfo {
    pub(crate) type_id: TypeId,
    pub(crate) type_name: &'static str,
    pub(crate) optional: bool,
}

impl DependencyInfo {
    /// Describes a dependency on `T`.
    pub fn of<T: ?Sized + 'static>(optional: bool) -> Self {
        Self {
            type_id: TypeId::of::<T>(),
            type_name: type_name::<T>(),
            optional,
        }
    }

    /// The name of the depended-on type.
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    /// Whether the dependency may be missing.
    pub fn is_optional(&self) -> bool {
        self.optional
    }
}

/// A single injectable dependency: `Arc<T>`, or `Option<Arc<T>>` for a dependency
/// that may not be registered.
///
/// The trait is sealed.
pub trait Dependency: private::Sealed + Sized + Send + 'static {
    /// Describes the dependency for startup validation.
    fn info() -> DependencyInfo;

    /// Resolves the dependency.
    fn resolve(resolver: &Resolver<'_>) -> Result<Self, DiError>;
}

mod private {
    pub trait Sealed {}
    pub trait SealedList {}
}

impl<T: ?Sized> private::Sealed for Arc<T> {}
impl<T: ?Sized> private::Sealed for Option<Arc<T>> {}
impl private::SealedList for () {}
impl<D: Dependency> private::SealedList for D {}

impl<T: ?Sized + Send + Sync + 'static> Dependency for Arc<T> {
    fn info() -> DependencyInfo {
        DependencyInfo::of::<T>(false)
    }

    fn resolve(resolver: &Resolver<'_>) -> Result<Self, DiError> {
        resolver.resolve::<T>()
    }
}

impl<T: ?Sized + Send + Sync + 'static> Dependency for Option<Arc<T>> {
    fn info() -> DependencyInfo {
        DependencyInfo::of::<T>(true)
    }

    fn resolve(resolver: &Resolver<'_>) -> Result<Self, DiError> {
        resolver.resolve_optional::<T>()
    }
}

/// The dependencies of a factory: `()`, a single [`Dependency`], or a tuple of up
/// to twelve dependencies.
///
/// Because dependencies are declared by type, the container knows the complete
/// dependency graph before constructing anything, and validates it at startup.
///
/// The trait is sealed.
pub trait Dependencies: private::SealedList + Sized + Send + 'static {
    /// Appends a description of every dependency to `out`.
    fn describe(out: &mut Vec<DependencyInfo>);

    /// Resolves every dependency.
    fn resolve(resolver: &Resolver<'_>) -> Result<Self, DiError>;
}

impl Dependencies for () {
    fn describe(_out: &mut Vec<DependencyInfo>) {}

    fn resolve(_resolver: &Resolver<'_>) -> Result<Self, DiError> {
        Ok(())
    }
}

impl<D: Dependency> Dependencies for D {
    fn describe(out: &mut Vec<DependencyInfo>) {
        out.push(D::info());
    }

    fn resolve(resolver: &Resolver<'_>) -> Result<Self, DiError> {
        D::resolve(resolver)
    }
}

macro_rules! tuple_dependencies {
    ($($name:ident),+) => {
        impl<$($name: Dependency),+> private::SealedList for ($($name,)+) {}

        impl<$($name: Dependency),+> Dependencies for ($($name,)+) {
            fn describe(out: &mut Vec<DependencyInfo>) {
                $(out.push($name::info());)+
            }

            fn resolve(resolver: &Resolver<'_>) -> Result<Self, DiError> {
                Ok(($($name::resolve(resolver)?,)+))
            }
        }
    };
}

tuple_dependencies!(D1);
tuple_dependencies!(D1, D2);
tuple_dependencies!(D1, D2, D3);
tuple_dependencies!(D1, D2, D3, D4);
tuple_dependencies!(D1, D2, D3, D4, D5);
tuple_dependencies!(D1, D2, D3, D4, D5, D6);
tuple_dependencies!(D1, D2, D3, D4, D5, D6, D7);
tuple_dependencies!(D1, D2, D3, D4, D5, D6, D7, D8);
tuple_dependencies!(D1, D2, D3, D4, D5, D6, D7, D8, D9);
tuple_dependencies!(D1, D2, D3, D4, D5, D6, D7, D8, D9, D10);
tuple_dependencies!(D1, D2, D3, D4, D5, D6, D7, D8, D9, D10, D11);
tuple_dependencies!(D1, D2, D3, D4, D5, D6, D7, D8, D9, D10, D11, D12);
