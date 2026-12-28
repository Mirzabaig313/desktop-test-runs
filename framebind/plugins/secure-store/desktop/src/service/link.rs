//! The one connection of the process, and its session with the service.
//!
//! **One for all halves.** An app can have a second half while the first one's keeper still runs,
//! and a service can unlock an item for one connection alone. So the halves of a process share the
//! connection, as their engines share their turns: [`Link::of_the_process`] is a `static`. The last
//! half that closes ends it, or the last call that still uses it then.
//!
//! **At rest nobody reads it.** No thread runs the connection between two calls. It has asked the
//! bus for no signal, so only what another program sends to it by its address can wait there, and
//! the late answer of a call that timed out, which holds no secret (one that asked for a secret ends
//! the connection, `items`): the next call reads both and drops them. The bus keeps
//! a connection that does not read; one that it dropped all the same is found by the next call,
//! which makes another one.
//!
//! **Its end.** The drop closes the socket and waits for nothing, so a hook of a half may do it.
//!
//! **It keeps no secret.** A message that came is in one block, which is freed with the message
//! (`framebind-portal`'s `socket`); `zbus`'s own socket would keep the last ones for as long as the
//! connection.
//!
//! One lock guards the state. No call and no drop of a connection runs under it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use framebind_portal::{Bus, Connection, connect_without_portal, within};
use zbus::{ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

use super::items::{SERVICE, SERVICE_PATH};
use super::line::{Failure, Line, read, request};
use crate::service_rules::MAX_SEARCH_MATCHES;

/// The service's name on the bus.
pub(super) const SERVICE_NAME: &str = "org.freedesktop.secrets";

/// The transfer that sends a secret as it is, over the user's own socket to the bus.
const PLAIN: &str = "plain";

/// The most items that are remembered for each of the two things there are to remember of one: as
/// many as a search gives.
const MAX_NOTED_ITEMS: usize = MAX_SEARCH_MATCHES;

/// The link that the halves of this process share, while one of them or of their calls lives.
static LINK: Mutex<Weak<Link>> = Mutex::new(Weak::new());

/// The connection, which is made when a call needs it.
pub(super) struct Link {
    bus: Bus,
    state: Mutex<LinkState>,
}

#[derive(Default)]
struct LinkState {
    open_halves: usize,
    held: Option<Arc<Session>>,
    /// The service that the paths below are of. Another one's paths are other items.
    noted_of: String,
    /// The items whose deletion opened a window that can still be there.
    with_window: Vec<String>,
    /// The items that never got a secret.
    hollow: Vec<String>,
}

/// Notes `path` in `paths`, or takes it out. Past the cap the oldest is forgotten.
fn note(paths: &mut Vec<String>, path: &str, is_so: bool) {
    paths.retain(|known| known != path);
    if is_so {
        if paths.len() >= MAX_NOTED_ITEMS {
            paths.remove(0);
        }
        paths.push(path.to_owned());
    }
}

/// A connection, the program that has the service's name, and the session that it opened for this
/// connection.
pub(super) struct Session {
    pub(super) connection: Connection,
    /// The connection name of the service. Every secret goes to it and to no other.
    pub(super) owner: String,
    pub(super) path: OwnedObjectPath,
}

impl Link {
    pub(super) fn new(bus: Bus) -> Link {
        Link {
            bus,
            state: Mutex::default(),
        }
    }

    /// The link to the user's session bus.
    pub(super) fn of_the_process() -> Arc<Link> {
        Link::shared(&LINK, Bus::Session)
    }

    /// The link that `place` has, or a new one to `bus`.
    pub(super) fn shared(place: &Mutex<Weak<Link>>, bus: Bus) -> Arc<Link> {
        // Nothing that can panic runs under this lock.
        let mut place = place.lock().unwrap_or_else(PoisonError::into_inner);
        place.upgrade().unwrap_or_else(|| {
            let link = Arc::new(Link::new(bus));
            *place = Arc::downgrade(&link);
            link
        })
    }

    /// Counts a half until its [`Share`] closes.
    pub(super) fn join(self: &Arc<Self>) -> Share {
        self.lock().open_halves += 1;
        Share {
            link: Arc::clone(self),
            is_closed: AtomicBool::new(false),
        }
    }

    /// The session, made when there is none or when another program has the service's name now,
    /// with one call's use of its connection.
    pub(super) async fn session(
        self: &Arc<Self>,
        step_ms: u32,
    ) -> Result<(Line, Arc<Session>), Failure> {
        let known = self.held();
        let connection = match &known {
            Some(known) => known.connection.clone(),
            None => within(step_ms, connect_without_portal(&self.bus))
                .await
                .ok_or(Failure::TimedOut)?
                .ok_or(Failure::Unavailable)?,
        };
        let mut line = Line::on(self, connection, step_ms);
        let opened = open_session(&mut line, known.as_ref()).await;
        let made = opened.inspect_err(|failure| {
            if *failure == Failure::Lost {
                line.give_up();
            }
        })?;
        let kept = self.keep(&made, known.as_ref());
        if !Arc::ptr_eq(&kept, &made) {
            line = Line::on(self, kept.connection.clone(), step_ms);
        }
        Ok((line, kept))
    }

    /// Keeps `made` in place of `known`, unless a call beside this one was faster: then that one's.
    fn keep(&self, made: &Arc<Session>, known: Option<&Arc<Session>>) -> Arc<Session> {
        let mut state = self.lock();
        if state.noted_of != made.owner {
            state.noted_of.clone_from(&made.owner);
            state.with_window.clear();
            state.hollow.clear();
        }
        let replaced = match &state.held {
            Some(held) if !known.is_some_and(|known| Arc::ptr_eq(known, held)) => {
                return Arc::clone(held);
            }
            // The last half closed: the call ends with a connection of its own.
            _ if state.open_halves == 0 => None,
            _ => state.held.replace(Arc::clone(made)),
        };
        drop(state);
        drop(replaced);
        Arc::clone(made)
    }

    /// Notes that a window which asks whether to delete the item at `path` can still be there: a
    /// late "yes" deletes it, whatever it holds by then.
    pub(super) fn note_window(&self, path: &str) {
        note(&mut self.lock().with_window, path, true);
    }

    pub(super) fn has_window(&self, path: &str) -> bool {
        self.lock().with_window.iter().any(|known| known == path)
    }

    /// Notes whether the item at `path` was found without a secret.
    pub(super) fn note_hollow(&self, path: &str, is_hollow: bool) {
        note(&mut self.lock().hollow, path, is_hollow);
    }

    pub(super) fn is_hollow(&self, path: &str) -> bool {
        self.lock().hollow.iter().any(|known| known == path)
    }

    pub(super) fn held(&self) -> Option<Arc<Session>> {
        self.lock().held.clone()
    }

    /// Has the next call make a new connection in place of `connection`.
    pub(super) fn give_up(&self, connection: &Connection) {
        let is_same =
            |held: &mut Arc<Session>| held.connection.unique_name() == connection.unique_name();
        let given_up = self.lock().held.take_if(is_same);
        drop(given_up);
    }

    /// Has the next call make a new connection.
    pub(super) fn forget(&self) {
        let given_up = self.lock().held.take();
        drop(given_up);
    }

    /// A poisoned lock is taken over: only moves of plain values run under it.
    fn lock(&self) -> MutexGuard<'_, LinkState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One half's part in the link.
pub(super) struct Share {
    link: Arc<Link>,
    is_closed: AtomicBool,
}

impl Share {
    pub(super) fn link(&self) -> &Arc<Link> {
        &self.link
    }

    /// The half closes. The second time it does nothing.
    pub(super) fn close(&self) {
        if self.is_closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut state = self.link.lock();
        state.open_halves -= 1;
        let ended = if state.open_halves == 0 {
            state.held.take()
        } else {
            None
        };
        drop(state);
        drop(ended);
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.close();
    }
}

/// The session that `known` is, when its service still has the name; else a new one on the same
/// connection.
async fn open_session(
    line: &mut Line,
    known: Option<&Arc<Session>>,
) -> Result<Arc<Session>, Failure> {
    let owner = service_owner(line).await?;
    if let Some(known) = known.filter(|known| known.owner == owner) {
        return Ok(Arc::clone(known));
    }
    let service = ObjectPath::from_static_str_unchecked(SERVICE_PATH);
    let open = request(&owner, &service, SERVICE, "OpenSession").build(&(PLAIN, Variant::from("")));
    let answer = line.ask(&owner, open).await?;
    let (_, path): (OwnedVariant, OwnedObjectPath) = read(&answer.body())?;
    Ok(Arc::new(Session {
        connection: line.connection().clone(),
        owner,
        path,
    }))
}

/// The connection name of the program that has the service's name. The bus starts one where it
/// knows how.
async fn service_owner(line: &mut Line) -> Result<String, Failure> {
    if let Some(owner) = name_owner(line).await? {
        return Ok(owner);
    }
    match line.start_service(SERVICE_NAME).await {
        // The bus knows no such service, or could not start it.
        // The same when it did not come up in time.
        Err(Failure::Gone | Failure::TimedOut) => return Err(Failure::Unavailable),
        started => started?,
    }
    name_owner(line).await?.ok_or(Failure::Unavailable)
}

/// `None` when no program has it.
async fn name_owner(line: &mut Line) -> Result<Option<String>, Failure> {
    match line.ask_bus("GetNameOwner", SERVICE_NAME).await {
        Ok(answer) => Ok(Some(read(&answer.body())?)),
        Err(Failure::Gone) => Ok(None),
        Err(failure) => Err(failure),
    }
}
