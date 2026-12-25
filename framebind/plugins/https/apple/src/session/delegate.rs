//! The session's delegate (design 4.3): one object of the class `FramebindHttpsDelegate`, whose
//! methods run on the half's serial queue and hand each task's events to its call's state.
//!
//! Every method runs its own code inside [`guarded`], so a panic never unwinds into the
//! platform's frames, and calls its completion handler exactly once, on the panic path too,
//! with the answer that cancels: the task then ends with the cancel code and, with no reason
//! recorded, the call answers code 4. `redirect` and `cache` run no code of their own but the
//! handler's call with nil, so they have nothing to guard; `completed` takes the task out of
//! the map outside the guard, since that step cannot panic (the lock recovers from poison) and
//! the call's end must not be lost.
//!
//! An HTTP authentication challenge (a server's 401, a proxy's 407) is cancelled: any other
//! answer makes the platform send the request a second time, body included (observed on macOS
//! 27.3), and the half sends a request once. The challenge's failure response, its status and
//! kept headers with an empty body, is the call's answer.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::Arc;

use block2::{DynBlock, StackBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{
    NSCachedURLResponse, NSData, NSError, NSHTTPURLResponse, NSRange, NSString,
    NSURLAuthenticationChallenge, NSURLAuthenticationMethodServerTrust, NSURLCredential,
    NSURLErrorDomain, NSURLProtectionSpace, NSURLRequest, NSURLResponse, NSURLSession,
    NSURLSessionAuthChallengeDisposition, NSURLSessionDataDelegate, NSURLSessionDataTask,
    NSURLSessionDelegate, NSURLSessionResponseDisposition, NSURLSessionTask,
    NSURLSessionTaskDelegate,
};
use zeroize::Zeroizing;

use super::{Shared, Trust, guarded, same_text};
use crate::engine::{Disposition, Flow, TaskEnd};

/// A challenge's answer: the disposition, and the credential `UseCredential` names.
type ChallengeAnswer = (
    NSURLSessionAuthChallengeDisposition,
    Option<Retained<NSURLCredential>>,
);

define_class!(
    // SAFETY: `NSObject` asks nothing of a subclass. `Delegate` does not implement `Drop`; its
    // ivar is an `Arc`, dropped after the object, and no method reads it during `dealloc`.
    #[unsafe(super(NSObject))]
    #[name = "FramebindHttpsDelegate"]
    #[ivars = Arc<Shared>]
    pub(super) struct Delegate;

    // SAFETY: `NSObjectProtocol` asks nothing more of a subclass of `NSObject`.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: every method of the protocol is optional; the session-level challenge is not
    // implemented, so the task-level one below answers every challenge.
    unsafe impl NSURLSessionDelegate for Delegate {}

    // SAFETY: each selector's argument and result types are the ones `NSURLSession.h` declares
    // for it, as `objc2-foundation`'s protocol binds them. Each completion handler is called
    // once, on the delegate queue, before the method returns.
    unsafe impl NSURLSessionTaskDelegate for Delegate {
        /// A redirect is not followed: the 3xx and its body are the answer.
        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        fn redirect(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionTask,
            _response: &NSHTTPURLResponse,
            _request: &NSURLRequest,
            handler: &DynBlock<dyn Fn(*mut NSURLRequest)>,
        ) {
            handler.call((ptr::null_mut(),));
        }

        /// Server trust: the system's evaluation, or the test-only trust for its one server. An
        /// HTTP challenge (Basic, Digest, NTLM, Negotiate; a server's 401 or a proxy's 407) is
        /// cancelled, and its failure response is the call's answer; a challenge with no HTTP
        /// failure response (a client certificate) is refused.
        #[unsafe(method(URLSession:task:didReceiveChallenge:completionHandler:))]
        fn challenge(
            &self,
            _session: &NSURLSession,
            task: &NSURLSessionTask,
            challenge: &NSURLAuthenticationChallenge,
            handler: &DynBlock<
                dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential),
            >,
        ) {
            let (disposition, credential) = guarded(|| self.answer(task, challenge)).unwrap_or((
                NSURLSessionAuthChallengeDisposition::CancelAuthenticationChallenge,
                None,
            ));
            let credential = credential
                .as_ref()
                .map_or(ptr::null_mut(), |credential| Retained::as_ptr(credential).cast_mut());
            handler.call((disposition, credential));
        }

        /// The task's one end. The task leaves the map, then its call's state gets the end,
        /// which wakes the pool thread; a panic reading the error still ends the call.
        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn completed(
            &self,
            _session: &NSURLSession,
            task: &NSURLSessionTask,
            error: Option<&NSError>,
        ) {
            let end = guarded(|| end_of(error)).unwrap_or(TaskEnd::OtherError);
            // Outside the guard: the step cannot panic, and the call's end is never lost.
            if let Some(events) = self.ivars().take(identifier(task)) {
                events.complete(end);
            }
        }
    }

    // SAFETY: each selector's argument and result types are the ones `NSURLSession.h` declares
    // for it, as `objc2-foundation`'s protocol binds them. Each completion handler is called
    // once, on the delegate queue, before the method returns.
    unsafe impl NSURLSessionDataDelegate for Delegate {
        /// The response: the call's state makes the reply, or refuses it and cancels.
        #[unsafe(method(URLSession:dataTask:didReceiveResponse:completionHandler:))]
        fn response(
            &self,
            _session: &NSURLSession,
            task: &NSURLSessionDataTask,
            response: &NSURLResponse,
            handler: &DynBlock<dyn Fn(NSURLSessionResponseDisposition)>,
        ) {
            let disposition = guarded(|| self.respond(task, response))
                .unwrap_or(NSURLSessionResponseDisposition::Cancel);
            handler.call((disposition,));
        }

        /// A chunk of the body, after the platform undid any content encoding: each of its
        /// ranges goes to the call's state, and a refusal cancels the task.
        #[unsafe(method(URLSession:dataTask:didReceiveData:))]
        fn data(&self, _session: &NSURLSession, task: &NSURLSessionDataTask, data: &NSData) {
            if guarded(|| self.push(task, data)) != Some(Flow::Continue) {
                task.cancel();
            }
        }

        /// Not reached with no cache; answered nil anyway, so nothing is cached.
        #[unsafe(method(URLSession:dataTask:willCacheResponse:completionHandler:))]
        fn cache(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionDataTask,
            _response: &NSCachedURLResponse,
            handler: &DynBlock<dyn Fn(*mut NSCachedURLResponse)>,
        ) {
            handler.call((ptr::null_mut(),));
        }
    }
);

