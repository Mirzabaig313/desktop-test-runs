//! A shell that keeps what is on screen, and does as a test planned.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::tray_rules::{Bar, Refusal};
use crate::tray_surface::{Balloon, NoButton, Notice, Tray, Window};

/// A hang guard only.
pub(super) const LONG: Duration = Duration::from_secs(10);

pub(super) const APP: Window = Window(0x100);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Icon {
    pub(super) window: Window,
    pub(super) tip: String,
    /// The balloons raised since the last one was taken away.
    pub(super) balloons: Vec<String>,
}

/// A call to park: its name, where it says that it came, and what it waits for.
pub(super) struct Gate {
    pub(super) call: &'static str,
    pub(super) entered: Sender<()>,
    pub(super) opened: Receiver<()>,
}

pub(super) struct Desktop {
    pub(super) windows: Vec<Window>,
    pub(super) is_visible: bool,
    pub(super) raises_balloons: bool,
    pub(super) app_name: Option<String>,
    pub(super) icon: Option<Icon>,
    pub(super) bar: Bar,
    /// The tooltip each icon was added with.
    pub(super) first_tips: Vec<String>,
    /// The last tooltip and balloons an icon had. A Windows keeps them when the icon goes.
    pub(super) last_told: Option<(String, Vec<String>)>,
    /// How many of the next calls about the icon are refused, whatever is there.
    pub(super) refused: usize,
    /// The call after this many has no answer.
    pub(super) unanswered_after: Option<usize>,
    /// After the first many calls the second many are refused.
    pub(super) refused_after: Option<(usize, usize)>,
    /// Every tooltip that a call carried out since the test began or cleared it.
    pub(super) titles: Vec<String>,
    pub(super) pauses: usize,
    /// Every call that asks for a change, in order.
    pub(super) calls: Vec<&'static str>,
    /// How many of the next calls about the icon have no answer.
    pub(super) unanswered: usize,
    /// Such a call is carried out all the same.
    pub(super) lands_unanswered: bool,
    pub(super) has_button: bool,
    pub(super) gates: Vec<Gate>,
}

#[derive(Clone)]
pub(super) struct FakeTray(Arc<Mutex<Desktop>>);

impl FakeTray {
    pub(super) fn new() -> FakeTray {
        FakeTray(Arc::new(Mutex::new(Desktop {
            windows: vec![APP],
            is_visible: true,
            raises_balloons: true,
            app_name: Some("App".to_owned()),
            icon: None,
            bar: Bar::None,
            first_tips: Vec::new(),
            last_told: None,
            refused: 0,
            unanswered_after: None,
            refused_after: None,
            titles: Vec::new(),
            pauses: 0,
            calls: Vec::new(),
            unanswered: 0,
            lands_unanswered: false,
            has_button: true,
            gates: Vec::new(),
        })))
    }

    pub(super) fn desktop(&self) -> MutexGuard<'_, Desktop> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn take_calls(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.desktop().calls)
    }

    pub(super) fn tip(&self) -> Option<String> {
        self.desktop().icon.as_ref().map(|icon| icon.tip.clone())
    }

    pub(super) fn balloons(&self) -> Vec<String> {
        let desktop = self.desktop();
        let icon = desktop.icon.as_ref();
        icon.map(|icon| icon.balloons.clone()).unwrap_or_default()
    }

    /// Notes the call, waits where the test parks it, and gives the desktop back.
    fn enter(&self, call: &'static str) -> MutexGuard<'_, Desktop> {
        let mut desktop = self.desktop();
        desktop.calls.push(call);
        let at = desktop.gates.iter().position(|gate| gate.call == call);
        let Some(at) = at else {
            return desktop;
        };
        let gate = desktop.gates.remove(at);
        drop(desktop);
        gate.entered.send(()).expect("the test waits");
        gate.opened.recv_timeout(LONG).expect("the gate opens");
        self.desktop()
    }

    fn icon_call(
        &self,
        call: &'static str,
        carry_out: impl FnOnce(&mut Desktop) -> bool,
    ) -> Result<(), Refusal> {
        let mut desktop = self.enter(call);
        match desktop.unanswered_after.take() {
            Some(0) => desktop.unanswered = 1,
            Some(left) => desktop.unanswered_after = Some(left - 1),
            None => {}
        }
        match desktop.refused_after.take() {
            Some((0, count)) => desktop.refused = count,
            Some((left, count)) => desktop.refused_after = Some((left - 1, count)),
            None => {}
        }
        if desktop.unanswered > 0 {
            desktop.unanswered -= 1;
            if desktop.lands_unanswered {
                carry_out(&mut desktop);
            }
            return Err(Refusal::NoAnswer);
        }
        if desktop.refused > 0 {
            desktop.refused -= 1;
            return Err(Refusal::Refused);
        }
        carry_out(&mut desktop)
            .then_some(())
            .ok_or(Refusal::Refused)
    }
}

