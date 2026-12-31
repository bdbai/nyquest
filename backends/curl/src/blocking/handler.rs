#[cfg(feature = "progress")]
use std::sync::Arc;

use curl::easy::{ReadError, SeekResult, WriteError};

#[cfg(feature = "progress")]
use crate::progress::make_progress;
use crate::{curl_ng::easy::EasyCallback, state::RequestState};
#[cfg(feature = "blocking-stream")]
use nyquest_interface::blocking::BoxedStream;
#[cfg(feature = "progress")]
use nyquest_interface::ProgressReporter;

#[derive(Default)]
pub struct BlockingHandler {
    pub(super) state: RequestState,
    #[cfg(feature = "blocking-stream")]
    body_stream: Option<BoxedStream>,
    #[cfg(feature = "progress")]
    chunked_uploaded: Option<u64>,
    #[cfg(feature = "progress")]
    progress: Option<Arc<dyn ProgressReporter>>,
}

impl BlockingHandler {
    #[cfg(feature = "blocking-stream")]
    pub fn set_body_stream(&mut self, body_stream: BoxedStream) {
        #[cfg(feature = "progress")]
        if matches!(body_stream, BoxedStream::Unsized { .. }) {
            self.chunked_uploaded = Some(0);
        }
        self.body_stream = Some(body_stream);
    }

    #[cfg(feature = "progress")]
    pub fn set_progress(&mut self, progress: Option<Arc<dyn ProgressReporter>>) {
        self.progress = progress;
    }
}

impl EasyCallback for BlockingHandler {
    fn write(&mut self, data: &[u8]) -> Result<usize, WriteError> {
        self.state.write_data(data);
        Ok(data.len())
    }

    fn header(&mut self, data: &[u8]) -> bool {
        self.state.push_header_data(data);
        true
    }

    #[cfg(feature = "blocking-stream")]
    fn read(&mut self, data: &mut [u8]) -> Result<usize, ReadError> {
        use std::io::Read as _;

        let Some(stream) = &mut self.body_stream else {
            return Ok(0);
        };
        match stream.read(data) {
            Ok(n) => {
                #[cfg(feature = "progress")]
                if let Some(count) = &mut self.chunked_uploaded {
                    *count = count.saturating_add(n as u64);
                }
                Ok(n)
            }
            // FIXME: propagate IO errors
            Err(_e) => Err(ReadError::Abort),
        }
    }

    #[cfg(feature = "blocking-stream")]
    fn seek(&mut self, whence: std::io::SeekFrom) -> SeekResult {
        let Some(stream) = &mut self.body_stream else {
            return SeekResult::Fail;
        };
        let BoxedStream::Sized { stream, .. } = stream else {
            return SeekResult::CantSeek;
        };
        match stream.seek(whence) {
            Ok(_pos) => SeekResult::Ok,
            // FIXME: propagate IO errors
            Err(_e) => SeekResult::Fail,
        }
    }

    #[cfg(not(feature = "blocking-stream"))]
    fn read(&mut self, _data: &mut [u8]) -> Result<usize, ReadError> {
        Err(ReadError::Abort)
    }

    #[cfg(not(feature = "blocking-stream"))]
    fn seek(&mut self, _whence: std::io::SeekFrom) -> SeekResult {
        SeekResult::Fail
    }

    #[cfg(feature = "progress")]
    fn report_progress(&self, dltotal: i64, dlnow: i64, ultotal: i64, ulnow: i64) {
        if let Some(progress) = &self.progress {
            let mut snapshot = make_progress(dltotal, dlnow, ultotal, ulnow);
            // libcurl includes HTTP chunk framing in ulnow.
            if let Some(uploaded) = self.chunked_uploaded {
                snapshot.uploaded = uploaded;
            }
            progress.report(snapshot);
        }
    }
}
