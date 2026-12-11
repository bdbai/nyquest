use std::ffi::{c_char, c_int, CStr, CString};
use std::ptr::{null, null_mut, NonNull};

use crate::curl_ng::{CurlCodeContext, CurlString, WithCurlCodeContext};

pub(crate) const CURLUPART_URL: c_int = 0;
pub(crate) const CURLUPART_SCHEME: c_int = 1;
pub(crate) const CURLUPART_USER: c_int = 2;
pub(crate) const CURLUPART_PASSWORD: c_int = 3;
pub(crate) const CURLUPART_HOST: c_int = 5;
pub(crate) const CURLUPART_PORT: c_int = 6;
pub(crate) const CURLUPART_PATH: c_int = 7;
pub(crate) const CURLUPART_QUERY: c_int = 8;
pub(crate) const CURLUPART_FRAGMENT: c_int = 9;
#[cfg(feature = "cookies")]
const CURLU_DEFAULT_SCHEME: u32 = 1 << 2;
const CURLU_NON_SUPPORT_SCHEME: u32 = 1 << 3;
#[cfg(feature = "cookies")]
const CURLU_PUNYCODE: u32 = 1 << 12;
#[cfg(feature = "url")]
const CURLU_NO_DEFAULT_PORT: u32 = 1 << 1;
#[cfg(feature = "url")]
const CURLU_PUNYCODE_URL: u32 = 1 << 12;

/// `CURLUcode`, the error code type of the libcurl URL API
/// (`curl_url_set` / `curl_url_get`, see `curl/urlapi.h`).
///
/// `curl-sys 0.4` does not bind `CURLUcode`, so we define it here. Like all
/// libcurl API error enums it is a C `enum`, i.e. `c_int` on every platform.
/// This deliberately does *not* reuse `curl_sys::CURLcode` (the *easy* API
/// error code): that alias is platform-dependent (`c_uint` on non-MSVC,
/// `c_int` on MSVC), which is what made `code != curl_sys::CURLE_OK` fail
/// to compile on Linux/macOS while passing on Windows.
pub(crate) type CURLUcode = c_int;

// Error codes for the URL API that this module uses, from `curl/urlapi.h`
// (the full `CURLUcode` enum; `curl-sys` does not bind it).
#[cfg(feature = "url")]
pub(crate) const CURLUE_OK: CURLUcode = 0;
pub(crate) const CURLUE_MALFORMED_INPUT: CURLUcode = 3;

#[repr(C)]
struct CurlUrlHandle {
    _private: [u8; 0],
}

extern "C" {
    fn curl_url() -> *mut CurlUrlHandle;
    fn curl_url_cleanup(handle: *mut CurlUrlHandle);
    fn curl_url_dup(handle: *const CurlUrlHandle) -> *mut CurlUrlHandle;
    fn curl_url_set(
        handle: *mut CurlUrlHandle,
        part: c_int,
        content: *const c_char,
        flags: u32,
    ) -> CURLUcode;
    fn curl_url_get(
        handle: *const CurlUrlHandle,
        part: c_int,
        content: *mut *mut c_char,
        flags: u32,
    ) -> CURLUcode;
}

/// A `CURLU` handle in libcurl, for parsing URLs.
pub struct CurlUrl(NonNull<CurlUrlHandle>);

unsafe impl Send for CurlUrl {}
// The base handle is never mutated through `&self`: all mutation goes through
// `&mut self` on an owned (hence exclusive) handle, while `dup`/`get` only
// read. This makes sharing an immutable base across threads sound.
unsafe impl Sync for CurlUrl {}

impl Clone for CurlUrl {
    fn clone(&self) -> Self {
        self.duplicate()
    }
}

impl Drop for CurlUrl {
    fn drop(&mut self) {
        unsafe { curl_url_cleanup(self.0.as_ptr()) };
    }
}

impl CurlUrl {
    /// Parses `url`, applying a default scheme when it has none.
    #[cfg(feature = "cookies")]
    pub fn parse(url: &CStr) -> Result<Self, CurlCodeContext> {
        Self::parse_with_flags(url, CURLU_DEFAULT_SCHEME)
    }

    fn parse_with_flags(url: &CStr, flags: u32) -> Result<Self, CurlCodeContext> {
        let handle = unsafe { curl_url() };
        let handle = NonNull::new(handle).expect("failed to allocate a libcurl URL handle");
        let handle = Self(handle);
        unsafe { curl_url_set(handle.0.as_ptr(), CURLUPART_URL, url.as_ptr(), flags) }
            .with_easy_context("curl_url_set CURLUPART_URL")?;
        Ok(handle)
    }

