//! The Unix socket of a connection, in place of `zbus`'s own.
//!
//! `zbus`'s own socket reads ahead into a buffer that lives as long as the connection, so a secret
//! that came over it stays there until it is overwritten. With this one `zbus` reads each message
//! into its own block, which is freed with the message (`ReadHalf::receive_message`). File
//! descriptors are not passed.

use std::ffi::OsString;
use std::io;
use std::net::Shutdown;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_io::{Async, Timer};
use futures_lite::{AsyncReadExt, AsyncWriteExt};
use zbus::address::transport::UnixSocket;
use zbus::connection::socket::{ReadHalf, Socket, Split, WriteHalf};
use zbus::export::async_trait::async_trait;

#[cfg(test)]
mod tests;

/// How long to wait before connecting again to a bus whose queue of new connections is full.
const FULL_QUEUE_WAIT: Duration = Duration::from_millis(10);

#[derive(Debug)]
pub(crate) struct BusSocket(Arc<Async<UnixStream>>);

#[derive(Debug)]
pub(crate) struct Writer {
    socket: Arc<Async<UnixStream>>,
    greeting: Greeting,
}

/// How far the D-Bus greeting is.
///
/// `zbus` hands over the whole greeting and the first call at once. The client has to wait for the
/// bus's answer to the first line, and `xdg-dbus-proxy` before 0.1.6, the filter of a Flatpak
/// sandbox, closes the connection of one that does not. So the rest is held back until the bus has
/// answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Greeting {
    FirstLine,
    /// The bus has not answered the first line.
    Unanswered,
    Over,
}

impl BusSocket {
    pub(crate) async fn connect(socket: &UnixSocket) -> io::Result<BusSocket> {
        let path = match socket {
            UnixSocket::File(path) => path.clone(),
            // `async-io` takes a path that begins with a zero byte for an abstract name.
            UnixSocket::Abstract(name) => {
                let mut path = vec![0];
                path.extend(name.as_bytes());
                PathBuf::from(OsString::from_vec(path))
            }
            // The other kinds name a folder where a bus makes its socket.
            _ => return Err(io::ErrorKind::NotFound.into()),
        };
        loop {
            match Async::<UnixStream>::connect(&path).await {
                // The queue of new connections is full: the kernel said "try again", and `async-io`
                // then found no peer. Every other failure has another error.
                Err(error) if error.kind() == io::ErrorKind::NotConnected => {
                    Timer::after(FULL_QUEUE_WAIT).await;
                }
                connected => return Ok(BusSocket(Arc::new(connected?))),
            }
        }
    }
}

impl Socket for BusSocket {
    type ReadHalf = BusSocket;
    type WriteHalf = Writer;

    fn split(self) -> Split<BusSocket, Writer> {
        let writer = Writer {
            socket: Arc::clone(&self.0),
            greeting: Greeting::FirstLine,
        };
        Split::new(self, writer)
    }
}

#[async_trait]
impl ReadHalf for BusSocket {
    async fn recvmsg(&mut self, buffer: &mut [u8]) -> io::Result<(usize, Vec<OwnedFd>)> {
        let len = (&*self.0).read(buffer).await?;
        Ok((len, Vec::new()))
    }
}

#[async_trait]
impl WriteHalf for Writer {
    async fn sendmsg(&mut self, buffer: &[u8], _: &[BorrowedFd<'_>]) -> io::Result<usize> {
        let mut part = buffer;
        if self.greeting == Greeting::FirstLine {
            const LINE_END: &[u8] = b"\r\n";
            let mut pairs = buffer.windows(LINE_END.len());
            if let Some(at) = pairs.position(|pair| pair == LINE_END) {
                part = &buffer[..at + LINE_END.len()];
            }
        } else if self.greeting == Greeting::Unanswered {
            // Only waits for the answer. The reading half reads it.
            self.socket.readable().await?;
            self.greeting = Greeting::Over;
        }
        // `std` sets `MSG_NOSIGNAL`, so a closed peer raises no `SIGPIPE`.
        let len = (&*self.socket).write(part).await?;
        if self.greeting == Greeting::FirstLine && len == part.len() {
            self.greeting = Greeting::Unanswered;
        }
        Ok(len)
    }

    async fn close(&mut self) -> io::Result<()> {
        self.socket.get_ref().shutdown(Shutdown::Both)
    }
}
