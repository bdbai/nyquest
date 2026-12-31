//! A truly platform-native Rust HTTP client library.
//!
//! ## Overview
//!
//! Nyquest aims to fully utilize the functionality provided by existing HTTP libraries or built-in
//! HTTP stacks on various platforms, while providing a consistent and idiomatic API for Rust
//! developers. Based on the backend implementation, your application automatically benefits[^1] from
//!
//! - Core HTTP stack features
//! - Transparent response caching and session cookies
//! - Global proxy settings
//! - Hassle-free TLS
//! - Fewer Rust crate dependencies
//! - Smaller binary size
//! - System-managed security updates
//! - Better power management
//!
//! At the cost of
//!
//! - Abstraction and interop overhead
//! - Limited control over the underlying HTTP requests
//! - Potential inconsistencies in the behavior of different backends
//! - Link-time and runtime dependency to some native libraries (e.g. `libcurl` on Linux)
//!
//! ## The `nyquest` crate
//!
//! The `nyquest` crate is the main user interface of Nyquest HTTP clients for both library authors
//! and end users. It serves as a facade without actual implementations, and calls into the
//! preregistered backends via [`nyquest-interface`].
//!
//! ### Backends
//!
//! Before using `nyquest`, you need to register a backend. The simplest way is to use
//! [`nyquest-preset`] by adding it to your dependencies and calling the `register` function at
//! the beginning of your program. This will automatically select the appropriate backend based on
//! the target platform. Once registered, any transitive dependencies that use `nyquest` will also
//! pick up the registered backend given the version constraints of [`nyquest-interface`] are
//! compatible.
//!
//! You may want to handle the backends individually for more control. Currently, the
//! following backends are available:
//!
//! - [`nyquest-backend-winrt`](https://docs.rs/nyquest-backend-winrt)
//! - [`nyquest-backend-nsurlsession`](https://docs.rs/nyquest-backend-nsurlsession)
//! - [`nyquest-backend-curl`](https://docs.rs/nyquest-backend-curl)
//!
//! Refer to our [repository](https://github.com/bdbai/nyquest) for up-to-date
//! information on the backends.
//!
//! ### Client-specific Backends
//!
//! Registering a backend affects the whole program, but a client can also be built on a backend
//! value that the application keeps for itself, by passing it to
//! [`ClientBuilder::custom_backend`]. Since the backend value is what the backend crate defines,
//! it is also the natural place for backend-specific configuration: `nyquest-backend-curl` uses
//! it to apply arbitrary `CURLOPT`s to every request of the client, and
//! `nyquest-backend-reqwest` uses it to customize the `reqwest::ClientBuilder` the client is
//! built from. Refer to the backend crates for the options they expose.
//!
//! ### Threading and `async` Support
//!
//! Nyquest requires backends to be thread-safe in general. The "blocking" clients enabled by the
//! `blocking` feature can be used in any thread safely. The "async" clients enabled by the `async`
//! feature are thread-safe as well, and additionally the `Future`s they return are `Send`.
//!
//! An "async" client should not require an event loop or an async runtime available in the current
//! thread, allowing you to mix and match with any async runtimes. Under the hood, there may be
//! some threads managed by the backend crates or the HTTP stacks running in the background. With
//! that said, a backend implementation that would normally spin up its own event loop may decide
//! to reuse the one in the current thread if it is available, which may require certain features
//! of the runtime to be enabled.
//!
//! ## Usage
//!
//! Assume a backend with `async` feature has been registered. For a simple GET request, you can
//! use the shortcut `get` function:
//!
//! ```rust
//! # async fn run() -> Result<(), nyquest::Error> {
//! let body = nyquest::r#async::get("https://example.com").await?.text().await?;
//! println!("{body}");
//! # Ok(())
//! # }
//! ``````
//!
//! **Note**: If you plan to perform multiple requests, it is best to create a Client and reuse
//! it, taking advantage of thread reuse and potential keep-alive connection pooling.
//!
//! To send a POST request with urlencoded form data, use the `body_form!` macro to build the body:
//!
//! ```rust,no_run
//! use nyquest::{body_form, ClientBuilder};
//! use nyquest::r#async::Request;
//! # async fn run() -> Result<(), nyquest::Error> {
//! let client = ClientBuilder::default().build_async().await?;
//! let body = Request::post("http://httpbin.org/post").with_body(body_form! {
//!     "key1" => "value1",
//!     "key2" => "value2",
//! });
//! let resp = client.request(body).await?;
//! # Ok(())
//! # }
//! ```
//!
//! For blocking requests, simply change `r#async` to `blocking` and remove `.await`s in the above
//! examples.
//!
//! ## Features
//!
//! - `async`: Enable async support. The registered backend must implement the async interface
//!   to compile.
//! - `async-stream`: Enable async support and streaming upload/download. The registered backend
//!   must implement the async-stream interface to compile.
//! - `blocking`: Enable blocking support. The registered backend must implement the blocking
//!   interface to compile.
//! - `blocking-stream`: Enable blocking support and streaming upload/download. The registered
//!   backend must implement the blocking-stream interface to compile.
//! - `multipart`: Enable multipart form support. The registered backend must implement the
//!   multipart interface to compile.
//! - `json`: Enable JSON request/response shorthand methods.
//! - `async-ws`: Enable async WebSocket support.
//! - `blocking-ws`: Enable blocking WebSocket support.
//! - `cookies`: Enable manual cookie management support. This feature is not supported by
//!   [`nyquest-backend-winhttp`](https://docs.rs/nyquest-backend-winhttp): its cookie management
//!   APIs always return an [`std::io::ErrorKind::Unsupported`] I/O error. Automatic session
//!   cookies still work there, controlled by [`ClientBuilder::no_cookies`].
//! - `progress`: Enable HTTP upload and download progress tracking.
//! - `url`: Enable platform-backed URL parsing and manipulation via `Url`.
//!
//! [^1]: Subject to the backend's capability.
//!
//! [`nyquest-interface`]: https://docs.rs/nyquest-interface
//! [`nyquest-preset`]: https://docs.rs/nyquest-preset
//!

