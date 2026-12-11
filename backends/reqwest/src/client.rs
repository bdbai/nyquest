#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

use http::{HeaderMap, HeaderName, HeaderValue};
use nyquest_interface::{client::ClientOptions, Result as NyquestResult};
use reqwest::Client;
use reqwest::Url;

#[cfg(not(target_arch = "wasm32"))]
use crate::runtime::ManagedRuntime;
use crate::{
    customizer::Customizer,
    error::{ReqwestBackendError, Result},
};

#[derive(Clone)]
pub struct ReqwestClient {
    pub(crate) client: Client,
    pub(crate) base_url: Option<Url>,
    pub(crate) max_response_buffer_size: Option<u64>,
    #[cfg(all(feature = "cookies", not(target_arch = "wasm32")))]
    pub(crate) cookie_jar: Arc<crate::cookies::NyquestCookieStore>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) wasm_options: crate::wasm::WasmOptions,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) managed_runtime: Arc<ManagedRuntime>,
}

impl ReqwestClient {
    pub fn new(options: ClientOptions, customizer: &Customizer) -> NyquestResult<Self> {
        #[cfg(all(feature = "cookies", not(target_arch = "wasm32")))]
        let cookie_jar = Arc::new(crate::cookies::NyquestCookieStore::default());
        let client = build_reqwest_client(
            &options,
            customizer,
            #[cfg(all(feature = "cookies", not(target_arch = "wasm32")))]
            &cookie_jar,
        )?;

        let base_url = if let Some(ref base_url_str) = options.base_url {
            Some(Url::parse(base_url_str).map_err(|_| {
                nyquest_interface::Error::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("Invalid base URL: {}", base_url_str),
                ))
            })?)
        } else {
            None
        };

        Ok(Self {
            client,
            base_url,
            max_response_buffer_size: options.max_response_buffer_size,
            #[cfg(all(feature = "cookies", not(target_arch = "wasm32")))]
            cookie_jar,
            #[cfg(target_arch = "wasm32")]
            wasm_options: crate::wasm::WasmOptions {
                request_timeout: options.request_timeout,
                caching_behavior: options.caching_behavior,
                use_cookies: options.use_cookies,
            },
            #[cfg(not(target_arch = "wasm32"))]
            managed_runtime: Arc::new(Default::default()),
        })
    }
}

pub fn build_reqwest_client(
    options: &ClientOptions,
    customizer: &Customizer,
    #[cfg(all(feature = "cookies", not(target_arch = "wasm32")))] cookie_jar: &Arc<
        crate::cookies::NyquestCookieStore,
    >,
) -> Result<Client> {
    let mut builder = Client::builder();

    if let Some(user_agent) = &options.user_agent {
        builder = builder.user_agent(user_agent);
    }
    let default_headers: Result<HeaderMap> = options
        .default_headers
        .iter()
        .map(|(k, v)| {
            Ok::<_, ReqwestBackendError>((
                HeaderName::from_bytes(k.as_bytes())
                    .map_err(|_| ReqwestBackendError::InvalidHeaderName(k.into()))?,
                HeaderValue::from_str(v)
                    .map_err(|_| ReqwestBackendError::InvalidHeaderValue(v.into()))?,
            ))
        })
        .collect();

    #[cfg(not(target_arch = "wasm32"))]
    {
        builder = build_non_wasm(builder, options).map_err(ReqwestBackendError::Reqwest)?;
    }

    #[cfg(all(feature = "cookies", not(target_arch = "wasm32")))]
    if options.use_cookies {
        builder = builder.cookie_provider(cookie_jar.clone());
    }
    #[cfg(all(not(feature = "cookies"), not(target_arch = "wasm32")))]
    {
        builder = builder.cookie_store(options.use_cookies);
    }

    builder = builder.default_headers(default_headers?);

    // The customizer is the last thing to run so that the user has the final say over the
    // built-in options applied above.
    builder = customizer.customize(builder);

    builder.build().map_err(ReqwestBackendError::Reqwest)
}

#[cfg(not(target_arch = "wasm32"))]
fn build_non_wasm(
    mut builder: reqwest::ClientBuilder,
    options: &ClientOptions,
) -> reqwest::Result<reqwest::ClientBuilder> {
    use nyquest_interface::client::ProxyOptions;

    match &options.proxy_options {
        ProxyOptions::Default => {
            // Do nothing, use reqwest's default proxy settings
        }
        ProxyOptions::None => {
            builder = builder.no_proxy();
        }
        ProxyOptions::Custom {
            http,
            https,
            proxy_bypass,
        } => {
            use reqwest::{NoProxy, Proxy};

            let no_proxy = proxy_bypass.as_deref().and_then(NoProxy::from_string);
            if let Some(Ok(proxy_http)) = http.as_deref().map(Proxy::http) {
                builder = builder.proxy(proxy_http.no_proxy(no_proxy.clone()));
            }
            if let Some(Ok(proxy_https)) = https.as_deref().map(Proxy::https) {
                builder = builder.proxy(proxy_https.no_proxy(no_proxy));
            }
        }
    }
    builder = builder.redirect(if options.follow_redirects {
        reqwest::redirect::Policy::default()
    } else {
        reqwest::redirect::Policy::none()
    });
    #[cfg(any(
        feature = "default-tls",
        feature = "native-tls",
        feature = "rustls-tls-minimal",
    ))]
    {
        builder = builder.danger_accept_invalid_certs(options.ignore_certificate_errors);
    }

    if let Some(timeout) = options.request_timeout {
        builder = builder.timeout(timeout);
    }
    Ok(builder)
}