impl Delegate {
    /// The delegate of a session whose tasks and trust are `shared`.
    pub(super) fn new(shared: Arc<Shared>) -> Retained<Delegate> {
        let this = Delegate::alloc().set_ivars(shared);
        // SAFETY: `init` is `NSObject`'s designated initializer, which takes nothing.
        unsafe { msg_send![super(this), init] }
    }

    /// The answer to `challenge` of `task`.
    fn answer(
        &self,
        task: &NSURLSessionTask,
        challenge: &NSURLAuthenticationChallenge,
    ) -> ChallengeAnswer {
        let space = challenge.protectionSpace();
        // SAFETY: a constant of Foundation's, set before any code of the app runs and never
        // changed.
        let server_trust = unsafe { NSURLAuthenticationMethodServerTrust };
        if same_text(&space.authenticationMethod(), server_trust) {
            return self.trust_answer(&space);
        }
        let failure = challenge.failureResponse();
        let Some(response) = failure
            .as_deref()
            .and_then(|failure| failure.downcast_ref::<NSHTTPURLResponse>())
        else {
            return (
                NSURLSessionAuthChallengeDisposition::RejectProtectionSpace,
                None,
            );
        };
        if let Some(events) = self.ivars().events(identifier(task)) {
            let status = i64::try_from(response.statusCode()).unwrap_or(i64::MAX);
            events.challenged(status, &mut header_of(response));
        }
        (
            NSURLSessionAuthChallengeDisposition::CancelAuthenticationChallenge,
            None,
        )
    }

