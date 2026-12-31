/// Cumulative upload and download progress for an HTTP request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    /// Number of bytes uploaded so far.
    pub uploaded: u64,
    /// Expected upload size in bytes, or `None` if unknown.
    pub upload_total: Option<u64>,
    /// Number of bytes downloaded so far.
    pub downloaded: u64,
    /// Expected download size in bytes, or `None` if unknown.
    pub download_total: Option<u64>,
}

#[cfg(any(feature = "async", feature = "blocking"))]
impl Progress {
    pub(crate) fn from_interface(value: nyquest_interface::Progress) -> Self {
        Self {
            uploaded: value.uploaded,
            upload_total: value.upload_total,
            downloaded: value.downloaded,
            download_total: value.download_total,
        }
    }
}
