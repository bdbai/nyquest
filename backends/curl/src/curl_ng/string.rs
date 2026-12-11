use std::ffi::{c_char, CStr};
use std::ptr::NonNull;
use std::slice;
use std::sync::OnceLock;

/// Owned string allocated by libcurl, freed with `curl_free`.
///
/// Consolidates the ad-hoc `CurlString` helpers previously duplicated across
/// `curl_ng::url`, `url`, and `url_backend`. All pointers handed out by
/// libcurl string APIs (`curl_url_get`, `curl_easy_escape`,
/// `curl_easy_unescape`) must be released with `curl_free`, not `free` or
/// `curl_slist_free_all`, hence a dedicated owner separate from
/// [`super::list::CurlStringList`].
pub struct CurlString(NonNull<c_char>);

unsafe impl Send for CurlString {}
unsafe impl Sync for CurlString {}

impl CurlString {
    /// Takes ownership of a libcurl-allocated string, or `None` for null.
    ///
    /// # Safety
    ///
    /// `ptr` must be either null or point to a nul-terminated string
    /// allocated by libcurl that may be released with `curl_free`.
    /// The nul-termination is load-bearing: [`CurlString::as_cstr`] and
    /// [`CurlString::as_bytes`] read up to the first nul, so a non-terminated
    /// buffer would make those accessors undefined behavior. All three
    /// producing APIs (`curl_url_get`, `curl_easy_escape`,
    /// `curl_easy_unescape`) guarantee nul-termination, so wrappers around
    /// them uphold this invariant.
    pub unsafe fn from_raw(ptr: *mut c_char) -> Option<Self> {
        NonNull::new(ptr).map(Self)
    }

    /// Borrows the pointer as a nul-terminated string.
    ///
    /// Sound because [`CurlString::from_raw`] requires nul-termination, the
    /// allocation outlives `&self`, and libcurl never mutates the buffer
    /// behind our back after handing it out.
    ///
    /// Note: for buffers holding interior nuls (possible from
    /// `curl_easy_unescape` when the input contains `%00`) this view stops at
    /// the first nul. Use [`CurlString::as_bytes_with_len`] with the
    /// libcurl-reported length for the full payload.
    pub fn as_cstr(&self) -> &CStr {
        unsafe { CStr::from_ptr(self.0.as_ptr()) }
    }

    /// Borrows the pointer as nul-terminated bytes (without the trailing nul).
    ///
    /// Same soundness contract as [`CurlString::as_cstr`].
    pub fn as_bytes(&self) -> &[u8] {
        self.as_cstr().to_bytes()
    }

    /// Borrows `len` bytes starting at the pointer (may contain interior nuls).
    ///
    /// # Safety
    ///
    /// The caller must guarantee that the allocation holds at least `len`
    /// readable bytes. Unlike [`CurlString::as_bytes`], the length is not
    /// derived from the allocation itself, so an over-long `len` would read
    /// out of bounds. In practice only ever pass the `out_len` that
    /// `curl_easy_unescape` reported for this same pointer (see
    /// [`easy_unescape`], which bundles the two so callers cannot mix them
    /// up).
    pub unsafe fn as_bytes_with_len(&self, len: usize) -> &[u8] {
        unsafe { slice::from_raw_parts(self.0.as_ptr() as *const u8, len) }
    }
}

impl Drop for CurlString {
    fn drop(&mut self) {
        unsafe { curl_sys::curl_free(self.0.as_ptr() as _) };
    }
}

/// Numeric libcurl version as `0xMMmmPP` (e.g. 7.82.0 is `0x075200`).
fn libcurl_version_num() -> u32 {
    static CACHE: OnceLock<u32> = OnceLock::new();
    *CACHE.get_or_init(|| curl::Version::get().version_num())
}

/// First version where the `CURL *` parameter of `curl_easy_escape` and
/// `curl_easy_unescape` is ignored (previously TPF character conversion).
const HANDLE_IGNORED_SINCE: u32 = 0x07_52_00; // 7.82.0

/// Returns a temporary easy handle when the linked libcurl still needs one
/// for escaping, or `None` when a null handle can be passed.
fn temp_handle_if_needed() -> Option<super::easy::RawEasy> {
    if libcurl_version_num() >= HANDLE_IGNORED_SINCE {
        None
    } else {
        // `RawEasy::new` panics on allocation failure, matching the OOM
        // policy of the other `curl_ng` handles.
        Some(super::easy::RawEasy::new())
    }
}

/// Wraps `curl_easy_escape`.
///
/// Returns `None` for empty input (libcurl returns null for those since
/// 7.71.0) or on allocation failure. Callers must early-return empty strings
/// before calling; a `None` after non-empty input means OOM.
pub fn easy_escape(input: &[u8]) -> Option<CurlString> {
    if input.is_empty() {
        return None;
    }
    let len = i32::try_from(input.len()).ok()?;
    let temp = temp_handle_if_needed();
    let handle = temp
        .as_ref()
        .map(|h| h.raw())
        .unwrap_or(std::ptr::null_mut());
    // `input` is non-empty, so `as_ptr` is valid for `len` reads, and `temp`
    // is still alive for the duration of the call.
    let ptr = unsafe { curl_sys::curl_easy_escape(handle, input.as_ptr() as _, len) };
    // Keep `temp` alive through the call.
    drop(temp);
    unsafe { CurlString::from_raw(ptr) }
}

/// Wraps `curl_easy_unescape`, also returning the decoded length.
///
/// The length is bundled with the string so callers feed exactly the
/// libcurl-reported length back into
/// [`CurlString::as_bytes_with_len`]. The payload may contain interior nuls
/// (`%00` decodes to `\0`), which is why the length is needed at all.
///
/// Same empty/`None` contract as [`easy_escape`]: empty input yields `None`,
/// so callers must handle empty strings up front.
pub fn easy_unescape(input: &[u8]) -> Option<(CurlString, usize)> {
    if input.is_empty() {
        return None;
    }
    let len = i32::try_from(input.len()).ok()?;
    let temp = temp_handle_if_needed();
    let handle = temp
        .as_ref()
        .map(|h| h.raw())
        .unwrap_or(std::ptr::null_mut());
    let mut out_len = 0;
    // Same validity argument as in `easy_escape`.
    let ptr =
        unsafe { curl_sys::curl_easy_unescape(handle, input.as_ptr() as _, len, &mut out_len) };
    drop(temp);
    // Build the owner first so a (practically impossible) negative `out_len`
    // still frees the allocation on the `?` early return instead of leaking.
    let string = unsafe { CurlString::from_raw(ptr) }?;
    // `out_len` is `c_int`; negative values are impossible on success, and a
    // non-negative `c_int` always fits in `usize` on supported targets.
    let out_len = usize::try_from(out_len).ok()?;
    Some((string, out_len))
}
