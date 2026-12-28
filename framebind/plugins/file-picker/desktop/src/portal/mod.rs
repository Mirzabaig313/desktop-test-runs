//! The plugin's [`PickerSource`] on Linux, over the desktop portal's
//! `org.freedesktop.portal.FileChooser` on the session bus.
//!
//! A pick has one connection of its own. The pick's thread drives it in its own `block_on` and ends
//! it before the pick is answered.
//!
//! The portal answers with a signal, `Response`, from the path of the pick's request. The path
//! follows from the caller's name and token, so the pick listens before it asks. The wait for that
//! signal has no deadline. It ends with the signal, with a cancel, or when the portal or the bus
//! goes.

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
#[cfg(fuzzing)]
pub mod fuzz_entry;
mod request;
mod stop;

#[cfg(test)]
mod tests;

use file::PortalItem;
use request::{new_token, open_arguments, read_response, request_path};
use stop::Stop;

const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";

/// The answers of the bus and the portal where there is no portal, or none with a file dialog.
const NO_FILE_CHOOSER: [&str; 5] = [
    "org.freedesktop.DBus.Error.ServiceUnknown",
    "org.freedesktop.DBus.Error.NameHasNoOwner",
    "org.freedesktop.DBus.Error.UnknownObject",
    "org.freedesktop.DBus.Error.UnknownInterface",
    "org.freedesktop.DBus.Error.UnknownMethod",
];

/// The starts of the errors for a portal that the bus cannot start, by itself or through systemd.
const CANNOT_START: [&str; 2] = [
    "org.freedesktop.DBus.Error.Spawn.",
    "org.freedesktop.systemd1.",
];

const GLOBS_FILE: &str = "/usr/share/mime/globs2";

/// The longest each step before and after the dialog takes: the connection, the subscription,
/// `Close`'s answer. After it the pick is unreadable, or, for a `Close`, ends as it would have. A
/// cancel that comes before `OpenFile`'s answer waits for it as long.
const MAX_DIALOG_CALL_MS: u32 = 2_000;

/// The longest `OpenFile`'s answer takes: D-Bus's usual limit, as the call may have to start the
/// portal and its file dialog. After it the pick is unreadable.
const MAX_OPEN_CALL_MS: u32 = 25_000;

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
    /// [`MAX_OPEN_CALL_MS`], but shorter in tests.
    open_bound_ms: u32,
}

impl PortalSource {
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

    /// `None` when the user closed the dialog.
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
        // A cancel does not end this at once: the portal can close a dialog only once it has it. So
        // a cancel waits for the handle, and then closes.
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
            // The answer of this pick does not come from there.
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
        // The hook only signals. This thread closes the dialog.
        cancel.on_cancel(move || fired.fire());
        let connection = run(unless_stopped(&stop, in_time(connect_to(&self.bus))))?;
        // Everything that uses the connection drops with this future, also after a panic.
        let picked = run(self.pick(&connection, types, &stop).or(drive(&connection)));
        // A connection that ends badly does not change the answer.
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

/// Runs `step` on this thread. A panic can only be a fault in `zbus` below, and reads as
/// unreadable.
fn run<T>(step: impl Future<Output = Result<T, Failure>>) -> Result<T, Failure> {
    catch_unwind(AssertUnwindSafe(|| block_on(step))).unwrap_or_else(|payload| {
        drop_panic_payload(payload);
        Err(Failure::Unreadable)
    })
}

/// `step`'s answer, or unreadable after `bound_ms`.
async fn bounded<T>(
    bound_ms: u32,
    step: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    within(bound_ms, step)
        .await
        .unwrap_or(Err(Failure::Unreadable))
}

async fn in_time<T>(step: impl Future<Output = Result<T, Failure>>) -> Result<T, Failure> {
    bounded(MAX_DIALOG_CALL_MS, step).await
}

async fn connect_to(bus: &Bus) -> Result<Connection, Failure> {
    connect(bus).await.ok_or(Failure::NoPicker)
}

/// `step`'s answer, or cancelled as soon as `stop` fires.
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

/// Sends nothing.
async fn object(
    connection: &Connection,
    path: OwnedObjectPath,
    interface: &'static str,
) -> Result<Proxy<'static>, Failure> {
    let object = portal_object(connection, path, interface).await;
    object.ok_or(Failure::Unreadable)
}

struct Opened {
    handle: OwnedObjectPath,
    /// The unique bus name of the program that answered.
    portal: UniqueName<'static>,
}

/// Asks for the dialog. The bus starts a portal that does not run. The outer error means that the
/// request could not be made.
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

fn says_no_picker(name: &str) -> bool {
    NO_FILE_CHOOSER.contains(&name) || CANNOT_START.iter().any(|start| name.starts_with(start))
}

fn read_opened(reply: &Message) -> Option<Opened> {
    Some(Opened {
        handle: reply.body().deserialize::<OwnedObjectPath>().ok()?,
        portal: reply.header().sender()?.to_owned(),
    })
}

/// Asks the portal to close the dialog of `request` and waits for its answer, so that the next
/// pick's dialog does not come beside this one. A portal that does not answer sees the connection
/// end next, and closes the dialog then.
async fn close(request: &Proxy<'_>) {
    let _ = in_time(async {
        let _ = request.call_method("Close", &()).await;
        Ok(())
    })
    .await;
}

struct Signals {
    /// Taken only from whoever owns the portal's name at that time.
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
    /// left the bus, or the bus is gone. A program that took over the portal's name cannot answer.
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
        // Only the newest owner counts: the queue starts with changes from before `portal`
        // answered, such as its own arrival when the call started it.
        while let Some(Some(newer)) = future::poll_once(owners.next()).await {
            owner = newer;
        }
        if owner.as_ref() != Some(portal) {
            return;
        }
    }
}
