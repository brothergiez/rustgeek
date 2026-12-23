//! `multipart/form-data` uploads for ForgeApi.
//!
//! [`Multipart`] reads the parts of a request one after another, without
//! buffering files that are streamed somewhere else.
//!
//! ```
//! use rustgeek_core::ForgeResult;
//! use rustgeek_multipart::Multipart;
//!
//! async fn upload(mut form: Multipart) -> ForgeResult<String> {
//!     let mut summary = String::new();
//!     while let Some(field) = form.next_field().await? {
//!         let name = field.name().unwrap_or_default().to_owned();
//!         let size = field.bytes().await?.len();
//!         summary.push_str(&format!("{name}: {size} bytes\n"));
//!     }
//!     Ok(summary)
//! }
//! ```
//!
//! The whole request is held to the body limit, 2 MiB unless configured
//! otherwise. Raise it for upload routes with the `BodyLimit` middleware.

use std::fmt;

use futures_util::{StreamExt, TryStreamExt};
use http_body_util::BodyDataStream;
use multer::{Constraints, SizeLimit};
use rustgeek_context::RequestContext;
use rustgeek_controller::FromContext;
use rustgeek_core::{Body, BoxError, Bytes, ForgeError, ForgeResult, header};

/// The most parts a request may have unless another number is set.
const MAX_FIELDS: usize = 100;

fn too_large(limit: usize) -> ForgeError {
    ForgeError::payload_too_large(format!("Request body exceeds the limit of {limit} bytes"))
}

fn rejected(error: multer::Error) -> ForgeError {
    match error {
        multer::Error::StreamSizeExceeded { limit } => {
            too_large(usize::try_from(limit).unwrap_or(usize::MAX))
        }
        multer::Error::LockFailure => {
            ForgeError::internal("a multipart field must be dropped before the next one is read")
        }
        _ => ForgeError::bad_request("Malformed multipart body"),
    }
}

/// Extracts the parts of a `multipart/form-data` request.
///
/// Fails with `415` for other content types and `400` without a boundary.
pub struct Multipart {
    parts: multer::Multipart<'static>,
    read: usize,
    max_fields: usize,
}

impl FromContext for Multipart {
    async fn from_context(ctx: &mut RequestContext) -> ForgeResult<Self> {
        let content_type = ctx
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        let essence = content_type.split(';').next().unwrap_or_default().trim();
        if !essence.eq_ignore_ascii_case("multipart/form-data") {
            return Err(ForgeError::unsupported_media_type(
                "Expected a multipart/form-data request",
            ));
        }
        let boundary = multer::parse_boundary(content_type)
            .map_err(|_| ForgeError::bad_request("Missing multipart boundary"))?;

        let limit = ctx.body_limit();
        let body = ctx.take_body().ok_or_else(|| {
            ForgeError::internal("request body was already consumed by another extractor")
        })?;
        if body.exact_len().is_some_and(|length| length > limit as u64) {
            return Err(too_large(limit));
        }
        let constraints =
            Constraints::new().size_limit(SizeLimit::new().whole_stream(limit as u64));

        Ok(Self {
            parts: multer::Multipart::with_constraints(
                BodyDataStream::new(body),
                boundary,
                constraints,
            ),
            read: 0,
            max_fields: MAX_FIELDS,
        })
    }
}

impl Multipart {
    /// The most parts accepted. Defaults to 100.
    pub fn max_fields(&mut self, fields: usize) {
        self.max_fields = fields;
    }

    /// The next part, or `None` after the last one.
    ///
    /// Drop the previous [`Field`] first.
    pub async fn next_field(&mut self) -> ForgeResult<Option<Field>> {
        let Some(field) = self.parts.next_field().await.map_err(rejected)? else {
            return Ok(None);
        };
        self.read += 1;
        if self.read > self.max_fields {
            return Err(ForgeError::payload_too_large(format!(
                "More than {} parts",
                self.max_fields
            )));
        }
        Ok(Some(Field(field)))
    }
}

impl fmt::Debug for Multipart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Multipart")
            .field("read", &self.read)
            .finish_non_exhaustive()
    }
}

/// One part of a multipart request. Its content can be read once.
pub struct Field(multer::Field<'static>);

impl Field {
    /// The name of the form field.
    pub fn name(&self) -> Option<&str> {
        self.0.name()
    }

    /// The file name **as the client sent it**, which may be a path such as
    /// `../../etc/passwd`. Use [`safe_file_name`](Self::safe_file_name) instead
    /// of building paths from it.
    pub fn file_name(&self) -> Option<&str> {
        self.0.file_name()
    }

    /// The file name without directories, control characters and leading dots.
    pub fn safe_file_name(&self) -> Option<String> {
        self.file_name().and_then(sanitize)
    }

    /// The media type the client claims, which it may not be.
    pub fn content_type(&self) -> Option<&str> {
        self.0.content_type().map(AsRef::as_ref)
    }

    /// The next piece of the content.
    pub async fn chunk(&mut self) -> ForgeResult<Option<Bytes>> {
        self.0.next().await.transpose().map_err(rejected)
    }

    /// Buffers the content.
    pub async fn bytes(self) -> ForgeResult<Bytes> {
        self.0.bytes().await.map_err(rejected)
    }

    /// Buffers the content as UTF-8 text.
    pub async fn text(self) -> ForgeResult<String> {
        String::from_utf8(self.bytes().await?.into())
            .map_err(|_| ForgeError::bad_request("A form field is not valid UTF-8"))
    }

    /// The content as a stream, for example to store it. Errors of the stream
    /// are [`ForgeError`]s.
    pub fn into_body(self) -> Body {
        Body::from_stream(
            self.0
                .map_err(|error| -> BoxError { Box::new(rejected(error)) }),
        )
    }
}

impl fmt::Debug for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Field")
            .field("name", &self.name())
            .field("file_name", &self.file_name())
            .finish_non_exhaustive()
    }
}

/// The last component of a client's file name, or `None` if nothing is left.
fn sanitize(name: &str) -> Option<String> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim_start_matches(['.', ' ']).trim_end();
    // Most file systems allow 255 bytes.
    let mut end = name.len().min(255);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    (end > 0).then(|| name[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_file_names() {
        let cases = [
            ("photo.png", Some("photo.png")),
            ("../../etc/passwd", Some("passwd")),
            (r"C:\Users\ana\cv.pdf", Some("cv.pdf")),
            (".env", Some("env")),
            ("a\0b\n.txt", Some("ab.txt")),
            ("..", None),
            ("dir/", None),
            ("", None),
        ];
        for (name, expected) in cases {
            assert_eq!(sanitize(name).as_deref(), expected, "{name:?}");
        }
        assert_eq!(sanitize(&"é".repeat(200)).unwrap().len(), 254);
    }
}
