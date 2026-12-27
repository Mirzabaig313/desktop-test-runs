//! A toast: its document, the call that shows it and the one that schedules it.
//!
//! The document is made of nodes. The one text that Windows parses as markup is [`FRAME`], which
//! has no text of the app's.

use std::time::SystemTime;

use windows::Data::Xml::Dom::{IXmlNode, XmlDocument};
use windows::Foundation::DateTime;
use windows::UI::Notifications::{
    NotificationMirroring, NotificationSetting, ScheduledToastNotification, ToastNotification,
    ToastNotificationManager, ToastNotifier,
};
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::core::{HSTRING, h};

use super::apartment::keep_com;
use crate::toast_rules::content::{GROUP, Toast, delivery_time, tag};
use crate::toast_rules::identity::AppId;
use crate::toast_surface::NoToast;

/// A toast with no text.
const FRAME: &str = r#"<toast><visual><binding template="ToastGeneric"/></visual></toast>"#;

/// Where the texts go.
const BINDING: &str = "/toast/visual/binding";

pub(super) fn notifier(app: &AppId) -> Result<ToastNotifier, NoToast> {
    keep_com()?;
    let app = HSTRING::from(app.as_str());
    Ok(ToastNotificationManager::CreateToastNotifierWithId(&app)?)
}

/// Whether Windows says that it knows nothing of what a call names.
pub(super) fn is_not_found(error: &windows::core::Error) -> bool {
    error.code() == ERROR_NOT_FOUND.to_hresult()
}

/// Windows has no setting for an app id until its first toast, and answers "not found".
pub(super) fn is_on(app: &AppId) -> Result<bool, NoToast> {
    match notifier(app)?.Setting() {
        Ok(setting) => Ok(setting == NotificationSetting::Enabled),
        Err(error) if is_not_found(&error) => Ok(true),
        Err(_) => Err(NoToast),
    }
}

pub(super) fn document(toast: &Toast<'_>) -> Result<XmlDocument, NoToast> {
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(FRAME))?;
    // Two numbers, and no word of the toast.
    let launch = HSTRING::from(&toast.launch);
    let root = document.DocumentElement()?;
    root.SetAttribute(h!("launch"), &launch)?;
    let binding = document.SelectSingleNode(&HSTRING::from(BINDING))?;
    // The first text is the title.
    for text in [Some(&toast.title), toast.text.as_ref()]
        .into_iter()
        .flatten()
    {
        append_text(&document, &binding, text.as_str())?;
    }
    Ok(document)
}

/// Adds `<text>` with `text` as its content, whatever markup that has.
fn append_text(document: &XmlDocument, binding: &IXmlNode, text: &str) -> Result<(), NoToast> {
    let element = document.CreateElement(h!("text"))?;
    let content = document.CreateTextNode(&HSTRING::from(text))?;
    element.AppendChild(&content)?;
    binding.AppendChild(&element)?;
    Ok(())
}

/// The toast as Windows takes it: named by its id, not to be shown on another device of the user's.
pub(super) fn notification(toast: &Toast<'_>) -> Result<ToastNotification, NoToast> {
    let notification = ToastNotification::CreateToastNotification(&document(toast)?)?;
    notification.SetTag(&HSTRING::from(tag(toast.id)))?;
    notification.SetGroup(&HSTRING::from(GROUP))?;
    notification.SetSuppressPopup(toast.is_silent)?;
    notification.SetNotificationMirroring(NotificationMirroring::Disabled)?;
    Ok(notification)
}

/// [`notification`] for the time `after_ms` from now.
pub(super) fn scheduled_notification(
    toast: &Toast<'_>,
    after_ms: u32,
) -> Result<ScheduledToastNotification, NoToast> {
    let time = DateTime {
        UniversalTime: delivery_time(SystemTime::now(), after_ms).ok_or(NoToast)?,
    };
    let notification =
        ScheduledToastNotification::CreateScheduledToastNotification(&document(toast)?, time)?;
    notification.SetTag(&HSTRING::from(tag(toast.id)))?;
    notification.SetGroup(&HSTRING::from(GROUP))?;
    notification.SetSuppressPopup(toast.is_silent)?;
    notification.SetNotificationMirroring(NotificationMirroring::Disabled)?;
    Ok(notification)
}

pub(super) fn show(app: &AppId, toast: &Toast<'_>) -> Result<(), NoToast> {
    let notifier = notifier(app)?;
    Ok(notifier.Show(&notification(toast)?)?)
}

pub(super) fn schedule(app: &AppId, toast: &Toast<'_>, after_ms: u32) -> Result<(), NoToast> {
    let notifier = notifier(app)?;
    Ok(notifier.AddToSchedule(&scheduled_notification(toast, after_ms)?)?)
}
