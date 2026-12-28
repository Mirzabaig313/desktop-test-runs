//! The plugin's [`PickerSource`] on Linux, over the desktop portal's
//! `org.freedesktop.portal.FileChooser` on the session bus, through `zbus`.
//!
//! A pick has one connection of its own, made by `framebind-portal`: the pick's thread drives it in
//! its own `block_on`, and ends it before the pick is answered.
//!
//! The portal answers a pick with a signal, `Response`, from the path of the pick's request. The
//! path follows from the caller's name and token, so the pick listens before it asks. The wait for
//! that signal has no deadline: the user may take any time. It ends by the signal, by a cancel, and
//! when the portal or the bus goes. `OpenFile` has [`MAX_OPEN_CALL_MS`], and each other step
//! [`MAX_DIALOG_CALL_MS`].

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use framebind_core::plugin::PluginError;
use framebind_plugin_file_picker::platform::{ErrorCode, PickCancel, PickerSource, Shown};
use framebind_portal::{
    Bus, Connection, PORTAL_PATH, block_on, connect, drive, end_connection, error_name,
    portal_object, within,
};
use framebind_text::unwind::drop_panic_payload;
use futures_lite::stream::Stream;
use futures_lite::{FutureExt, StreamExt, future};
use zbus::message::Message;
use zbus::names::UniqueName;
use zbus::proxy::{OwnerChangedStream, SignalStream};
use zbus::{OwnedObjectPath, Proxy};

use crate::picked_path::PickedPath;

mod file;
mod request;
mod stop;

#[cfg(test)]
mod tests;

use file::PortalItem;
use request::{new_token, open_arguments, read_response, request_path};
use stop::Stop;

const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";

/// The bus's and the portal's answers where there is no portal, or none with a file dialog.
const NO_FILE_CHOOSER: [&str; 5] = [
    "org.freedesktop.DBus.Error.ServiceUnknown",
    "org.freedesktop.DBus.Error.NameHasNoOwner",
    "org.freedesktop.DBus.Error.UnknownObject",
    "org.freedesktop.DBus.Error.UnknownInterface",
    "org.freedesktop.DBus.Error.UnknownMethod",
];

/// How the errors start that the bus answers when it cannot start the portal, by itself or through
/// systemd.
const CANNOT_START: [&str; 2] = [
    "org.freedesktop.DBus.Error.Spawn.",
    "org.freedesktop.systemd1.",
];

/// The system's list of types by name.
const GLOBS_FILE: &str = "/usr/share/mime/globs2";

/// The longest each step before and after the dialog takes, in milliseconds: the connection, the
/// subscription, `Close`'s answer. Past it the pick is unreadable, or, for a `Close`, ends as it
/// would have. A cancel that comes before `OpenFile`'s answer waits for it as long.
const MAX_DIALOG_CALL_MS: u32 = 2_000;

/// The longest `OpenFile`'s answer takes, in milliseconds: D-Bus's own usual bound, since the call
/// starts a portal that does not run, and the portal its file dialog. Past it the pick is
/// unreadable.
const MAX_OPEN_CALL_MS: u32 = 25_000;

/// Why a pick has no file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    /// There is no bus, no portal, or none with a file dialog.
    NoPicker,
    Unreadable,
    Cancelled,
}

impl From<Failure> for PluginError {
    fn from(failure: Failure) -> PluginError {
        match failure {
            Failure::NoPicker => PluginError::Missing,
            Failure::Unreadable => ErrorCode::Unreadable.into(),
            Failure::Cancelled => ErrorCode::Cancelled.into(),
        }
    }
}

/// The desktop portal's file dialog. It holds no connection between two picks.
pub(crate) struct PortalSource {
    bus: Bus,
    globs: PathBuf,
    /// [`MAX_OPEN_CALL_MS`], or a test's own.
    open_bound_ms: u32,
}

impl PortalSource {
    /// A source over the session bus. It connects to nothing.
    pub(crate) fn new() -> PortalSource {
        PortalSource::on(Bus::Session, Path::new(GLOBS_FILE))
    }

