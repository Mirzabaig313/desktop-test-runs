//! A window of the service's: run until it ends, for a time or until the user or a cancel ends it.
//!
//! The service answers with a signal, `Completed`, from the prompt's path. The bus is asked for
//! that signal, and for the news that the service left, before the prompt runs, and both rules are
//! taken back before the call goes on.

use framebind_portal::within;
use futures_lite::FutureExt;
use zbus::message::{Message, Type};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

use super::items::Keyring;
use super::line::{BUS, Failure, read, request};
use super::stop::Stop;

const PROMPT: &str = "org.freedesktop.Secret.Prompt";
const COMPLETED: &str = "Completed";
const OWNER_CHANGED: &str = "NameOwnerChanged";

/// How long a prompt may run.
#[derive(Clone, Copy)]
pub(super) enum Patience<'a> {
    /// So many milliseconds: for a prompt that is there for form's sake. Past them the call finds
    /// the keyring locked.
    AtMost(u32),
    /// Until the user closes the window or the call is cancelled.
    ForTheUser(&'a Stop),
}

/// How a prompt ended.
enum End {
    Completed {
        is_dismissed: bool,
        /// The item or the collection that it made.
        made: Option<OwnedObjectPath>,
    },
    ServiceLeft,
    Malformed,
}

/// A prompt of the program `owner`, and its end once that was told.
pub(super) struct Watched {
    owner: String,
    path: OwnedObjectPath,
    end: Option<End>,
}

impl Watched {
    pub(super) fn new(owner: &str, path: &OwnedObjectPath) -> Watched {
        Watched {
            owner: owner.to_owned(),
            path: path.clone(),
            end: None,
        }
    }

    /// Looks whether `message` tells the end. The same signal of another program tells nothing.
    pub(super) fn see(&mut self, message: &Message) {
        let header = message.header();
        if self.end.is_some() || header.message_type() != Type::Signal {
            return;
        }
        let (Some(sender), Some(member)) = (header.sender(), header.member()) else {
            return;
        };
        let is_from = |name: &str| sender.as_str() == name;
        let is_of = |name: &str| {
            header
                .interface()
                .is_some_and(|interface| interface.as_str() == name)
        };
        let is_ours = header.path().is_some_and(|path| *path == *self.path);
        if member.as_str() == COMPLETED && is_of(PROMPT) && is_ours && is_from(&self.owner) {
            self.end = Some(read_end(message));
        } else if member.as_str() == OWNER_CHANGED && is_from(BUS) && is_of(BUS) {
            let body = message.body();
            if let Ok((name, _, "")) = read::<(&str, &str, &str)>(&body)
                && name == self.owner
            {
                self.end = Some(End::ServiceLeft);
            }
        }
    }

    /// What the service answered to the end, or `None` while the prompt runs.
    pub(super) fn take_end(&mut self) -> Option<Result<Option<OwnedObjectPath>, Failure>> {
        Some(match self.end.take()? {
            End::Completed {
                is_dismissed: false,
                made,
            } => Ok(made),
            End::Completed { .. } => Err(Failure::Refused),
            // Not `Lost`: a call that showed a window does not show it again by itself.
            End::ServiceLeft | End::Malformed => Err(Failure::Unavailable),
        })
    }
}

fn read_end(message: &Message) -> End {
    let body = message.body();
    let Ok((is_dismissed, result)) = read::<(bool, OwnedValue)>(&body) else {
        return End::Malformed;
    };
    let made = match &*result {
        Value::ObjectPath(path) => Some(path.to_owned().into()),
        _ => None,
    };
    End::Completed { is_dismissed, made }
}

impl Keyring {
    /// Runs the prompt at `path`: what it made, or [`Failure::Refused`] when it was dismissed.
    pub(super) async fn run_prompt(
        &mut self,
        path: &OwnedObjectPath,
        patience: Patience<'_>,
    ) -> Result<Option<OwnedObjectPath>, Failure> {
        let owner = self.owner().to_owned();
        let rules = [
            format!(
                "type='signal',sender='{owner}',path='{path}',interface='{PROMPT}',\
                 member='{COMPLETED}'"
            ),
            format!(
                "type='signal',sender='{BUS}',interface='{BUS}',member='{OWNER_CHANGED}',\
                 arg0='{owner}'"
            ),
        ];
        self.line.watched = Some(Watched::new(&owner, path));
        let ended = self.watch_prompt(&rules, path, patience).await;
        self.line.watched = None;
        let mut is_clean = true;
        for rule in &rules {
            is_clean &= self.line.ask_bus("RemoveMatch", rule).await.is_ok();
        }
        if !is_clean {
            // Its signals would wait on the connection with nobody to read them.
            self.line.give_up();
        }
        ended.map_err(|failure| match failure {
            Failure::Lost | Failure::Gone => Failure::Unavailable,
            failure => failure,
        })
    }

    async fn watch_prompt(
        &mut self,
        rules: &[String],
        path: &ObjectPath<'_>,
        patience: Patience<'_>,
    ) -> Result<Option<OwnedObjectPath>, Failure> {
        for rule in rules {
            self.line.ask_bus("AddMatch", rule).await?;
        }
        // No window of the app's: Wayland gives no id for one that this service could use.
        let show =
            request(self.owner(), path, PROMPT, "Prompt").and_then(|request| request.build(&("",)));
        if let Patience::ForTheUser(stop) = patience
            && stop.is_fired()
        {
            // Before its window is there.
            return self.dismiss(path, Failure::Cancelled).await;
        }
        match self.ask(show).await {
            Ok(_) => {}
            // It can show the window all the same.
            Err(Failure::TimedOut) => return self.dismiss(path, Failure::TimedOut).await,
            Err(failure) => return Err(failure),
        }
        let ended = match patience {
            Patience::AtMost(bound_ms) => within(bound_ms, self.prompt_end()).await,
            Patience::ForTheUser(stop) => {
                let ended = async { Some(self.prompt_end().await) };
                let stopped = async {
                    stop.fired().await;
                    None
                };
                ended.or(stopped).await
            }
        };
        match (ended, patience) {
            (Some(ended), _) => ended,
            (None, Patience::AtMost(_)) => self.dismiss(path, Failure::Locked).await,
            (None, Patience::ForTheUser(_)) => self.dismiss(path, Failure::Cancelled).await,
        }
    }

    /// Tells the prompt to end, for the reason `given_up`, which is the answer unless it had ended
    /// by itself just before.
    ///
    /// GNOME Keyring closes its window then. KWallet and KeePassXC say that the prompt ended and
    /// leave the window there.
    async fn dismiss(
        &mut self,
        path: &ObjectPath<'_>,
        given_up: Failure,
    ) -> Result<Option<OwnedObjectPath>, Failure> {
        let dismiss =
            request(self.owner(), path, PROMPT, "Dismiss").and_then(|request| request.build(&()));
        let dismissed = self.ask(dismiss).await;
        if let Some(Ok(made)) = self.line.watched.as_mut().and_then(Watched::take_end) {
            return Ok(made);
        }
        dismissed?;
        Err(given_up)
    }

    /// Waits until the prompt ended.
    async fn prompt_end(&mut self) -> Result<Option<OwnedObjectPath>, Failure> {
        loop {
            if let Some(end) = self.line.watched.as_mut().and_then(Watched::take_end) {
                return end;
            }
            self.line.next().await?;
        }
    }
}
