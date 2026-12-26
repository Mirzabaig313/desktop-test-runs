//! The half's engine, all safe Rust, on every target: it takes a call off the channel, reads and
//! checks the request before any I/O, hands it to a [`Transfer`], which blocks until the request
//! ended, and answers the call once.
//!
//! A call blocks its pool thread until its transfer ends, so the host's pool, at most the half's
//! concurrency threads, bounds the transfers in flight. A cancel ([`Engine::cancel`]) and the
//! close ([`Engine::close`]) run on the host's control thread: each only sets the call's
//! [`Stop`], which wakes the running transfer where its client sleeps, and which that reads.
//!
//! No lock is held while code of a transfer runs.

mod exchange;

use std::fmt;
use std::sync::Arc;

use framebind_core::plugin::{HalfCall, PluginError};
use framebind_plugin_https::platform::{
    AllowedHosts, ErrorCode, RunningCalls, SEND, TaskSpec, accept,
};

pub(crate) use exchange::Exchange;
#[cfg(any(test, target_os = "linux", target_os = "windows"))]
pub(crate) use exchange::Flow;
#[cfg(any(test, target_os = "windows"))]
pub(crate) use exchange::MAX_RESPONSE_HEADER_BYTES;
#[cfg(not(test))]
use exchange::Stop;
#[cfg(test)]
pub(crate) use exchange::Stop;

/// The seam between the engine and the platform's HTTPS client, one per half.
///
/// `perform` runs on a pool thread, several at once, at most the half's concurrency; `close` on
/// the host's control thread, once.
pub(crate) trait Transfer: Send + Sync {
    /// Sends `task` and hands the response to `exchange` as it comes, until the request ended;
    /// it gives up soon after [`Exchange::should_stop`] says so or an entry point of `exchange`
    /// answers [`Flow::Abort`](exchange::Flow::Abort).
    ///
    /// # Errors
    ///
    /// The code of a request that got no complete response. The engine reads it only when
    /// `exchange` holds no reason of its own.
    fn perform(&self, task: &TaskSpec, exchange: &mut Exchange<'_>) -> Result<(), ErrorCode>;

    /// The host closed: lets go of what no running `perform` uses, and returns promptly.
    fn close(&self);
}

/// The platform's HTTPS client as the half found it when it was made; it holds for the half's
/// life.
pub(crate) enum Stack {
    /// It can be used.
    #[cfg_attr(
        not(any(test, target_os = "linux", target_os = "windows")),
        expect(dead_code, reason = "no client on this system")
    )]
    Ready(Arc<dyn Transfer>),
    /// `SSLKEYLOGFILE` was set when the half was made, so nothing was loaded: every call is
    /// answered code 7.
    #[cfg_attr(
        not(any(test, target_os = "linux")),
        expect(dead_code, reason = "only Linux's client reads the variable")
    )]
    KeyLog,
    /// There is none: every call is answered `PluginError::Missing`.
    #[cfg_attr(
        all(not(test), target_os = "windows"),
        expect(dead_code, reason = "every Windows has WinHTTP")
    )]
    Missing,
}

/// Reads whether the process is set up to write its TLS keys to a file.
pub(crate) type KeyLogCheck = Box<dyn Fn() -> bool + Send + Sync>;

/// The half's engine: the platform's client and the calls that run.
pub(crate) struct Engine {
    stack: Stack,
    key_log_is_set: KeyLogCheck,
    calls: RunningCalls<Stop>,
}

impl Engine {
    pub(crate) fn new(stack: Stack, key_log_is_set: KeyLogCheck) -> Engine {
        Engine {
            stack,
            key_log_is_set,
            calls: RunningCalls::new(),
        }
    }

    /// Pool thread: runs `call` against `hosts` until its request ended, and answers it once.
    pub(crate) fn call(&self, hosts: &AllowedHosts, mut call: HalfCall) {
        if call.method() != SEND {
            return call.reply(Err(PluginError::UnknownMethod));
        }
        let transfer = match &self.stack {
            Stack::Ready(transfer) => transfer,
            Stack::KeyLog => return call.reply(Err(ErrorCode::PlatformStores.into())),
            Stack::Missing => return call.reply(Err(PluginError::Missing)),
        };
        // Read for each call: a TLS library can open the file at its first handshake, long after
        // the half was made.
        if (self.key_log_is_set)() {
            return call.reply(Err(ErrorCode::PlatformStores.into()));
        }
        let accepted = match accept(call.take_payload(), hosts) {
            Ok(accepted) => accepted,
            Err(code) => return call.reply(Err(code.into())),
        };
        let stop = Arc::new(Stop::default());
        let Some(_entry) = self.calls.register(call.id(), &stop) else {
            return call.reply(Err(ErrorCode::Io.into()));
        };
        // After the entry is there, so a cancel that came before it is seen here and a later one
        // finds the entry.
        if call.is_cancelled() {
            return;
        }
        let mut exchange = Exchange::new(&accepted.kept, accepted.cap, &stop);
        let ended = transfer.perform(&accepted.task, &mut exchange);
        let reply = exchange.finish(ended);
        drop(accepted);
        match reply {
            // Dropped unanswered, and the reply wiped with its writer.
            _ if call.is_cancelled() => {}
            Ok(writer) => call.reply(Ok(writer.finish())),
            Err(code) => call.reply(Err(code.into())),
        }
    }

    /// Control thread: Rust cancelled call `id`. A call not in the table sees its own flag, which
    /// the host set before this ran.
    pub(crate) fn cancel(&self, id: u64) {
        if let Some(stop) = self.calls.get(id) {
            stop.set();
        }
    }

    /// Control thread, once: the host closed. Every running call stops, and a later one sends
    /// nothing.
    pub(crate) fn close(&self) {
        self.calls.close().iter().for_each(|stop| stop.set());
        if let Stack::Ready(transfer) = &self.stack {
            transfer.close();
        }
    }
}

/// The running count; never a request.
impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine")
            .field("running", &self.calls)
            .finish_non_exhaustive()
    }
}
