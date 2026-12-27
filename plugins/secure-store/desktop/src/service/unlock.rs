//! The one call that is made to show the service's windows.

use std::collections::HashMap;

use zbus::zvariant::{OwnedObjectPath, Value};

use super::items::{DEFAULT, Keyring, is_no_object};
use super::line::{Failure, read};
use super::prompt::Patience;
use super::stop::Stop;

/// The name of the collection that is made when there is none, which the user sees.
const NEW_COLLECTION_LABEL: &str = "Default keyring";

impl Keyring {
    /// Opens every locked collection and every locked item of the app's, and makes the default
    /// collection where there is none. Each can show a window, one after the other, and one `stop`
    /// ends them all. It is
    /// [`Failure::Locked`] when something is locked all the same.
    ///
    /// After its first window it does not begin again by itself: a service that is lost then is
    /// [`Failure::Unavailable`].
    pub(super) async fn unlock(&mut self, stop: &Stop) -> Result<(), Failure> {
        let result = self.unlock_all(stop).await;
        match result {
            Err(Failure::Lost) if self.has_shown_window => Err(Failure::Unavailable),
            result => result,
        }
    }

    async fn unlock_all(&mut self, stop: &Stop) -> Result<(), Failure> {
        // One at a time: KeePassXC shows the window of one database alone, and a prompt for two
        // never ends.
        for collection in self.collections().await?.locked() {
            self.open_objects(&[collection], stop).await?;
        }
        if self.default_collection().await?.is_none() {
            check(stop)?;
            self.make_default_collection(stop).await?;
        }
        // KeePassXC opens an item for one connection, also in a collection that is open.
        let locked = self.find(None).await?.locked;
        self.open_objects(&locked, stop).await?;
        if self.find(None).await?.is_all_open() {
            Ok(())
        } else {
            Err(Failure::Locked)
        }
    }

    async fn open_objects(
        &mut self,
        objects: &[OwnedObjectPath],
        stop: &Stop,
    ) -> Result<(), Failure> {
        check(stop)?;
        if objects.is_empty() {
            return Ok(());
        }
        let unlock = self
            .to_service("Unlock")
            .and_then(|request| request.build(&(objects,)));
        let answer = self.ask(unlock).await?;
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = read(&answer.body())?;
        self.wait_for_user(&prompt, stop).await
    }

    async fn make_default_collection(&mut self, stop: &Stop) -> Result<(), Failure> {
        let properties = HashMap::from([(
            "org.freedesktop.Secret.Collection.Label",
            Value::from(NEW_COLLECTION_LABEL),
        )]);
        let create = self
            .to_service("CreateCollection")
            .and_then(|request| request.build(&(properties, DEFAULT)));
        let answer = self.ask(create).await?;
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = read(&answer.body())?;
        self.wait_for_user(&prompt, stop).await
    }

    /// Runs the prompt that an answer gave, if it gave one.
    async fn wait_for_user(
        &mut self,
        prompt: &OwnedObjectPath,
        stop: &Stop,
    ) -> Result<(), Failure> {
        if is_no_object(prompt) {
            return Ok(());
        }
        self.has_shown_window = true;
        self.run_prompt(prompt, Patience::ForTheUser(stop))
            .await
            .map(drop)
    }
}

fn check(stop: &Stop) -> Result<(), Failure> {
    if stop.is_fired() {
        Err(Failure::Cancelled)
    } else {
        Ok(())
    }
}
