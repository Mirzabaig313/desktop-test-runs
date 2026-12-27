//! What Windows has of the plugin's: in the notification center, and in the schedule. Each call
//! names the plugin's own group, and none reaches a toast of the app's own.

use std::time::{Instant, SystemTime};

use framebind_plugin_notifications::NotificationId;
use windows::UI::Notifications::{ToastNotificationHistory, ToastNotificationManager};
use windows::core::HSTRING;

use super::apartment::keep_com;
use super::post::{is_not_found, notifier};
use crate::toast_rules::content::{GROUP, due_at, id_of, tag};
use crate::toast_rules::identity::AppId;
use crate::toast_surface::{NoToast, Waiting};

fn history() -> Result<ToastNotificationHistory, NoToast> {
    keep_com()?;
    Ok(ToastNotificationManager::History()?)
}

/// `result`, or `nothing` where Windows does not know the app or the toast.
fn or_nothing<T>(result: windows::core::Result<T>, nothing: T) -> Result<T, NoToast> {
    match result {
        Err(error) if is_not_found(&error) => Ok(nothing),
        result => Ok(result?),
    }
}

pub(super) fn remove(app: &AppId, id: NotificationId) -> Result<(), NoToast> {
    let (tag, app) = (HSTRING::from(tag(id)), HSTRING::from(app.as_str()));
    let removed = history()?.RemoveGroupedTagWithId(&tag, &HSTRING::from(GROUP), &app);
    or_nothing(removed, ())
}

pub(super) fn remove_every(app: &AppId) -> Result<(), NoToast> {
    let app = HSTRING::from(app.as_str());
    let removed = history()?.RemoveGroupWithId(&HSTRING::from(GROUP), &app);
    or_nothing(removed, ())
}

pub(super) fn shown(app: &AppId) -> Result<Vec<NotificationId>, NoToast> {
    let app = HSTRING::from(app.as_str());
    let Some(list) = or_nothing(history()?.GetHistoryWithId(&app).map(Some), None)? else {
        return Ok(Vec::new());
    };
    let mut ids = Vec::new();
    for index in 0..list.Size()? {
        let toast = list.GetAt(index)?;
        ids.extend(id_of(
            &toast.Group()?.to_string_lossy(),
            &toast.Tag()?.to_string_lossy(),
        ));
    }
    Ok(ids)
}

pub(super) fn unschedule(app: &AppId, ids: &[NotificationId]) -> Result<Vec<Waiting>, NoToast> {
    let notifier = notifier(app)?;
    let list = or_nothing(notifier.GetScheduledToastNotifications().map(Some), None)?;
    let Some(list) = list else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    // From the end, should the list follow a removal.
    for index in (0..list.Size()?).rev() {
        let toast = list.GetAt(index)?;
        let id = id_of(
            &toast.Group()?.to_string_lossy(),
            &toast.Tag()?.to_string_lossy(),
        );
        let Some(id) = id.filter(|id| ids.contains(id)) else {
            continue;
        };
        let delivery = toast.DeliveryTime()?.UniversalTime;
        found.push(Waiting {
            id,
            due: due_at(delivery, SystemTime::now(), Instant::now()),
            // One whose time just came cannot be removed.
            is_refused: notifier.RemoveFromSchedule(&toast).is_err(),
        });
    }
    Ok(found)
}