fn is_icon_of(desktop: &Desktop, window: Window) -> bool {
    let icon = desktop.icon.as_ref();
    icon.is_some_and(|icon| icon.window == window)
}

fn change(icon: &mut Icon, notice: &Notice<'_>) {
    icon.tip = notice.tip.to_owned();
    match notice.balloon {
        Balloon::Keep => {}
        Balloon::Empty => icon.balloons.clear(),
        Balloon::Raise(text) => icon.balloons.push(text.to_owned()),
    }
}

impl Tray for FakeTray {
    fn app_window(&self) -> Option<Window> {
        let desktop = self.desktop();
        let window = desktop.windows.first().copied();
        window.filter(|_| desktop.is_visible)
    }

    fn is_ours(&self, window: Window) -> bool {
        self.desktop().windows.contains(&window)
    }

    fn app_name(&self) -> Option<String> {
        self.desktop().app_name.clone()
    }

    fn raises_balloons(&self) -> bool {
        self.desktop().raises_balloons
    }

    fn add_icon(&self, window: Window, tip: &str) -> Result<(), Refusal> {
        self.icon_call("add", |desktop| {
            if desktop.icon.is_some() || !desktop.windows.contains(&window) {
                return false;
            }
            desktop.first_tips.push(tip.to_owned());
            desktop.titles.push(tip.to_owned());
            desktop.last_told = Some((tip.to_owned(), Vec::new()));
            desktop.icon = Some(Icon {
                window,
                tip: tip.to_owned(),
                balloons: Vec::new(),
            });
            true
        })
    }

    fn change_icon(&self, window: Window, notice: &Notice<'_>) -> Result<(), Refusal> {
        self.icon_call("change", |desktop| {
            let is_there = is_icon_of(desktop, window);
            if let Some(icon) = desktop.icon.as_mut().filter(|_| is_there) {
                change(icon, notice);
                desktop.titles.push(icon.tip.clone());
                desktop.last_told = Some((icon.tip.clone(), icon.balloons.clone()));
            }
            is_there
        })
    }

    fn find_icon(&self, window: Window) -> Result<(), Refusal> {
        self.icon_call("find", |desktop| is_icon_of(desktop, window))
    }

    fn delete_icon(&self, window: Window) -> Result<(), Refusal> {
        self.icon_call("delete", |desktop| {
            let is_there = is_icon_of(desktop, window);
            if is_there {
                desktop.icon = None;
            }
            is_there
        })
    }

    fn pause(&self, ms: u32) {
        assert_eq!(ms, 500);
        self.desktop().pauses += 1;
    }

    fn set_bar(&self, _window: Window, bar: Bar) -> Result<(), NoButton> {
        let mut desktop = self.enter("bar");
        if !desktop.has_button {
            return Err(NoButton);
        }
        desktop.bar = bar;
        Ok(())
    }
}
