use std::fmt::Display;

use crate::formats::{is_email, is_url};
use crate::values::{Length, Numeric, Presence, Text};
use crate::{Validate, ValidationErrors};

/// Collects validation errors for a value.
///
/// ```
/// use forgeapi_validation::{Validate, ValidationErrors, Validator};
///
/// struct CreateUser {
///     name: String,
///     email: String,
///     age: Option<u8>,
/// }
///
/// impl Validate for CreateUser {
///     fn validate(&self) -> Result<(), ValidationErrors> {
///         let mut v = Validator::new();
///         v.field("name", &self.name).required().length(3, 50);
///         v.field("email", &self.email).required().email();
///         v.field("age", &self.age).range(18, 130);
///         v.finish()
///     }
/// }
///
/// let input = CreateUser { name: "Al".into(), email: "nope".into(), age: None };
/// let errors = input.validate().unwrap_err();
/// assert_eq!(errors.get("name").unwrap(), ["Must contain at least 3 characters"]);
/// assert_eq!(errors.get("email").unwrap(), ["Invalid email format"]);
/// assert!(!errors.contains("age"));
/// ```
#[derive(Debug, Default)]
pub struct Validator {
    errors: ValidationErrors,
}

impl Validator {
    /// Creates a validator without errors.
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts checking the field `name` holding `value`.
    pub fn field<'v, T: ?Sized>(
        &'v mut self,
        name: impl Into<String>,
        value: &'v T,
    ) -> Field<'v, T> {
        Field {
            validator: self,
            name: name.into(),
            value,
            skip: false,
            last_failed: false,
        }
    }

    /// Validates a nested value, reporting its errors under `name`, for example
    /// `address.city`. Works with `Option` (skipped when `None`) and collections
    /// (`items[0].name`).
    pub fn nested<T: Validate + ?Sized>(&mut self, name: &str, value: &T) -> &mut Self {
        if let Err(errors) = value.validate() {
            self.errors.merge(name, errors);
        }
        self
    }

    /// Applies `rules` to every element of `items`, reporting errors as `name[index]`.
    ///
    /// ```
    /// # use forgeapi_validation::Validator;
    /// let tags = vec!["rust".to_owned(), String::new()];
    /// let mut v = Validator::new();
    /// v.each("tags", &tags, |tag| {
    ///     tag.required().max_length(20);
    /// });
    /// assert!(v.errors().contains("tags[1]"));
    /// ```
    pub fn each<T, F>(&mut self, name: &str, items: &[T], mut rules: F) -> &mut Self
    where
        F: FnMut(Field<'_, T>),
    {
        for (index, item) in items.iter().enumerate() {
            if self.errors.is_full() {
                break;
            }
            rules(self.field(format!("{name}[{index}]"), item));
        }
        self
    }

    /// Records `message` for `field` unless `condition` holds. Use it for
    /// cross-field rules, such as matching password confirmations.
    pub fn check(&mut self, condition: bool, field: &str, message: impl Into<String>) -> &mut Self {
        if !condition {
            self.errors.add(field, message);
        }
        self
    }

    /// Records `message` for `field` unconditionally.
    pub fn error(&mut self, field: &str, message: impl Into<String>) -> &mut Self {
        self.errors.add(field, message);
        self
    }

    /// The errors recorded so far.
    pub fn errors(&self) -> &ValidationErrors {
        &self.errors
    }

    /// Whether no errors were recorded so far.
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }

    /// Finishes validation.
    pub fn finish(self) -> Result<(), ValidationErrors> {
        self.errors.into_result()
    }
}

/// Rules for a single field, created by [`Validator::field`].
///
/// Rules run in order and every failing rule records a message, except that a
/// failed [`Field::required`] skips the remaining rules. Rules other than
/// `required` and `custom` ignore absent values such as `None`, so optional fields
/// are only checked when provided. [`Field::message`] replaces the message of the
/// preceding rule when it failed.
pub struct Field<'v, T: ?Sized> {
    validator: &'v mut Validator,
    name: String,
    value: &'v T,
    skip: bool,
    last_failed: bool,
}