    /// The answer to a server-trust challenge in `space`.
    #[cfg_attr(
        not(feature = "lab-anchor"),
        expect(unused_variables, reason = "only the test-only trust reads the space")
    )]
    fn trust_answer(&self, space: &NSURLProtectionSpace) -> ChallengeAnswer {
        match &*self.ivars().trust {
            Trust::System => (
                NSURLSessionAuthChallengeDisposition::PerformDefaultHandling,
                None,
            ),
            #[cfg(feature = "lab-anchor")]
            Trust::Anchor(anchor) => anchor.answer(space),
        }
    }

    /// The response of `task` handed to its call's state; `Cancel` for a task with no state or
    /// a response that is not HTTP, which then ends with the cancel code and answers 4.
    fn respond(
        &self,
        task: &NSURLSessionDataTask,
        response: &NSURLResponse,
    ) -> NSURLSessionResponseDisposition {
        let Some(events) = self.ivars().events(identifier(task)) else {
            return NSURLSessionResponseDisposition::Cancel;
        };
        let Some(response) = response.downcast_ref::<NSHTTPURLResponse>() else {
            return NSURLSessionResponseDisposition::Cancel;
        };
        let status = i64::try_from(response.statusCode()).unwrap_or(i64::MAX);
        let expected = response.expectedContentLength();
        match events.response(status, expected, &mut header_of(response)) {
            Disposition::Allow => NSURLSessionResponseDisposition::Allow,
            Disposition::Cancel => NSURLSessionResponseDisposition::Cancel,
        }
    }

    /// Hands each range of `data` to the state of `task`, as long as it answers `Continue`; the
    /// data may be in several ranges.
    fn push(&self, task: &NSURLSessionDataTask, data: &NSData) -> Flow {
        let Some(events) = self.ivars().events(identifier(task)) else {
            return Flow::Cancel;
        };
        let flow = Cell::new(Flow::Continue);
        // The block runs inside Foundation's frame, so its own code is guarded too; a panic
        // there cancels, as a refusal does.
        let block = StackBlock::new(
            |bytes: NonNull<c_void>, range: NSRange, stop: NonNull<Bool>| {
                let pushed = guarded(|| {
                    // SAFETY: `enumerateByteRangesUsingBlock:` passes the start of one range and
                    // the range, whose `length` bytes from `bytes` stay valid and unchanged
                    // while the block runs; the slice does not outlive this call of the block.
                    let chunk = unsafe {
                        std::slice::from_raw_parts(bytes.as_ptr().cast::<u8>(), range.length)
                    };
                    events.body(chunk)
                });
                if pushed != Some(Flow::Continue) {
                    flow.set(Flow::Cancel);
                    // SAFETY: `stop` points at the enumeration's own flag, writable while the block
                    // runs; setting it ends the enumeration after this range.
                    unsafe { stop.as_ptr().write(Bool::YES) };
                }
            },
        );
        data.enumerateByteRangesUsingBlock(&block);
        flow.get()
    }
}

/// How a task ended, read from its error's domain and code only: the description and the user
/// info hold the failing URL.
fn end_of(error: Option<&NSError>) -> TaskEnd {
    let Some(error) = error else {
        return TaskEnd::Finished;
    };
    // SAFETY: a constant of Foundation's, set before any code of the app runs and never
    // changed.
    let url_domain = unsafe { NSURLErrorDomain };
    if same_text(&error.domain(), url_domain) {
        TaskEnd::UrlError(i64::try_from(error.code()).unwrap_or(i64::MIN))
    } else {
        TaskEnd::OtherError
    }
}

/// Reads one header of `response` by name, as the platform gives it: a header the server sent
/// twice reads as both values joined by `, `. Each value is held in a buffer that is wiped.
fn header_of(response: &NSHTTPURLResponse) -> impl FnMut(&str) -> Option<Zeroizing<String>> + '_ {
    |name: &str| {
        let value = response.valueForHTTPHeaderField(&NSString::from_str(name))?;
        Some(Zeroizing::new(value.to_string()))
    }
}

/// The task's identifier, the key of the task map.
fn identifier(task: &NSURLSessionTask) -> u64 {
    u64::try_from(task.taskIdentifier()).unwrap_or(u64::MAX)
}
