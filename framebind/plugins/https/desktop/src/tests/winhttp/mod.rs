//! What the half decides about WinHTTP, on every host: its options, its text, the response's head,
//! the waits, the close of a request, the writes' sessions, and the steps of a request over a fake
//! that reports as WinHTTP does.

mod closing;
mod head;
mod progress;
mod settings;
mod steps;
mod text;
mod write_sessions;
