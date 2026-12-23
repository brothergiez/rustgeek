//! In-process testing, re-exported from `rustgeek-testing`.
//!
//! ```toml
//! [dev-dependencies]
//! rustgeek = { git = "https://github.com/brothergiez/rustgeek", features = ["testing"] }
//! ```
//!
//! ```
//! use rustgeek::prelude::*;
//!
//! fn app() -> ForgeApp {
//!     let mut app = ForgeApp::new();
//!     app.get("/users", || async { "users" });
//!     app
//! }
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() {
//! let app = app().into_test_client();
//!
//! let response = app.get("/users").send().await;
//!
//! assert_eq!(response.status(), 200);
//! # }
//! ```

pub use rustgeek_testing::*;

use crate::ForgeApp;

impl ForgeApp {
    /// Finalizes the application into an in-process [`TestClient`].
    ///
    /// # Panics
    ///
    /// Panics when the application cannot be finalized, like
    /// [`ForgeApp::into_service`].
    pub fn into_test_client(self) -> TestClient {
        TestClient::new(self.into_service())
    }
}
