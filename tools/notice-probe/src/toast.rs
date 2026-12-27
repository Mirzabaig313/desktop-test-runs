//! The steps that post, read and remove toasts, each called in a process of its own.

use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::{DateTime, TypedEventHandler};
use windows::UI::Notifications::{
    ScheduledToastNotification, ToastNotification, ToastNotificationManager, ToastNotifier,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows_core::{HSTRING, Result};

use crate::{log, screen, told};

const GROUP: &str = "notices";

/// How long the history may take to show a change.
const HISTORY_LIMIT: Duration = Duration::from_secs(6);

/// Seconds from 1601, where Windows' clock starts, to 1970.
const EPOCH_GAP: u64 = 11_644_473_600;

fn document(title: &str) -> Result<XmlDocument> {
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(format!(
        r#"<toast launch="1;3;7"><visual><binding template="ToastGeneric"><text>{title}</text><text>A test of the notification calls</text></binding></visual></toast>"#
    )))?;
    Ok(document)
}

/// Starts as the app `id` would: COM, the process's app id, the notifier.
fn start(id: &str, prefix: &str) -> Result<ToastNotifier> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let named = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(id));
        told(
            &format!("{prefix} {id} SetCurrentProcessExplicitAppUserModelID"),
            &named,
        );
    }
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id));
    told(&format!("{prefix} {id} CreateToastNotifier"), &notifier);
    notifier
}

/// Q6: 0 enabled, 1 off for this app, 2 off for the user, 3 by group policy, 4 by the manifest.
fn setting(notifier: &ToastNotifier, id: &str, when: &str) {
    let setting = notifier.Setting();
    let value = setting.as_ref().map_or("none".into(), |s| s.0.to_string());
    told(&format!("Q6 {id} Setting {when} = {value}"), &setting);
}

/// Posts one toast. A toast that Windows takes and then refuses says so in its `Failed` event.
fn post(
    notifier: &ToastNotifier,
    tag: &str,
    group: &str,
    id: &str,
    prefix: &str,
) -> Result<ToastNotification> {
    let toast = ToastNotification::CreateToastNotification(&document(&format!("Notice {tag}"))?)?;
    toast.SetTag(&HSTRING::from(tag))?;
    toast.SetGroup(&HSTRING::from(group))?;
    let what = format!("{prefix} {id} Failed event of {tag}");
    toast.Failed(&TypedEventHandler::<ToastNotification, _>::new(
        move |_, arguments: windows_core::Ref<windows::UI::Notifications::ToastFailedEventArgs>| {
            let code = arguments.ok()?.ErrorCode()?;
            told::<()>(&what, &Err(code.into()));
            Ok(())
        },
    ))?;
    let shown = notifier.Show(&toast);
    told(&format!("{prefix} {id} Show {tag}"), &shown);
    shown.map(|()| toast)
}

/// The tags in the history of `id`, sorted.
fn history(id: &str) -> Result<Vec<String>> {
    let view = ToastNotificationManager::History()?.GetHistoryWithId(&HSTRING::from(id))?;
    let mut tags = Vec::new();
    for index in 0..view.Size()? {
        tags.push(view.GetAt(index)?.Tag()?.to_string());
    }
    tags.sort();
    Ok(tags)
}

/// Waits until the history is `wanted`, and says what it is at the end.
fn history_becomes(id: &str, prefix: &str, after: &str, wanted: &[&str]) -> bool {
    let start = Instant::now();
    loop {
        let now = history(id);
        let is_it = now.as_ref().is_ok_and(|tags| tags == wanted);
        if is_it || start.elapsed() > HISTORY_LIMIT {
            let tags = now
                .as_ref()
                .map(|tags| format!("{tags:?}"))
                .unwrap_or_default();
            let verdict = if is_it { "as wanted" } else { "NOT as wanted" };
            told(
                &format!("{prefix} {id} GetHistory after {after} {tags} {verdict}"),
                &now,
            );
            return is_it;
        }
        thread::sleep(Duration::from_millis(200));
    }
}

/// Q1, Q2, Q6: one toast, and whether it is in the history.
pub fn show(id: &str, prefix: &str) -> Result<()> {
    let notifier = start(id, prefix)?;
    setting(&notifier, id, "before the first toast");
    let toast = post(&notifier, "one", GROUP, id, prefix);
    let held = history_becomes(id, prefix, "Show", &["one"]);
    log(&format!(
        "{prefix} {id} history holds the toast: {}",
        if held { "yes" } else { "no" }
    ));
    setting(&notifier, id, "after it");
    // Time for the event of a refusal.
    thread::sleep(Duration::from_secs(1));
    toast.map(|_| ())
}

