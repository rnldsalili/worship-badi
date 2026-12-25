//! WinHTTP: the system's proxy, certificates and TLS.
use super::fetch::{Event, FetchError, LONGEST, PATIENCE, USER_AGENT, address, collect, status};
use std::ffi::c_void;
use std::sync::mpsc::{Sender, channel};
use windows::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_NAME_NOT_RESOLVED, ERROR_WINHTTP_SECURE_CHANNEL_ERROR, ERROR_WINHTTP_SECURE_FAILURE,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::core::{Error, HRESULT, HSTRING, PCWSTR, w};

struct Handle(*mut c_void);

impl Handle {
    fn of(handle: *mut c_void) -> Result<Handle, FetchError> {
        if handle.is_null() { Err(failure(Error::from_thread())) } else { Ok(Handle(handle)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle WinHTTP gave, closed once.
        _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn failure(error: Error) -> FetchError {
    let is = |code: u32| error.code() == HRESULT::from_win32(code);
    if is(ERROR_WINHTTP_NAME_NOT_RESOLVED) {
        FetchError::Offline
    } else if is(ERROR_WINHTTP_SECURE_FAILURE) || is(ERROR_WINHTTP_SECURE_CHANNEL_ERROR) {
        FetchError::Insecure(error.to_string())
    } else {
        FetchError::Unreachable(error.to_string())
    }
}

/// Blocks. At most `size` bytes. A thread of its own waits for WinHTTP, whose calls nothing can interrupt: after a
/// cancel it ends at its next timeout or byte.
pub fn fetch(url: &str, size: usize, progress: &mut dyn FnMut(usize) -> bool) -> Result<Vec<u8>, FetchError> {
    let (tell, events) = channel();
    let url = url.to_string();
    std::thread::Builder::new()
        .name("download".into())
        .spawn(move || {
            let end = request(&url, &tell);
            _ = tell.send(Event::End(end));
        })
        .map_err(|e| FetchError::Unreachable(e.to_string()))?;
    collect(&events, size, progress)
}

fn request(url: &str, tell: &Sender<Event>) -> Result<(), FetchError> {
    let at = address(url).ok_or_else(|| FetchError::Unreachable(format!("{url} is no address")))?;
    let started = std::time::Instant::now();
    let wait = PATIENCE as i32 * 1000;
    let flags = if at.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
    let (agent, host, path) = (HSTRING::from(USER_AGENT), HSTRING::from(at.host), HSTRING::from(at.path));
    let headers: Vec<u16> = "Accept: */*\r\nAccept-Encoding: identity\r\n".encode_utf16().collect();
    let off = (WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS).to_ne_bytes();
    // SAFETY: each handle outlives what is made from it (dropped in reverse order); the strings are NUL-terminated and
    // live, the buffers as long as said.
    unsafe {
        let session = Handle::of(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, wait, wait, wait, wait).map_err(failure)?;
        let connection = Handle::of(WinHttpConnect(session.0, &host, at.port, 0))?;
        let no_types = std::ptr::null();
        let request =
            Handle::of(WinHttpOpenRequest(connection.0, w!("GET"), &path, PCWSTR::null(), PCWSTR::null(), no_types, flags))?;
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off)).map_err(failure)?;
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0).map_err(failure)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(failure)?;
        let (mut code, mut len) = (0u32, size_of::<u32>() as u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let into = Some((&raw mut code).cast());
        WinHttpQueryHeaders(request.0, what, PCWSTR::null(), into, &mut len, std::ptr::null_mut()).map_err(failure)?;
        status(code)?;
        let mut buffer = vec![0u8; 8 << 10];
        while started.elapsed().as_secs() < u64::from(LONGEST) {
            // Waits for the next bytes; a read alone waits until its buffer is full. Only a read tells the end.
            let (mut here, mut read) = (0u32, 0u32);
            WinHttpQueryDataAvailable(request.0, &mut here).map_err(failure)?;
            let ask = here.clamp(1, buffer.len() as u32);
            WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), ask, &mut read).map_err(failure)?;
            // Over, or nobody listens any more.
            if read == 0 || tell.send(Event::Data(buffer[..read as usize].to_vec())).is_err() {
                return Ok(());
            }
        }
        Err(FetchError::Unreachable("it took too long".into()))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_downloader_behaves() {
        super::super::fetch::tests::behaves(super::fetch);
    }
}