    /// Parses a `base_url` for later per-request resolution.
    ///
    /// Unlike [`CurlUrl::parse`], no default scheme is applied so that a
    /// schemeless base fails fast instead of silently becoming `https://`.
    /// `CURLU_NON_SUPPORT_SCHEME` is set so that `ws://`/`wss://` (and other
    /// schemes libcurl has no protocol support for) are accepted.
    pub fn parse_base(url: &CStr) -> Result<Self, CurlCodeContext> {
        Self::parse_with_flags(url, CURLU_NON_SUPPORT_SCHEME)
    }

    /// Parses a standalone request URL (no base) for normalization.
    pub fn parse_request(url: &CStr) -> Result<Self, CurlCodeContext> {
        Self::parse_with_flags(url, CURLU_NON_SUPPORT_SCHEME)
    }

    fn duplicate(&self) -> Self {
        let handle = unsafe { curl_url_dup(self.0.as_ptr()) };
        Self(NonNull::new(handle).expect("failed to duplicate a libcurl URL handle"))
    }

    /// Resolves `relative` against `self` following RFC 3986, returning the
    /// resulting absolute URL.
    ///
    /// When `relative` is absolute, it replaces the base (per `curl_url_set`
    /// semantics for `CURLUPART_URL` on a populated handle).
    pub fn resolve(&self, relative: &CStr) -> Result<String, CurlCodeContext> {
        let mut duped = self.duplicate();
        duped.set_relative(relative)?;
        duped.get_url()
    }

    /// Resolves `relative` against a base handle, or parses it standalone
    /// when `base` is `None`.
    pub fn join(base: Option<&Self>, relative: &CStr) -> Result<String, CurlCodeContext> {
        match base {
            Some(base) => base.resolve(relative),
            None => Ok(Self::parse_request(relative)?.get_url()?),
        }
    }

    fn set_relative(&mut self, relative: &CStr) -> Result<(), CurlCodeContext> {
        unsafe {
            curl_url_set(
                self.0.as_ptr(),
                CURLUPART_URL,
                relative.as_ptr(),
                CURLU_NON_SUPPORT_SCHEME,
            )
        }
        .with_easy_context("curl_url_set CURLUPART_URL")?;
        Ok(())
    }

    /// Replaces the query with pre-encoded `query`, or removes it for `None`.
    ///
    /// `flags` is 0 so libcurl stores the content as-is: callers pass an
    /// already-encoded query (see `append_form_escaped`). A null content
    /// clears the part, per `curl_url_set` semantics.
    #[cfg(feature = "url")]
    pub fn set_query(&mut self, query: Option<&CStr>) -> Result<(), CurlCodeContext> {
        let content = query.map_or(null(), |q| q.as_ptr());
        unsafe { curl_url_set(self.0.as_ptr(), CURLUPART_QUERY, content, 0) }
            .with_easy_context("curl_url_set CURLUPART_QUERY")?;
        Ok(())
    }

    /// Removes the fragment, if any.
    #[cfg(feature = "url")]
    pub fn clear_fragment(&mut self) -> Result<(), CurlCodeContext> {
        unsafe { curl_url_set(self.0.as_ptr(), CURLUPART_FRAGMENT, null(), 0) }
            .with_easy_context("curl_url_set CURLUPART_FRAGMENT")?;
        Ok(())
    }

    /// Returns the full URL held by the handle.
    pub fn get_url(&self) -> Result<String, CurlCodeContext> {
        self.get(CURLUPART_URL, "curl_url_get CURLUPART_URL")
    }

    /// Returns the full URL without the default port, punycode-encoded when possible.
    #[cfg(feature = "url")]
    pub fn get_url_normalized(&self) -> Result<String, CurlCodeContext> {
        match self.get_with_flags(
            CURLUPART_URL,
            CURLU_NO_DEFAULT_PORT | CURLU_PUNYCODE_URL,
            "curl_url_get CURLUPART_URL",
        ) {
            Ok(url) => Ok(url),
            Err(_) => {
                // Fall back when the libcurl build lacks IDN support: the
                // PUNYCODE bit makes get fail for IDN hosts on such builds.
                self.get_with_flags(
                    CURLUPART_URL,
                    CURLU_NO_DEFAULT_PORT,
                    "curl_url_get CURLUPART_URL",
                )
            }
        }
    }

    /// Returns an optional part, preserving empty (`Some("")`) vs missing (`None`).
    ///
    /// Missing parts (non-`CURLUE_OK` or null) map to `None`; present-but-empty
    /// parts (e.g. `?` with nothing after it) map to `Some("")` so callers can
    /// distinguish them instead of coalescing empty into `None`.
    #[cfg(feature = "url")]
    pub fn get_optional(
        &self,
        part: c_int,
        context: &'static str,
    ) -> Result<Option<String>, CurlCodeContext> {
        let mut value = null_mut();
        let code = unsafe { curl_url_get(self.0.as_ptr(), part, &mut value, 0) };
        if code != CURLUE_OK {
            return Ok(None);
        }
        if value.is_null() {
            return Ok(None);
        }
        let value = unsafe { CurlString::from_raw(value) };
        let Some(value) = value else {
            return Ok(None);
        };
        let s = value.as_cstr().to_string_lossy().into_owned();
        // Silence unused-context warning in release; context is for debugging.
        let _ = context;
        Ok(Some(s))
    }