impl<T: ?Sized> std::fmt::Debug for Field<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Field")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl<'v, T: ?Sized> Field<'v, T> {
    fn apply(mut self, check: impl FnOnce(&T) -> Option<String>) -> Self {
        self.last_failed = false;
        if !self.skip
            && let Some(message) = check(self.value)
        {
            self.validator.errors.add(self.name.clone(), message);
            self.last_failed = true;
        }
        self
    }

    /// Replaces the message of the preceding rule, if it failed.
    pub fn message(self, message: impl Into<String>) -> Self {
        if self.last_failed {
            self.validator
                .errors
                .replace_last(&self.name, message.into());
        }
        self
    }

    /// Requires a value: `Some`, a string with a non-whitespace character, or a
    /// non-empty collection. When missing, the remaining rules are skipped.
    pub fn required(mut self) -> Self
    where
        T: Presence,
    {
        self =
            self.apply(|value| (!value.is_present()).then(|| "This field is required".to_owned()));
        self.skip = self.last_failed;
        self
    }

    /// Requires a length between `min` and `max`, inclusive.
    pub fn length(self, min: usize, max: usize) -> Self
    where
        T: Length,
    {
        self.min_length(min).max_length(max)
    }

    /// Requires a length of at least `min` characters or items.
    pub fn min_length(self, min: usize) -> Self
    where
        T: Length,
    {
        self.apply(|value| {
            let length = value.length()?;
            (length < min)
                .then(|| format!("Must contain at least {min} {}", plural(value.unit(), min)))
        })
    }

    /// Requires a length of at most `max` characters or items.
    pub fn max_length(self, max: usize) -> Self
    where
        T: Length,
    {
        self.apply(|value| {
            let length = value.length()?;
            (length > max)
                .then(|| format!("Must contain at most {max} {}", plural(value.unit(), max)))
        })
    }

    /// Requires a number between `min` and `max`, inclusive.
    pub fn range<N: Numeric + Display>(self, min: N, max: N) -> Self
    where
        T: Numeric,
    {
        self.min(min).max(max)
    }

    /// Requires a number of at least `min`.
    pub fn min<N: Numeric + Display>(self, min: N) -> Self
    where
        T: Numeric,
    {
        self.apply(|value| {
            let (number, bound) = (value.number()?, min.number()?);
            (number < bound).then(|| format!("Must be at least {min}"))
        })
    }

    /// Requires a number of at most `max`.
    pub fn max<N: Numeric + Display>(self, max: N) -> Self
    where
        T: Numeric,
    {
        self.apply(|value| {
            let (number, bound) = (value.number()?, max.number()?);
            (number > bound).then(|| format!("Must be at most {max}"))
        })
    }

    /// Requires an email address.
    pub fn email(self) -> Self
    where
        T: Text,
    {
        self.text_rule(is_email, || "Invalid email format".to_owned())
    }

    /// Requires an absolute `http` or `https` URL.
    pub fn url(self) -> Self
    where
        T: Text,
    {
        self.text_rule(is_url, || "Invalid URL".to_owned())
    }

    /// Requires one of the `allowed` strings.
    pub fn one_of(self, allowed: &[&str]) -> Self
    where
        T: Text,
    {
        self.text_rule(
            |text| allowed.contains(&text),
            || format!("Must be one of: {}", allowed.join(", ")),
        )
    }

    /// Requires text for which `predicate` returns `true`, such as a regular
    /// expression match, with the given error message.
    ///
    /// ```
    /// # use forgeapi_validation::Validator;
    /// let sku = "AB-12".to_owned();
    /// let mut v = Validator::new();
    /// v.field("sku", &sku).matches(
    ///     |s| s.len() == 6 && s.as_bytes()[2] == b'-',
    ///     "Must look like XX-000",
    /// );
    /// assert!(!v.is_valid());
    /// ```
    pub fn matches(self, predicate: impl FnOnce(&str) -> bool, message: impl Into<String>) -> Self
    where
        T: Text,
    {
        let message = message.into();
        self.text_rule(predicate, move || message)
    }

    /// Runs a custom check on the value, which also receives absent values.
    ///
    /// ```
    /// # use forgeapi_validation::Validator;
    /// let quantity = 7_u32;
    /// let mut v = Validator::new();
    /// v.field("quantity", &quantity).custom(|q| match q % 5 {
    ///     0 => Ok(()),
    ///     _ => Err("Must be a multiple of 5"),
    /// });
    /// assert!(!v.is_valid());
    /// ```
    pub fn custom<M: Into<String>>(self, check: impl FnOnce(&T) -> Result<(), M>) -> Self {
        self.apply(|value| check(value).err().map(Into::into))
    }

    /// Validates a nested value under this field's name.
    pub fn nested(self) -> Self
    where
        T: Validate,
    {
        if !self.skip
            && let Err(errors) = self.value.validate()
        {
            let name = self.name.clone();
            self.validator.errors.merge(&name, errors);
        }
        self
    }

    fn text_rule(self, valid: impl FnOnce(&str) -> bool, message: impl FnOnce() -> String) -> Self
    where
        T: Text,
    {
        self.apply(|value| {
            let text = value.text()?;
            (!valid(text)).then(message)
        })
    }
}

