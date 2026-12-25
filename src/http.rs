use crate::state::to_wide_null;
use std::ffi::c_void;
use std::sync::Arc;
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpError {
    Network,
    BodyTooLarge,
}

struct Handle(*mut c_void);

// WinHTTP session handles are thread-safe and designed to be shared across requests.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

pub struct HttpClient {
    session: Arc<Handle>,
}

impl HttpClient {
    pub fn new(timeouts_ms: [i32; 4]) -> Result<Self, HttpError> {
        unsafe {
            let agent = to_wide_null(concat!("Nuggety/", env!("CARGO_PKG_VERSION")));
            let session = Handle(WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ));
            if session.0.is_null() {
                return Err(HttpError::Network);
            }
            let _ = WinHttpSetTimeouts(
                session.0,
                timeouts_ms[0],
                timeouts_ms[1],
                timeouts_ms[2],
                timeouts_ms[3],
            );
            Ok(Self {
                session: Arc::new(session),
            })
        }
    }

    pub fn get(
        &self,
        host: &str,
        port: u16,
        path: &str,
        headers: Option<&str>,
    ) -> Result<Response, HttpError> {
        unsafe {
            let host_w = to_wide_null(host);
            let connection = Handle(WinHttpConnect(
                self.session.0,
                PCWSTR(host_w.as_ptr()),
                port,
                0,
            ));
            if connection.0.is_null() {
                return Err(HttpError::Network);
            }
            let verb = to_wide_null("GET");
            let path_w = to_wide_null(path);
            let request = Handle(WinHttpOpenRequest(
                connection.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ));
            if request.0.is_null() {
                return Err(HttpError::Network);
            }
            if let Some(headers) = headers {
                let headers_w = to_wide_null(headers);
                WinHttpAddRequestHeaders(
                    request.0,
                    &headers_w[..headers_w.len() - 1],
                    WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                )
                .map_err(|_| HttpError::Network)?;
            }
            WinHttpSendRequest(request.0, None, None, 0, 0, 0)
                .and_then(|_| WinHttpReceiveResponse(request.0, std::ptr::null_mut()))
                .map_err(|_| HttpError::Network)?;
            Ok(Response {
                request,
                _connection: connection,
                _session: self.session.clone(),
            })
        }
    }
}

pub struct Response {
    request: Handle,
    _connection: Handle,
    _session: Arc<Handle>,
}

impl Response {
    pub fn status_code(&self) -> Result<u32, HttpError> {
        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut _),
                &mut size,
                std::ptr::null_mut(),
            )
        }
        .map_err(|_| HttpError::Network)?;
        Ok(status)
    }

    pub fn content_length(&self) -> Option<u64> {
        let mut length = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut length as *mut u32 as *mut _),
                &mut size,
                std::ptr::null_mut(),
            )
        }
        .ok()
        .filter(|_| length > 0)
        .map(|_| length as u64)
    }

    /// Reads at most one available chunk. Returns zero when the response is complete.
    pub fn read_chunk(&self, buffer: &mut [u8]) -> Result<usize, HttpError> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let mut available = 0u32;
        unsafe { WinHttpQueryDataAvailable(self.request.0, &mut available) }
            .map_err(|_| HttpError::Network)?;
        if available == 0 {
            return Ok(0);
        }
        let requested = available.min(buffer.len().min(u32::MAX as usize) as u32);
        let mut read = 0u32;
        unsafe {
            WinHttpReadData(
                self.request.0,
                buffer.as_mut_ptr() as *mut _,
                requested,
                &mut read,
            )
        }
        .map_err(|_| HttpError::Network)?;
        Ok(read as usize)
    }

    pub fn read_body(&self, max_size: usize) -> Result<Vec<u8>, HttpError> {
        let mut body = Vec::with_capacity(4096.min(max_size));
        let mut chunk = [0u8; 8192];
        loop {
            let read = self.read_chunk(&mut chunk)?;
            if read == 0 {
                return Ok(body);
            }
            if body.len().saturating_add(read) > max_size {
                return Err(HttpError::BodyTooLarge);
            }
            body.extend_from_slice(&chunk[..read]);
        }
    }
}

pub fn get(
    host: &str,
    port: u16,
    path: &str,
    timeouts_ms: [i32; 4],
    headers: Option<&str>,
) -> Result<Response, HttpError> {
    HttpClient::new(timeouts_ms)?.get(host, port, path, headers)
}
