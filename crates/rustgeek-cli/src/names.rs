//! Turns what a user types into Rust identifiers.

use crate::Result;

const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// Whether `name` cannot be used as an identifier.
pub(crate) fn is_keyword(name: &str) -> bool {
    KEYWORDS.contains(&name)
}

/// The lowercase words of a name written in any case.
#[derive(Debug, Clone)]
pub(crate) struct Name(Vec<String>);

impl Name {
    /// Splits `UserController`, `user_controller` or `user-controller`.
    pub(crate) fn parse(input: &str) -> Result<Self> {
        let valid = input
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
        if !valid || !input.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Err(format!(
                "invalid name `{input}`: start with a letter and use letters, digits, `_` or `-`"
            )
            .into());
        }

        let mut words: Vec<String> = Vec::new();
        let mut word = String::new();
        let chars: Vec<char> = input.chars().collect();
        for (index, &c) in chars.iter().enumerate() {
            let separator = matches!(c, '_' | '-');
            // `userId` and `HTTPServer` start a new word at the capital.
            let boundary = c.is_ascii_uppercase()
                && index > 0
                && (!chars[index - 1].is_ascii_uppercase()
                    || chars.get(index + 1).is_some_and(char::is_ascii_lowercase));
            if (separator || boundary) && !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            if !separator {
                word.push(c.to_ascii_lowercase());
            }
        }
        if !word.is_empty() {
            words.push(word);
        }
        Ok(Self(words))
    }

    /// Ends the name with `suffix`, without repeating it.
    pub(crate) fn with_suffix(mut self, suffix: &str) -> Self {
        if self.0.last().is_none_or(|last| last != suffix) {
            self.0.push(suffix.to_owned());
        }
        self
    }

    /// The name without a trailing `suffix`, unless nothing else is left.
    pub(crate) fn without_suffix(mut self, suffix: &str) -> Self {
        if self.0.len() > 1 && self.0.last().is_some_and(|last| last == suffix) {
            self.0.pop();
        }
        self
    }

    /// The name with its last word in the plural, by the common English rules.
    pub(crate) fn plural(mut self) -> Self {
        if let Some(last) = self.0.last_mut() {
            let consonant_y = last.ends_with('y')
                && !["ay", "ey", "oy", "uy"]
                    .iter()
                    .any(|end| last.ends_with(end));
            if consonant_y {
                last.pop();
                last.push_str("ies");
            } else if ["s", "x", "z", "ch", "sh"]
                .iter()
                .any(|end| last.ends_with(end))
            {
                last.push_str("es");
            } else {
                last.push('s');
            }
        }
        self
    }

    pub(crate) fn pascal(&self) -> String {
        self.0.iter().map(|word| capitalize(word)).collect()
    }

    pub(crate) fn snake(&self) -> String {
        self.0.join("_")
    }

    pub(crate) fn kebab(&self) -> String {
        self.0.join("-")
    }

    /// Words separated by spaces, such as `blog posts`.
    pub(crate) fn words(&self) -> String {
        self.0.join(" ")
    }

    /// Capitalized words, such as `Blog Posts`.
    pub(crate) fn title(&self) -> String {
        let words: Vec<String> = self.0.iter().map(|word| capitalize(word)).collect();
        words.join(" ")
    }
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|first| first.to_ascii_uppercase())
        .into_iter()
        .chain(chars)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_every_case() {
        for input in ["UserProfile", "userProfile", "user_profile", "user-profile"] {
            assert_eq!(
                Name::parse(input).unwrap().snake(),
                "user_profile",
                "{input}"
            );
        }
        assert_eq!(Name::parse("HTTPServer").unwrap().pascal(), "HttpServer");
        assert_eq!(Name::parse("v2Api").unwrap().snake(), "v2_api");
    }

    #[test]
    fn adds_a_suffix_once() {
        let name = |input: &str| Name::parse(input).unwrap().with_suffix("service").pascal();
        assert_eq!(name("User"), "UserService");
        assert_eq!(name("UserService"), "UserService");
    }

    #[test]
    fn pluralizes() {
        let plural = |input: &str| Name::parse(input).unwrap().plural().kebab();
        assert_eq!(plural("user"), "users");
        assert_eq!(plural("category"), "categories");
        assert_eq!(plural("day"), "days");
        assert_eq!(plural("status"), "statuses");
        assert_eq!(plural("BlogPost"), "blog-posts");
    }

    #[test]
    fn rejects_what_cannot_be_an_identifier() {
        for input in ["", "1user", "_user", "user name", "../user", "usér"] {
            assert!(Name::parse(input).is_err(), "{input}");
        }
    }
}