/// Q4: one tag, then a group, with a toast of another group that has to stay.
pub fn remove(id: &str, prefix: &str) -> Result<()> {
    let notifier = start(id, prefix)?;
    let (app, group) = (HSTRING::from(id), HSTRING::from(GROUP));
    let all = ToastNotificationManager::History()?;
    told(&format!("{prefix} {id} Clear"), &all.ClearWithId(&app));
    history_becomes(id, prefix, "Clear", &[]);
    let mut kept = Vec::new();
    for (tag, group) in [("one", GROUP), ("three", "others"), ("two", GROUP)] {
        kept.push(post(&notifier, tag, group, id, prefix)?);
    }
    history_becomes(id, prefix, "three posts", &["one", "three", "two"]);
    let one = all.RemoveGroupedTagWithId(&HSTRING::from("one"), &group, &app);
    told(&format!("{prefix} {id} Remove"), &one);
    history_becomes(id, prefix, "Remove of one", &["three", "two"]);
    told(
        &format!("{prefix} {id} RemoveGroup"),
        &all.RemoveGroupWithId(&group, &app),
    );
    history_becomes(id, prefix, "RemoveGroup", &["three"]);
    told(&format!("{prefix} {id} Clear"), &all.ClearWithId(&app));
    history_becomes(id, prefix, "Clear", &[]);
    Ok(())
}

fn after(wait: Duration) -> DateTime {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let ticks = (since + wait + Duration::from_secs(EPOCH_GAP)).as_nanos() / 100;
    DateTime {
        UniversalTime: ticks as i64,
    }
}

/// The tags that wait for their time, sorted.
fn waiting(notifier: &ToastNotifier, id: &str, prefix: &str, when: &str) {
    let list = notifier.GetScheduledToastNotifications();
    let mut tags = Vec::new();
    if let Ok(list) = &list {
        for index in 0..list.Size().unwrap_or(0) {
            let tag = list.GetAt(index).and_then(|toast| toast.Tag());
            tags.push(tag.map(|tag| tag.to_string()).unwrap_or_default());
        }
    }
    tags.sort();
    told(
        &format!("{prefix} {id} GetScheduledToastNotifications {when} {tags:?}"),
        &list,
    );
}

/// Q3, first half: one toast for soon and one for later. Then the program ends.
pub fn schedule(id: &str, prefix: &str) -> Result<()> {
    let notifier = start(id, prefix)?;
    ToastNotificationManager::History()?.ClearWithId(&HSTRING::from(id))?;
    for (tag, seconds) in [("soon", 20), ("later", 900)] {
        let toast = ScheduledToastNotification::CreateScheduledToastNotification(
            &document(&format!("Notice {tag}"))?,
            after(Duration::from_secs(seconds)),
        )?;
        toast.SetTag(&HSTRING::from(tag))?;
        toast.SetGroup(&HSTRING::from(GROUP))?;
        let added = notifier.AddToSchedule(&toast);
        told(&format!("{prefix} {id} AddToSchedule {tag}"), &added);
    }
    waiting(&notifier, id, prefix, "after AddToSchedule");
    Ok(())
}

/// Q3, second half, and the last part of Q4, in a new process.
pub fn scheduled(id: &str, prefix: &str) -> Result<()> {
    let notifier = start(id, prefix)?;
    history_becomes(id, prefix, "the time of 'soon'", &["soon"]);
    waiting(&notifier, id, prefix, "after the time of 'soon'");
    let list = notifier.GetScheduledToastNotifications()?;
    // From the end, should the list follow a removal.
    for index in (0..list.Size()?).rev() {
        let toast = list.GetAt(index)?;
        let what = format!("{prefix} {id} RemoveFromSchedule {}", toast.Tag()?);
        told(&what, &notifier.RemoveFromSchedule(&toast));
    }
    waiting(&notifier, id, prefix, "after RemoveFromSchedule");
    Ok(())
}

/// One toast that stays when the program ends.
pub fn keep(id: &str, prefix: &str) -> Result<()> {
    let notifier = start(id, prefix)?;
    post(&notifier, "stays", GROUP, id, prefix)?;
    thread::sleep(Duration::from_secs(1));
    Ok(())
}

/// Q7: a toast with no `IconUri`, and the screen beside one without a toast.
pub fn look(id: &str, prefix: &str) -> Result<()> {
    let notifier = start(id, prefix)?;
    ToastNotificationManager::History()?.ClearWithId(&HSTRING::from(id))?;
    thread::sleep(Duration::from_secs(8));
    screen::take(prefix, "before.bmp");
    post(&notifier, "look", GROUP, id, prefix)?;
    thread::sleep(Duration::from_millis(2_500));
    screen::take(prefix, "toast.bmp");
    Ok(())
}
