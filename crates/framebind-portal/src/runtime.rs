//! The runtime of a `zbus` connection: tasks that run only while [`Tasks::run`] is polled. The
//! socket is opened elsewhere (`crate::socket`), so `zbus` asks for tasks and timers alone.
//!
//! The runtime that `zbus` brings (`default-rt`, left off here) has a helper thread that runs a
//! connection whenever nobody else does. Here an idle connection does nothing, so no thread reads
//! what other programs send.

use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::pin::Pin;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use async_executor::Executor;
use async_io::Timer;
use zbus::runtime::traits::{PollIo, Runtime, TaskHandle};
use zbus::runtime::{Interest, IoSource};

/// The tasks of one connection. The last clone to drop ends them and closes the socket they hold.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tasks(Arc<Executor<'static>>);

impl Tasks {
    pub(crate) async fn run<T>(&self) -> T {
        loop {
            self.0.tick().await;
        }
    }

    pub(crate) async fn run_out(&self) {
        while !self.0.is_empty() {
            self.0.tick().await;
        }
    }

    /// Holds the tasks weakly: they hold the runtime.
    pub(crate) fn runtime(&self) -> TaskRuntime {
        TaskRuntime(Arc::downgrade(&self.0))
    }
}

pub(crate) struct TaskRuntime(Weak<Executor<'static>>);

impl Runtime for TaskRuntime {
    type RegisteredIoSource = NoSource;
    type Sleep = Sleep;
    type Task<T>
        = Task<T>
    where
        T: Send + 'static;

    fn register_io_source(&self, _source: IoSource) -> io::Result<NoSource> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn sleep(&self, duration: Duration) -> Sleep {
        Sleep(Timer::after(duration))
    }

    fn spawn<T>(&self, _name: &str, future: impl Future<Output = T> + Send + 'static) -> Task<T>
    where
        T: Send + 'static,
    {
        Task(self.0.upgrade().map(|tasks| tasks.spawn(future)))
    }

    async fn connect_tcp(&self, _address: SocketAddr) -> io::Result<IoSource> {
        Err(io::ErrorKind::Unsupported.into())
    }

    async fn connect_unix(&self, _path: &Path) -> io::Result<IoSource> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn spawn_process(
        &self,
        _command: Command,
        _stdin: Stdio,
        _stdout: Stdio,
        _stderr: Stdio,
    ) -> io::Result<Pin<Box<dyn Future<Output = io::Result<ExitStatus>> + Send + 'static>>> {
        // No address may name a program to run.
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Runs on the calling thread. `zbus` asks for it only for TCP, Windows and process hand-over,
    /// and none of them is used.
    fn spawn_blocking<T>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Pin<Box<dyn Future<Output = T> + Send + 'static>>
    where
        T: Send + 'static,
    {
        Box::pin(std::future::ready(work()))
    }
}

pub(crate) enum NoSource {}

impl PollIo for NoSource {
    fn poll_io<T>(
        &self,
        _cx: &mut Context<'_>,
        _interest: Interest,
        _operation: impl FnMut() -> io::Result<T>,
    ) -> Poll<io::Result<T>> {
        match *self {}
    }
}

pub(crate) struct Sleep(Timer);

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        Pin::new(&mut self.0).poll(cx).map(drop)
    }
}

pub(crate) struct Task<T>(Option<async_executor::Task<T>>);

impl<T> Future for Task<T> {
    type Output = io::Result<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<T>> {
        match &mut self.0 {
            Some(task) => Pin::new(task).poll(cx).map(Ok),
            None => Poll::Ready(Err(io::ErrorKind::NotConnected.into())),
        }
    }
}

impl<T: Send + 'static> TaskHandle<T> for Task<T> {
    fn detach(self) {
        if let Some(task) = self.0 {
            task.detach();
        }
    }
}
