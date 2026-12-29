use std::sync::{Arc, Mutex};

use nyquest_interface::{Progress, ProgressReporter};

/// Tracks upload and download byte counts and reports complete snapshots.
///
/// Every report is a complete [`Progress`] snapshot containing both upload and
/// download counters. Intermediate notifications may be coalesced by the
/// consumer; this tracker simply reports the latest snapshot on each update.
pub(crate) struct ProgressTracker {
    reporter: Arc<dyn ProgressReporter>,
    state: Mutex<Progress>,
}

impl ProgressTracker {
    pub fn new(reporter: Arc<dyn ProgressReporter>, upload_total: Option<u64>) -> Arc<Self> {
        let tracker = Arc::new(Self {
            reporter,
            state: Mutex::new(Progress {
                uploaded: 0,
                upload_total,
                downloaded: 0,
                download_total: None,
            }),
        });
        tracker.report_current();
        tracker
    }

    fn report_current(&self) {
        let snapshot = *self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.reporter.report(snapshot);
    }

    pub fn set_download_total(&self, total: Option<u64>) {
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.download_total = total;
        }
        self.report_current();
    }

    pub fn add_uploaded(&self, n: u64) {
        if n == 0 {
            return;
        }
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.uploaded = state.uploaded.saturating_add(n);
        }
        self.report_current();
    }

    pub fn add_downloaded(&self, n: u64) {
        if n == 0 {
            return;
        }
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.downloaded = state.downloaded.saturating_add(n);
        }
        self.report_current();
    }
}

/// Computes the expected upload total for a request body, if known.
#[cfg(all(feature = "async", feature = "progress"))]
pub fn upload_total_for_async_body(body: &Option<nyquest_interface::r#async::Body>) -> Option<u64> {
    match body {
        None => None,
        Some(nyquest_interface::Body::Bytes { content, .. }) => {
            let len = content.len() as u64;
            if len == 0 {
                None
            } else {
                Some(len)
            }
        }
        Some(nyquest_interface::Body::Form { .. }) => None,
        #[cfg(feature = "multipart")]
        Some(nyquest_interface::Body::Multipart { .. }) => None,
        Some(nyquest_interface::Body::Stream { stream, .. }) => {
            #[cfg(feature = "async-stream")]
            {
                match stream {
                    nyquest_interface::r#async::BoxedStream::Sized { content_length, .. } => {
                        if *content_length == 0 {
                            None
                        } else {
                            Some(*content_length)
                        }
                    }
                    nyquest_interface::r#async::BoxedStream::Unsized { .. } => None,
                }
            }
            #[cfg(not(feature = "async-stream"))]
            {
                let _ = stream;
                None
            }
        }
    }
}

/// Computes the expected upload total for a blocking request body, if known.
#[cfg(all(feature = "blocking", feature = "progress"))]
pub fn upload_total_for_blocking_body(
    body: &Option<nyquest_interface::blocking::Body>,
) -> Option<u64> {
    match body {
        None => None,
        Some(nyquest_interface::Body::Bytes { content, .. }) => {
            let len = content.len() as u64;
            if len == 0 {
                None
            } else {
                Some(len)
            }
        }
        Some(nyquest_interface::Body::Form { .. }) => None,
        #[cfg(feature = "multipart")]
        Some(nyquest_interface::Body::Multipart { .. }) => None,
        Some(nyquest_interface::Body::Stream { stream, .. }) => {
            #[cfg(feature = "blocking-stream")]
            {
                match stream {
                    nyquest_interface::blocking::BoxedStream::Sized { content_length, .. } => {
                        if *content_length == 0 {
                            None
                        } else {
                            Some(*content_length)
                        }
                    }
                    nyquest_interface::blocking::BoxedStream::Unsized { .. } => None,
                }
            }
            #[cfg(not(feature = "blocking-stream"))]
            {
                let _ = stream;
                None
            }
        }
    }
}

/// Normalizes a content-length style total: zero means unknown.
pub fn normalize_total(total: u64) -> Option<u64> {
    if total == 0 {
        None
    } else {
        Some(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Collect {
        inner: Mutex<Vec<Progress>>,
    }

    impl ProgressReporter for Collect {
        fn report(&self, progress: Progress) {
            self.inner.lock().unwrap().push(progress);
        }
    }

    #[test]
    fn complete_snapshots() {
        let collect = Arc::new(Collect {
            inner: Mutex::new(vec![]),
        });
        let tracker = ProgressTracker::new(collect.clone(), Some(100));
        tracker.add_uploaded(40);
        tracker.set_download_total(Some(200));
        tracker.add_downloaded(10);
        let reports = collect.inner.lock().unwrap();
        assert!(!reports.is_empty());
        let last = reports.last().unwrap();
        assert_eq!(last.uploaded, 40);
        assert_eq!(last.upload_total, Some(100));
        assert_eq!(last.downloaded, 10);
        assert_eq!(last.download_total, Some(200));
    }

    #[test]
    fn zero_total_is_unknown() {
        assert_eq!(normalize_total(0), None);
        assert_eq!(normalize_total(10), Some(10));
    }
}