#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(missing_docs)]

mod body;
#[cfg(feature = "cookies")]
mod cookies;
mod error;
mod request;
#[cfg(feature = "url")]
mod url;
#[cfg(any(feature = "async-ws", feature = "blocking-ws"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "async-ws", feature = "blocking-ws"))))]
pub mod websocket;

#[cfg(feature = "async")]
#[cfg_attr(docsrs, doc(cfg(feature = "async")))]
pub mod r#async;
#[cfg(feature = "blocking")]
#[cfg_attr(docsrs, doc(cfg(feature = "blocking")))]
pub mod blocking;
pub mod client;
pub mod header;
#[cfg(feature = "progress")]
mod progress;
mod status;

#[cfg(any(feature = "url", feature = "async", feature = "blocking"))]
#[cold]
pub(crate) fn missing_backend() -> ! {
    panic!("No backend registered. Please find a backend crate (e.g. nyquest-preset) and call the `register` method at program startup.")
}

#[cfg(feature = "blocking")]
#[cfg_attr(docsrs, doc(cfg(feature = "blocking")))]
pub use blocking::client::BlockingClient;
pub use body::Body;
#[cfg(feature = "multipart")]
#[cfg_attr(docsrs, doc(cfg(feature = "multipart")))]
pub use body::{Part, PartBody};
#[doc(inline)]
pub use client::ClientBuilder;
#[cfg(feature = "cookies")]
#[cfg_attr(docsrs, doc(cfg(feature = "cookies")))]
pub use cookies::Cookie;
pub use error::{Error, Result};
#[cfg(feature = "progress")]
#[cfg_attr(docsrs, doc(cfg(feature = "progress")))]
#[doc(inline)]
pub use progress::Progress;
#[cfg(feature = "async")]
#[cfg_attr(docsrs, doc(cfg(feature = "async")))]
pub use r#async::client::AsyncClient;
#[cfg(all(feature = "async", feature = "progress"))]
#[cfg_attr(docsrs, doc(cfg(all(feature = "async", feature = "progress"))))]
pub use r#async::progress::ProgressStream;
pub use request::{Method, Request};
pub use status::StatusCode;
#[cfg(feature = "url")]
#[cfg_attr(docsrs, doc(cfg(feature = "url")))]
pub use url::{IntoQueryPair, Url};

/// A marker type representing the globally registered backend.
///
/// This is the default handle for [`ClientBuilder`] and
/// [`Url`]: operations resolve the global backend on each use
/// and panic if none is registered.
///
/// It implements each backend capability (e.g. `AnyUrlBackend` when the
/// `url` feature is enabled) by resolving the globally registered backend
/// on each call.
#[derive(Debug, Clone, Default)]
pub struct GlobalBackend;