    /// Returns the host, punycode-encoded when possible.
    #[cfg(feature = "url")]
    pub fn host_puny(&self) -> Result<String, CurlCodeContext> {
        match self.get_with_flags(
            CURLUPART_HOST,
            CURLU_PUNYCODE_URL,
            "curl_url_get CURLUPART_HOST",
        ) {
            Ok(host) => Ok(host),
            Err(_) => self.get(CURLUPART_HOST, "curl_url_get CURLUPART_HOST"),
        }
    }

    fn get(&self, part: c_int, context: &'static str) -> Result<String, CurlCodeContext> {
        self.get_with_flags(part, 0, context)
    }

    fn get_with_flags(
        &self,
        part: c_int,
        flags: u32,
        context: &'static str,
    ) -> Result<String, CurlCodeContext> {
        let mut value = null_mut();
        unsafe { curl_url_get(self.0.as_ptr(), part, &mut value, flags) }
            .with_easy_context(context)?;
        if value.is_null() {
            // `curl_url_get` reported success but returned no string; fabricate
            // a URL-API error rather than an easy-API one (`CURLE_*` lives in
            // a different enum).
            return Err(CURLUE_MALFORMED_INPUT
                .with_easy_context(context)
                .unwrap_err());
        }
        let value = unsafe { CurlString::from_raw(value) };
        let Some(value) = value else {
            return Err(CURLUE_MALFORMED_INPUT
                .with_easy_context(context)
                .unwrap_err());
        };
        Ok(value.as_cstr().to_string_lossy().into_owned())
    }

    /// Returns the scheme of the URL, e.g. `https`.
    ///
    /// Always available: request routing (`is_secure_url`) and WebSocket
    /// scheme mapping also go through `CURLU` instead of string prefix checks.
    pub fn scheme(&self) -> Result<String, CurlCodeContext> {
        self.get(CURLUPART_SCHEME, "curl_url_get CURLUPART_SCHEME")
    }

    /// Sets the scheme of the URL (e.g. `ws`), keeping the rest untouched.
    ///
    /// `CURLU_NON_SUPPORT_SCHEME` is set so `ws`/`wss` (which libcurl has no
    /// protocol support for) are accepted, mirroring `parse_base`.
    #[cfg(any(feature = "async-ws", feature = "blocking-ws"))]
    pub fn set_scheme(&mut self, scheme: &CStr) -> Result<(), CurlCodeContext> {
        unsafe {
            curl_url_set(
                self.0.as_ptr(),
                CURLUPART_SCHEME,
                scheme.as_ptr(),
                CURLU_NON_SUPPORT_SCHEME,
            )
        }
        .with_easy_context("curl_url_set CURLUPART_SCHEME")?;
        Ok(())
    }

    /// Returns the host of the URL, without port.
    ///
    /// The host is normalized to punycode via `CURLU_PUNYCODE` so that IDNA
    /// domains (e.g. `münchen.de` vs `xn--mnchen-3ya.de`) compare consistently
    /// in cookie domain matching. Falls back to the raw host when the libcurl
    /// build lacks IDN support.
    #[cfg(feature = "cookies")]
    pub fn host(&self) -> Result<String, CurlCodeContext> {
        match self.get_with_flags(
            CURLUPART_HOST,
            CURLU_PUNYCODE,
            "curl_url_get CURLUPART_HOST",
        ) {
            Ok(host) => Ok(host),
            Err(_) => self.get(CURLUPART_HOST, "curl_url_get CURLUPART_HOST"),
        }
    }

    /// Returns the path of the URL.
    #[cfg(feature = "cookies")]
    pub fn path(&self) -> Result<String, CurlCodeContext> {
        self.get(CURLUPART_PATH, "curl_url_get CURLUPART_PATH")
    }
}

/// Fabricates a URL-API error for failures that carry no libcurl code
/// (interior NUL bytes, unparsable ports).
///
/// Shared by the request-path (`url`) and `url`-feature (`url_backend`)
/// helpers so the `map_err` closure is written once.
pub(crate) fn invalid_ctx(context: &'static str) -> CurlCodeContext {
    CURLUE_MALFORMED_INPUT
        .with_easy_context(context)
        .unwrap_err()
}

/// `CString::new` with URL-API error mapping.
pub(crate) fn cstring(s: &str) -> Result<CString, CurlCodeContext> {
    CString::new(s).map_err(|_| invalid_ctx("CString::new"))
}