    fn on(bus: Bus, globs: &Path) -> PortalSource {
        PortalSource {
            bus,
            globs: globs.to_owned(),
            open_bound_ms: MAX_OPEN_CALL_MS,
        }
    }

    /// One pick on `connection`: `None` when the user closed the dialog.
    async fn pick(
        &self,
        connection: &Connection,
        types: &[&str],
        stop: &Stop,
    ) -> Result<Option<PickedPath>, Failure> {
        let token = new_token().map_err(|_| Failure::Unreadable)?;
        let caller = connection.unique_name().ok_or(Failure::Unreadable)?;
        let path = request_path(caller, &token).ok_or(Failure::Unreadable)?;
        let request = object(connection, path.clone(), REQUEST).await?;
        let mut signals = unless_stopped(stop, in_time(Signals::subscribe(&request))).await?;
        // Not ended by the stop at once: the portal can close a dialog only once it has it, so a
        // cancel waits for the handle, and then closes.
        let given_up = async {
            stop.fired().await;
            in_time(future::pending()).await
        };
        let opened = bounded(self.open_bound_ms, open(connection, types, &token)).or(given_up);
        let opened = match opened.await {
            Ok(opened) => opened?,
            Err(late) => {
                // Its dialog may still come.
                close(&request).await;
                return Err(late);
            }
        };
        if opened.handle != path {
            // No answer of this pick's comes from there.
            close(&object(connection, opened.handle, REQUEST).await?).await;
            return Err(Failure::Unreadable);
        }
        let response = unless_stopped(stop, signals.wait_response(&opened.portal)).await;
        if matches!(response, Err(Failure::Cancelled)) {
            close(&request).await;
        }
        read_response(&response?)
    }
}

impl PickerSource for PortalSource {
    fn show(&self, types: &[&str], cancel: &PickCancel) -> Result<Shown, PluginError> {
        let stop = Arc::new(Stop::default());
        let fired = Arc::clone(&stop);
        // The hook only signals: this thread closes the dialog.
        cancel.on_cancel(move || fired.fire());
        let connection = run(unless_stopped(&stop, in_time(connect_to(&self.bus))))?;
        // Everything that uses the connection is dropped with this future, by a panic too.
        let picked = run(self.pick(&connection, types, &stop).or(drive(&connection)));
        // How the connection's end went changes nothing of the answer.
        let _ = run(async {
            end_connection(connection).await;
            Ok(())
        });
        Ok(match picked? {
            None => Shown::Closed,
            Some(path) => Shown::Picked(Box::new(PortalItem {
                path,
                globs: self.globs.clone(),
            })),
        })
    }
}

/// Runs `step` on this thread. A panic in it is a fault under this crate, in `zbus`, and reads as
/// unreadable (guideline 53).
fn run<T>(step: impl Future<Output = Result<T, Failure>>) -> Result<T, Failure> {
    catch_unwind(AssertUnwindSafe(|| block_on(step))).unwrap_or_else(|payload| {
        drop_panic_payload(payload);
        Err(Failure::Unreadable)
    })
}

/// `step`'s answer, or unreadable when it has none after `bound_ms` milliseconds.
async fn bounded<T>(
    bound_ms: u32,
    step: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    within(bound_ms, step)
        .await
        .unwrap_or(Err(Failure::Unreadable))
}

/// `step`'s answer, or unreadable when it has none after [`MAX_DIALOG_CALL_MS`].
async fn in_time<T>(step: impl Future<Output = Result<T, Failure>>) -> Result<T, Failure> {
    bounded(MAX_DIALOG_CALL_MS, step).await
}

/// The bus, for one pick.
async fn connect_to(bus: &Bus) -> Result<Connection, Failure> {
    connect(bus).await.ok_or(Failure::NoPicker)
}

/// `step`'s answer, or cancelled as soon as `stop` is fired.
async fn unless_stopped<T>(
    stop: &Stop,
    step: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    let stopped = async {
        stop.fired().await;
        Err(Failure::Cancelled)
    };
    stopped.or(step).await
}

