//! Request validation for ForgeApi.
//!
//! Types implement [`Validate`] by describing their rules with a [`Validator`]:
//!
//! ```
//! use rustgeek_validation::{Validate, ValidationErrors, Validator};
//!
//! struct Address {
//!     city: String,
//! }
//!
//! struct CreateUser {
//!     name: String,
//!     email: String,
//!     password: String,
//!     password_confirmation: String,
//!     website: Option<String>,
//!     address: Address,
//!     tags: Vec<String>,
//! }
//!
//! impl Validate for Address {
//!     fn validate(&self) -> Result<(), ValidationErrors> {
//!         let mut v = Validator::new();
//!         v.field("city", &self.city).required();
//!         v.finish()
//!     }
//! }
//!
//! impl Validate for CreateUser {
//!     fn validate(&self) -> Result<(), ValidationErrors> {
//!         let mut v = Validator::new();
//!         v.field("name", &self.name).required().length(3, 50);
//!         v.field("email", &self.email).required().email();
//!         v.field("password", &self.password).min_length(8);
//!         v.check(
//!             self.password == self.password_confirmation,
//!             "password_confirmation",
//!             "Passwords do not match",
//!         );
//!         v.field("website", &self.website).url();
//!         v.nested("address", &self.address);
//!         v.field("tags", &self.tags).max_length(5);
//!         v.each("tags", &self.tags, |tag| {
//!             tag.length(1, 20);
//!         });
//!         v.finish()
//!     }
//! }
//! ```
//!
//! | Requirement | Rule |
//! |---|---|
//! | Required fields | [`Field::required`] |
//! | Optional fields | `Option<T>` fields: rules only run when `Some` |
//! | String length | [`Field::length`], [`Field::min_length`], [`Field::max_length`] |
//! | Numeric range | [`Field::range`], [`Field::min`], [`Field::max`] |
//! | Email and URL | [`Field::email`], [`Field::url`] |
//! | Regular expressions | [`Field::matches`] with a predicate such as `\|s\| RE.is_match(s)` |
//! | Enumerations | [`Field::one_of`], or a Serde `enum` field |
//! | Nested objects | [`Validator::nested`], [`Field::nested`] |
//! | Arrays | length rules on collections, [`Validator::each`], nested `Vec<T>` |
//! | Custom and cross-field rules | [`Field::custom`], [`Validator::check`] |
//!
//! [`ValidationErrors`] converts into a `422 Unprocessable Entity` [`ForgeError`]
//! with the `VALIDATION_ERROR` code and the errors grouped by field.
//!
//! [`ForgeError`]: rustgeek_error::ForgeError

mod errors;
pub mod formats;
mod validator;
pub mod values;

pub use errors::{VALIDATION_FAILED, ValidationErrors};
pub use validator::{Field, Validator};

/// A type that can check its own invariants.
pub trait Validate {
    /// Validates `self`, returning every failed rule grouped by field.
    fn validate(&self) -> Result<(), ValidationErrors>;
}

impl<T: Validate + ?Sized> Validate for &T {
    fn validate(&self) -> Result<(), ValidationErrors> {
        (**self).validate()
    }
}

impl<T: Validate + ?Sized> Validate for Box<T> {
    fn validate(&self) -> Result<(), ValidationErrors> {
        (**self).validate()
    }
}

impl<T: Validate + ?Sized> Validate for std::sync::Arc<T> {
    fn validate(&self) -> Result<(), ValidationErrors> {
        (**self).validate()
    }
}

impl<T: Validate> Validate for Option<T> {
    fn validate(&self) -> Result<(), ValidationErrors> {
        self.as_ref().map_or(Ok(()), Validate::validate)
    }
}

impl<T: Validate> Validate for [T] {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::new();
        for (index, item) in self.iter().enumerate() {
            if errors.is_full() {
                break;
            }
            if let Err(item_errors) = item.validate() {
                errors.merge(&format!("[{index}]"), item_errors);
            }
        }
        errors.into_result()
    }
}

impl<T: Validate> Validate for Vec<T> {
    fn validate(&self) -> Result<(), ValidationErrors> {
        self.as_slice().validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Item {
        name: String,
        quantity: u32,
    }

    impl Validate for Item {
        fn validate(&self) -> Result<(), ValidationErrors> {
            let mut v = Validator::new();
            v.field("name", &self.name).required();
            v.field("quantity", &self.quantity).range(1, 10);
            v.finish()
        }
    }

    struct Order {
        items: Vec<Item>,
        gift: Option<Item>,
    }

    impl Validate for Order {
        fn validate(&self) -> Result<(), ValidationErrors> {
            let mut v = Validator::new();
            v.field("items", &self.items).required().nested();
            v.nested("gift", &self.gift);
            v.finish()
        }
    }

    fn item(name: &str, quantity: u32) -> Item {
        Item {
            name: name.to_owned(),
            quantity,
        }
    }

    #[test]
    fn validates_nested_arrays_and_options() {
        let order = Order {
            items: vec![item("a", 1), item("", 0)],
            gift: Some(item("b", 11)),
        };
        let errors = order.validate().unwrap_err();
        let fields: Vec<&str> = errors.iter().map(|(field, _)| field).collect();
        assert_eq!(
            fields,
            ["gift.quantity", "items[1].name", "items[1].quantity"]
        );
    }

    #[test]
    fn rejects_missing_collections_without_nested_errors() {
        let order = Order {
            items: Vec::new(),
            gift: None,
        };
        let errors = order.validate().unwrap_err();
        assert_eq!(errors.get("items").unwrap(), ["This field is required"]);
        assert_eq!(errors.len(), 1);
    }
}
