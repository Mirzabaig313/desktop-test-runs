//! The Unix socket of a connection, in the place of `zbus`'s own.
//!
//! `zbus`'s own reads ahead, into a buffer that it keeps as long as the connection: a secret that
//! came over it stays there, in a block that is in use, until another message is written over it.
//! With this one `zbus` reads each message into a block of its own and nothing past it
//! (`ReadHalf::receive_message`), so the block that is freed with the message is the only one. It
//! passes no file descriptors either: the bus gives this program none.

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

/// How long a connect waits before it asks a bus again whose queue of new connections is full.
const FULL_QUEUE_WAIT: Duration = Duration::from_millis(10);

/// A socket that is connected to a bus, or the half of one that reads.
#[derive(Debug)]
pub(crate) struct BusSocket(Arc<Async<UnixStream>>);

/// The half that writes.
#[derive(Debug)]
pub(crate) struct Writer {
    socket: Arc<Async<UnixStream>>,
    greeting: Greeting,
}

/// How far the greeting is.
///
/// `zbus` hands over all of it at once: who the user is, that the greeting is over, and the first
/// call. D-Bus has the client wait for the bus's answer to the first line, and `xdg-dbus-proxy`
/// before 0.1.6, the filter in front of a Flatpak app's bus, closes the connection of one that does
/// not. So the rest goes out once the bus has said something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Greeting {
    /// The first line is not out, or not all of it.
    FirstLine,
    /// The bus has not answered it.
    Unanswered,
    Over,
}

impl BusSocket {
    /// Connects to `socket`. It has no bound of its own.
    pub(crate) async fn connect(socket: &UnixSocket) -> io::Result<BusSocket> {
        let path = match socket {
            UnixSocket::File(path) => path.clone(),
            // `async-io` takes a path that begins with a zero byte for an abstract name.
            UnixSocket::Abstract(name) => {
                let mut path = vec![0];
                path.extend(name.as_bytes());
                PathBuf::from(OsString::from_vec(path))
            }
            // A folder is where a bus makes its socket, and no socket.
            _ => return Err(io::ErrorKind::NotFound.into()),
        };
        loop {
            match Async::<UnixStream>::connect(&path).await {
                // The bus's queue of new connections is full: the kernel said "try again", and
                // `async-io` found the socket with no peer. Every other failure has its own error.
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
            // The answer is left for the half that reads.
            self.socket.readable().await?;
            self.greeting = Greeting::Over;
        }
        // `std` asks for no `SIGPIPE`.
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