/// An object of the portal's. It sends nothing.
async fn object(
    connection: &Connection,
    path: OwnedObjectPath,
    interface: &'static str,
) -> Result<Proxy<'static>, Failure> {
    let object = portal_object(connection, path, interface).await;
    object.ok_or(Failure::Unreadable)
}

/// A dialog the portal opened.
struct Opened {
    /// The path of its request.
    handle: OwnedObjectPath,
    /// The program that answered, by its own name on the bus.
    portal: UniqueName<'static>,
}

/// Asks for the dialog. The bus starts a portal that does not run. The outer error is none of the
/// portal's answers.
async fn open(
    connection: &Connection,
    types: &[&str],
    token: &str,
) -> Result<Result<Opened, Failure>, Failure> {
    let portal_path = OwnedObjectPath::try_from(PORTAL_PATH).map_err(|_| Failure::Unreadable)?;
    let chooser = object(connection, portal_path, FILE_CHOOSER).await?;
    let arguments = open_arguments(types, token);
    Ok(match chooser.call_method("OpenFile", &arguments).await {
        Ok(reply) => read_opened(&reply).ok_or(Failure::Unreadable),
        Err(error) if error_name(&error).as_deref().is_some_and(says_no_picker) => {
            Err(Failure::NoPicker)
        }
        Err(_) => Err(Failure::Unreadable),
    })
}

/// Whether the error `name` says that there is no portal, or none with a file dialog.
fn says_no_picker(name: &str) -> bool {
    NO_FILE_CHOOSER.contains(&name) || CANNOT_START.iter().any(|start| name.starts_with(start))
}

fn read_opened(reply: &Message) -> Option<Opened> {
    Some(Opened {
        handle: reply.body().deserialize::<OwnedObjectPath>().ok()?,
        portal: reply.header().sender()?.to_owned(),
    })
}

/// Has the portal close the dialog of `request`, and waits for its answer, so the next pick's
/// dialog does not come beside this one. A portal that does not answer sees the connection end
/// next, at which it closes the dialog too.
async fn close(request: &Proxy<'_>) {
    let _ = in_time(async {
        let _ = request.call_method("Close", &()).await;
        Ok(())
    })
    .await;
}

/// What the bus tells of one request.
struct Signals {
    /// Taken from the portal name's current owner only, whoever that is by then.
    responses: SignalStream<'static>,
    owners: OwnerChangedStream<'static>,
}

impl Signals {
    async fn subscribe(request: &Proxy<'static>) -> Result<Signals, Failure> {
        Ok(Signals {
            responses: request
                .receive_signal("Response")
                .await
                .map_err(|_| Failure::Unreadable)?,
            owners: request
                .receive_owner_changed()
                .await
                .map_err(|_| Failure::Unreadable)?,
        })
    }

    /// The request's `Response`, with no deadline. Unreadable once `portal`, which has the dialog,
    /// left the bus, or the bus is gone. Only `portal` itself answers the pick: a program that took
    /// its name meanwhile does not.
    async fn wait_response(&mut self, portal: &UniqueName<'_>) -> Result<Message, Failure> {
        let response = async {
            while let Some(response) = self.responses.next().await {
                if response.header().sender() == Some(portal) {
                    return Ok(response);
                }
            }
            Err(Failure::Unreadable)
        };
        let left = async {
            wait_until_left(&mut self.owners, portal).await;
            Err(Failure::Unreadable)
        };
        // The response first: a portal may answer and leave.
        response.or(left).await
    }
}

/// Ready once the portal's name has another owner than `portal`, or the bus is gone.
async fn wait_until_left(
    owners: &mut (impl Stream<Item = Option<UniqueName<'static>>> + Unpin),
    portal: &UniqueName<'_>,
) {
    while let Some(mut owner) = owners.next().await {
        // Only the newest counts: the queue starts with what came before `portal` answered, such
        // as its own arrival, when the call started it.
        while let Some(Some(newer)) = future::poll_once(owners.next()).await {
            owner = newer;
        }
        if owner.as_ref() != Some(portal) {
            return;
        }
    }
}
