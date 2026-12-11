#[cfg(any(feature = "async-ws", feature = "cookies"))]
use std::borrow::Cow;
use std::fmt::Debug;
#[cfg(feature = "progress")]
use std::future::Future;
use std::sync::Arc;

use nyquest_interface::{
    r#async::{AnyAsyncBackend, AnyAsyncClient},
    register::BACKEND,
};

use super::response::Response;
#[cfg(feature = "async-ws")]
use super::websocket::WebSocket;
#[cfg(feature = "async-ws")]
use crate::websocket::WebSocketResult;
use crate::ClientBuilder;

/// A async HTTP client to make Requests with.
///
/// See the [crate#threading-and-async-support]-level documentation for async runtime considerations.
///
/// Depending on the backend implementation, it might holds a connection pool, a thread pool or
/// other kind of resources internally, so it is advised that you create one and reuse it to avoid
/// unnecessary overhead.
#[derive(Clone)]
pub struct AsyncClient {
    pub(super) client: Arc<dyn AnyAsyncClient>,
}

impl<Backend: AnyAsyncBackend> ClientBuilder<&Backend> {
    /// Build a new async client with the given options and custom backend.
    pub async fn build_async(self) -> crate::Result<AsyncClient> {
        Ok(AsyncClient {
            client: self.backend.create_async_client(self.options).await?,
        })
    }
}

impl ClientBuilder {
    /// Build a new async client with the given options.
    ///
    /// # Panic
    ///
    /// Panics if no backend is registered.
    #[inline]
    pub async fn build_async(self) -> crate::Result<AsyncClient> {
        Ok(AsyncClient {
            client: BACKEND
                .get()
                .expect("No backend registered. Please find a backend crate (e.g. nyquest-preset) and call the `register` method at program startup.")
                .create_async_client(self.options)
                .await?,
        })
    }
}

impl AsyncClient {
    /// Sends a request to the server and returns the response.
    #[inline]
    pub async fn request(&self, req: super::Request) -> crate::Result<Response> {
        let res = self.client.request(req.inner).await?;
        Ok(res.into())
    }

    /// Sends a request with progress reporting.
    ///
    /// Returns a request future together with a [`crate::ProgressStream`].
    /// Upload progress is generally reported while the request future is
    /// pending; download progress may continue after the request future
    /// completes, while the response body is consumed. The stream remains
    /// usable after the response is returned.
    ///
    /// The stream does not require a Tokio (or any other) runtime handle;
    /// progress reported from arbitrary backend threads is delivered when the
    /// user polls the stream, so user progress handling executes in the
    /// user's task context.
    #[cfg(feature = "progress")]
    pub fn request_with_progress(
        &self,
        req: super::Request,
    ) -> (
        impl Future<Output = crate::Result<Response>> + Send,
        crate::ProgressStream,
    ) {
        let stream = crate::r#async::progress::ProgressStream::new();
        let reporter = stream.progress_reporter().clone();
        let client = self.client.clone();
        let fut = async move {
            let res = client
                .request_with_progress(req.inner, reporter as _)
                .await?;
            Ok(res.into())
        };
        (fut, stream)
    }

    /// Connects to a WebSocket endpoint.
    ///
    /// Received messages are limited by [`crate::ClientBuilder::max_response_buffer_size`].
    #[cfg(feature = "async-ws")]
    pub async fn connect_websocket(
        &self,
        uri: impl Into<Cow<'static, str>>,
        protocols: impl IntoIterator<Item = Cow<'static, str>>,
    ) -> WebSocketResult<WebSocket> {
        Ok(WebSocket::from_interface(
            self.client
                .connect_websocket(uri.into(), protocols.into_iter().collect())
                .await?,
        ))
    }

    /// Adds a cookie to the client's cookie store.
    ///
    /// The cookie is applied to requests whose URL matches `url` according to the cookie's domain
    /// and path.
    #[cfg(feature = "cookies")]
    pub async fn add_cookie(
        &self,
        name: impl Into<Cow<'static, str>>,
        value: impl Into<Cow<'static, str>>,
        url: impl Into<Cow<'static, str>>,
    ) -> crate::Result<()> {
        Ok(self
            .client
            .add_cookie(name.into(), value.into(), url.into())
            .await?)
    }

    /// Returns the cookies that apply to `url`.
    #[cfg(feature = "cookies")]
    pub async fn get_cookies_for(
        &self,
        url: impl Into<Cow<'static, str>>,
    ) -> crate::Result<Vec<crate::Cookie>> {
        Ok(self
            .client
            .get_cookies_for(url.into())
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }
}

impl Debug for AsyncClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.client.describe(f)
    }
}