fn plural(unit: &str, count: usize) -> String {
    if count == 1 {
        unit.to_owned()
    } else {
        format!("{unit}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errors(build: impl FnOnce(&mut Validator)) -> ValidationErrors {
        let mut validator = Validator::new();
        build(&mut validator);
        validator.finish().err().unwrap_or_default()
    }

    #[test]
    fn checks_presence_and_skips_remaining_rules() {
        let name = String::from("  ");
        let errors = errors(|v| {
            v.field("name", &name).required().length(3, 10);
        });
        assert_eq!(errors.get("name").unwrap(), ["This field is required"]);
    }

    #[test]
    fn checks_lengths_with_units() {
        let (name, tags) = (String::from("Al"), vec!["a"; 4]);
        let errors = errors(|v| {
            v.field("name", &name).length(3, 50);
            v.field("tags", &tags).max_length(3);
            v.field("code", "x").length(1, 1);
        });
        assert_eq!(
            errors.get("name").unwrap(),
            ["Must contain at least 3 characters"]
        );
        assert_eq!(
            errors.get("tags").unwrap(),
            ["Must contain at most 3 items"]
        );
        assert!(!errors.contains("code"));
    }

    #[test]
    fn checks_numeric_ranges() {
        let (age, price, stock) = (15_u8, 0.5_f64, Some(-1_i64));
        let errors = errors(|v| {
            v.field("age", &age).range(18, 130);
            v.field("price", &price).min(1);
            v.field("stock", &stock).min(0);
        });
        assert_eq!(errors.get("age").unwrap(), ["Must be at least 18"]);
        assert_eq!(errors.get("price").unwrap(), ["Must be at least 1"]);
        assert_eq!(errors.get("stock").unwrap(), ["Must be at least 0"]);
    }

    #[test]
    fn skips_absent_optional_values() {
        let (email, website) = (None::<String>, Some(String::from("nope")));
        let errors = errors(|v| {
            v.field("email", &email).email().length(5, 10);
            v.field("website", &website).url();
        });
        assert!(!errors.contains("email"));
        assert_eq!(errors.get("website").unwrap(), ["Invalid URL"]);
    }

    #[test]
    fn checks_formats_enums_and_custom_rules() {
        let (email, role, slug) = ("bad", "root", "Hello World");
        let errors = errors(|v| {
            v.field("email", email).email();
            v.field("role", role).one_of(&["admin", "member"]);
            v.field("slug", slug)
                .matches(
                    |s| s.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                    "Invalid slug",
                )
                .custom(|s: &str| if s.len() > 5 { Err("Too long") } else { Ok(()) });
        });
        assert_eq!(errors.get("email").unwrap(), ["Invalid email format"]);
        assert_eq!(
            errors.get("role").unwrap(),
            ["Must be one of: admin, member"]
        );
        assert_eq!(errors.get("slug").unwrap(), ["Invalid slug", "Too long"]);
    }

    #[test]
    fn overrides_messages_of_failed_rules_only() {
        let password = String::from("short");
        let errors = errors(|v| {
            v.field("password", &password)
                .required()
                .message("Password is required")
                .min_length(8)
                .message("Password is too short");
        });
        assert_eq!(errors.get("password").unwrap(), ["Password is too short"]);
    }

    #[test]
    fn supports_cross_field_rules() {
        let (password, confirmation) = ("secret-1", "secret-2");
        let errors = errors(|v| {
            v.check(
                password == confirmation,
                "password_confirmation",
                "Passwords do not match",
            );
        });
        assert_eq!(
            errors.get("password_confirmation").unwrap(),
            ["Passwords do not match"]
        );
    }
}
