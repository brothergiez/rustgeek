//! Traits describing which rules apply to which field types.
//!
//! `Option<T>` implements every trait by delegating to `T`, and reports an absent
//! value as `None`, so rules are skipped for missing optional fields. Use
//! [`Field::required`](crate::Field::required) to reject missing values.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;

/// Values that can be present or missing, for [`Field::required`](crate::Field::required).
pub trait Presence {
    /// Whether the value counts as provided. Strings must contain a non-whitespace
    /// character and collections must not be empty.
    fn is_present(&self) -> bool;
}

/// Values that can be checked as text.
pub trait Text {
    /// The text, or `None` when the value is absent.
    fn text(&self) -> Option<&str>;
}

/// Values with a length: strings count characters, collections count items.
pub trait Length {
    /// The length, or `None` when the value is absent.
    fn length(&self) -> Option<usize>;

    /// The unit used in messages, such as `character` or `item`.
    fn unit(&self) -> &'static str {
        "item"
    }
}

/// Numeric values that can be checked against bounds.
pub trait Numeric {
    /// The number, or `None` when the value is absent.
    fn number(&self) -> Option<Number>;
}

/// A number compared by validation rules.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum Number {
    /// An integer.
    Int(i128),
    /// A floating-point number.
    Float(f64),
}

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.partial_cmp(other) == Some(Ordering::Equal)
    }
}

impl PartialOrd for Number {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Int(a), Self::Int(b)) => Some(a.cmp(b)),
            (a, b) => a.as_f64().partial_cmp(&b.as_f64()),
        }
    }
}

impl Number {
    #[allow(clippy::cast_precision_loss)]
    fn as_f64(self) -> f64 {
        match self {
            Self::Int(value) => value as f64,
            Self::Float(value) => value,
        }
    }
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(value) => write!(f, "{value}"),
            Self::Float(value) => write!(f, "{value}"),
        }
    }
}

macro_rules! integers {
    ($($ty:ty),*) => {$(
        impl Numeric for $ty {
            fn number(&self) -> Option<Number> {
                Some(Number::Int(i128::from(*self)))
            }
        }
    )*};
}

integers!(i8, i16, i32, i64, i128, u8, u16, u32, u64);

impl Numeric for isize {
    fn number(&self) -> Option<Number> {
        i128::try_from(*self).ok().map(Number::Int)
    }
}

impl Numeric for usize {
    fn number(&self) -> Option<Number> {
        i128::try_from(*self).ok().map(Number::Int)
    }
}

impl Numeric for f32 {
    fn number(&self) -> Option<Number> {
        Some(Number::Float(f64::from(*self)))
    }
}

impl Numeric for f64 {
    fn number(&self) -> Option<Number> {
        Some(Number::Float(*self))
    }
}

macro_rules! text {
    ($($ty:ty),*) => {$(
        impl Presence for $ty {
            fn is_present(&self) -> bool {
                !self.trim().is_empty()
            }
        }

        impl Text for $ty {
            fn text(&self) -> Option<&str> {
                Some(self)
            }
        }

        impl Length for $ty {
            fn length(&self) -> Option<usize> {
                Some(self.chars().count())
            }

            fn unit(&self) -> &'static str {
                "character"
            }
        }
    )*};
}

text!(str, String, Cow<'_, str>);

macro_rules! collections {
    ($(<$($param:ident),*> $ty:ty),* $(,)?) => {$(
        impl<$($param),*> Presence for $ty {
            fn is_present(&self) -> bool {
                !self.is_empty()
            }
        }

        impl<$($param),*> Length for $ty {
            fn length(&self) -> Option<usize> {
                Some(self.len())
            }
        }
    )*};
}

collections!(
    <T> [T],
    <T> Vec<T>,
    <T> BTreeSet<T>,
    <T, S> HashSet<T, S>,
    <K, V> BTreeMap<K, V>,
    <K, V, S> HashMap<K, V, S>,
);

impl<T: Presence> Presence for Option<T> {
    fn is_present(&self) -> bool {
        self.as_ref().is_some_and(Presence::is_present)
    }
}

impl<T: Text> Text for Option<T> {
    fn text(&self) -> Option<&str> {
        self.as_ref().and_then(Text::text)
    }
}

impl<T: Length> Length for Option<T> {
    fn length(&self) -> Option<usize> {
        self.as_ref().and_then(Length::length)
    }

    fn unit(&self) -> &'static str {
        self.as_ref().map_or("item", Length::unit)
    }
}

impl<T: Numeric> Numeric for Option<T> {
    fn number(&self) -> Option<Number> {
        self.as_ref().and_then(Numeric::number)
    }
}

impl<T: Presence + ?Sized> Presence for &T {
    fn is_present(&self) -> bool {
        (**self).is_present()
    }
}

impl<T: Text + ?Sized> Text for &T {
    fn text(&self) -> Option<&str> {
        (**self).text()
    }
}

impl<T: Length + ?Sized> Length for &T {
    fn length(&self) -> Option<usize> {
        (**self).length()
    }

    fn unit(&self) -> &'static str {
        (**self).unit()
    }
}

impl<T: Numeric + ?Sized> Numeric for &T {
    fn number(&self) -> Option<Number> {
        (**self).number()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_numbers_across_kinds() {
        assert!(Number::Int(3) < Number::Float(3.5));
        assert_eq!(Number::Int(2), Number::Float(2.0));
        assert!(Number::Int(i128::from(u64::MAX)) > Number::Int(0));
    }

    #[test]
    fn treats_none_and_blank_values_as_absent() {
        assert!(!"  ".is_present());
        assert!(!None::<String>.is_present());
        assert!(Some("x").is_present());
        assert!(!Vec::<u8>::new().is_present());
        assert_eq!(None::<String>.text(), None);
        assert_eq!("héllo".length(), Some(5));
        assert_eq!(Some(vec![1, 2]).length(), Some(2));
    }
}
