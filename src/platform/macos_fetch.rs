//! NSURLSession: the system's proxy, certificates and TLS.
use super::fetch::{Event, FetchError, LONGEST, PATIENCE, USER_AGENT, collect, status};
use block2::DynBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread as _, DefinedClass as _, define_class, msg_send};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSString, NSURL, NSURLErrorDomain, NSURLRequest, NSURLResponse,
    NSURLSession, NSURLSessionConfiguration, NSURLSessionDataDelegate, NSURLSessionDataTask, NSURLSessionDelegate,
    NSURLSessionResponseDisposition, NSURLSessionTask, NSURLSessionTaskDelegate,
};
use std::sync::mpsc::{Sender, channel};

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and `Answer` has no `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = Sender<Event>]
    struct Answer;

    unsafe impl NSObjectProtocol for Answer {}

    unsafe impl NSURLSessionDelegate for Answer {}

    unsafe impl NSURLSessionTaskDelegate for Answer {
        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        fn redirected(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionTask,
            _response: &NSHTTPURLResponse,
            _request: &NSURLRequest,
            follow: &DynBlock<dyn Fn(*mut NSURLRequest)>,
        ) {
            // Not followed: the redirect itself is the answer, and `status` refuses it.
            follow.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn ended(&self, _session: &NSURLSession, _task: &NSURLSessionTask, error: Option<&NSError>) {
            self.tell(Event::End(error.map_or(Ok(()), |e| Err(failure(e)))));
        }
    }

    unsafe impl NSURLSessionDataDelegate for Answer {
        #[unsafe(method(URLSession:dataTask:didReceiveResponse:completionHandler:))]
        fn answered(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionDataTask,
            response: &NSURLResponse,
            go_on: &DynBlock<dyn Fn(NSURLSessionResponseDisposition)>,
        ) {
            let code = response.downcast_ref::<NSHTTPURLResponse>().map_or(0, |http| http.statusCode());
            go_on.call((match status(code as u32) {
                Ok(()) => NSURLSessionResponseDisposition::Allow,
                Err(e) => {
                    self.tell(Event::End(Err(e)));
                    NSURLSessionResponseDisposition::Cancel
                }
            },));
        }

        #[unsafe(method(URLSession:dataTask:didReceiveData:))]
        fn received(&self, _session: &NSURLSession, _task: &NSURLSessionDataTask, data: &NSData) {
            self.tell(Event::Data(data.to_vec()));
        }
    }
);

impl Answer {
    fn new(events: Sender<Event>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(events);
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }

    fn tell(&self, event: Event) {
        // Nobody listens once the download has ended.
        _ = self.ivars().send(event);
    }
}

fn failure(error: &NSError) -> FetchError {
    // SAFETY: an immutable framework constant.
    let of_url = &*error.domain() == unsafe { NSURLErrorDomain };
    let what = format!("{} ({})", error.localizedDescription(), error.code());
    match error.code() {
        // Not connected, roaming off, no data allowed; the host not found, its lookup failed.
        -1009 | -1018 | -1020 | -1003 | -1006 if of_url => FetchError::Offline,
        -1206..=-1200 if of_url => FetchError::Insecure(what),
        _ => FetchError::Unreachable(what),
    }
}

/// Blocks. At most `size` bytes.
pub fn fetch(url: &str, size: usize, progress: &mut dyn FnMut(usize) -> bool) -> Result<Vec<u8>, FetchError> {
    let (tell, events) = channel();
    let session = autoreleasepool(|_| {
        let bad = || FetchError::Unreachable(format!("{url} is no address"));
        let address = NSURL::URLWithString(&NSString::from_str(url)).ok_or_else(bad)?;
        let request = NSMutableURLRequest::requestWithURL(&address);
        // Said here, or the system names the user's languages. Compressed on the way, the file would arrive unpacked.
        let headers = [("User-Agent", USER_AGENT), ("Accept", "*/*"), ("Accept-Language", "*"), ("Accept-Encoding", "identity")];
        for (name, value) in headers {
            request.setValue_forHTTPHeaderField(Some(&NSString::from_str(value)), &NSString::from_str(name));
        }
        let how = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        how.setHTTPShouldSetCookies(false);
        how.setHTTPCookieStorage(None);
        how.setURLCredentialStorage(None);
        how.setURLCache(None);
        how.setTimeoutIntervalForRequest(f64::from(PATIENCE));
        how.setTimeoutIntervalForResource(f64::from(LONGEST));
        let answer = Answer::new(tell);
        // SAFETY: no queue of ours: the session makes its own, which calls the delegate from one thread at a time.
        let session = unsafe {
            NSURLSession::sessionWithConfiguration_delegate_delegateQueue(&how, Some(ProtocolObject::from_ref(&*answer)), None)
        };
        session.dataTaskWithRequest(&request).resume();
        Ok(session)
    })?;
    let got = collect(&events, size, progress);
    // The session keeps its delegate, and itself, until this.
    session.invalidateAndCancel();
    got
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_macs_downloader_behaves() {
        super::super::fetch::tests::behaves(super::fetch);
    }
}
