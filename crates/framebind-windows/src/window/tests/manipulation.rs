//! The touchpad's manipulation in the window's state over a fake viewport: only a touchpad's
//! contact goes to it, the pump runs on ticks only while a manipulation runs, no tick is asked at
//! rest, and the viewport goes before the window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use framebind_core::{ScrollInput, ScrollInputPhase};
use framebind_host::host::Log;
use framebind_host::testing::recording_log;
use framebind_host::vsync_arm::NextWake;
use framebind_render::color::Rgba;

use super::super::input::{InputAnswer, InputMessage, InputReads, PointerReading, Readings};
use super::super::state::*;
use super::super::*;
use crate::event_loop::TimerSetting;
use crate::manipulation::{
    DM_POINTERHITTEST, MAX_IDLE_PUMP_NS, ManipulationNews, ManipulationPort, PT_TOUCHPAD, Status,
};
use crate::messages::ScreenPoint;
use crate::messages::pointer::{PT_MOUSE, PT_TOUCH};
use crate::messages::window::WindowRect;
use crate::vsync::VsyncNews;

/// The touchpad's pointer id; 2 is a mouse's and 3 a touch's.
const TOUCHPAD: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    AskTick,
    Contact(u32),
    Update,
    Reset,
    End,
    ClientClosed,
    Destroy,
    Told(ScrollInputPhase),
}

#[derive(Default)]
struct Record {
    steps: RefCell<Vec<Step>>,
    /// What the viewport's next `Update` hands over.
    queued: Cell<ManipulationNews>,
    news: Cell<Option<VsyncNews>>,
    now_ns: Cell<i64>,
}

impl Record {
    fn push(&self, step: Step) {
        self.steps.borrow_mut().push(step);
    }

    fn take(&self) -> Vec<Step> {
        std::mem::take(&mut *self.steps.borrow_mut())
    }
}

struct Viewport(Rc<Record>);

impl ManipulationPort for Viewport {
    fn contact(&self, pointer_id: u32) -> bool {
        self.0.push(Step::Contact(pointer_id));
        true
    }

    fn update(&self) -> ManipulationNews {
        self.0.push(Step::Update);
        self.0.queued.take()
    }

    /// The centre reads 0; whatever was queued is the reset's own news, thrown away.
    fn reset(&self) -> Option<(f32, f32)> {
        self.0.push(Step::Reset);
        self.0.queued.take();
        Some((0.0, 0.0))
    }

    fn end(&self) {
        self.0.push(Step::End);
    }
}

struct Calls {
    record: Rc<Record>,
    viewport: Viewport,
}

impl WindowCalls for Calls {
    fn now_ns(&self) -> i64 {
        self.record.now_ns.get()
    }
    fn set_timer(&self, _setting: TimerSetting) -> bool {
        true
    }
    fn set_check_timer(&self, _delay_ms: u32) -> bool {
        true
    }
    fn erase(&self, _context: usize, _color: Rgba) {}
    fn ask_tick(&self) {
        self.record.push(Step::AskTick);
    }
    fn vsync_news(&self) -> VsyncNews {
        self.record.news.take().unwrap_or(VsyncNews::Nothing)
    }
    fn end_vsync(&self) {}
    fn suggested_rect(&self, _lparam: isize) -> [i32; 4] {
        [0; 4]
    }
    fn place(&self, _rect: WindowRect) {}
    fn show(&self, _how: ShowAs) {}
    fn destroy(&self) {
        self.record.push(Step::Destroy);
    }
    fn set_cursor(&self, _system_cursor: u16) {}
    fn manipulation(&self) -> &dyn ManipulationPort {
        &self.viewport
    }
}

/// Pointer 1 is a touchpad, 2 a mouse and 3 a touch, all at (50, 40) on a client area at (10, 10).
impl InputReads for Calls {
    fn pointer_readings(&self, id: u16, _history: bool, into: &mut Readings) {
        let pointer_type = match id {
            1 => PT_TOUCHPAD,
            2 => PT_MOUSE,
            3 => PT_TOUCH,
            _ => return,
        };
        into.push(PointerReading {
            pointer_type,
            at: ScreenPoint { x_px: 50, y_px: 40 },
            ..PointerReading::default()
        });
    }
    fn client_origin(&self) -> Option<ScreenPoint> {
        Some(ScreenPoint { x_px: 10, y_px: 10 })
    }
    fn mouse_is_pointer(&self) -> bool {
        true
    }
    fn message_position(&self) -> ScreenPoint {
        ScreenPoint::default()
    }
    fn modifiers(&self) -> framebind_core::Modifiers {
        framebind_core::Modifiers::default()
    }
    fn base_character(&self, _virtual_key: u16) -> Option<char> {
        None
    }
    fn wheel_units(&self, _horizontal: bool) -> u32 {
        3
    }
}

struct Client(Rc<Record>, Rc<RefCell<Vec<ScrollInput>>>);

impl WindowClient for Client {
    fn event(&mut self, _event: WindowEvent, _now_ns: i64) -> Answer {
        Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
    }

    fn input(&mut self, message: InputMessage, _now_ns: i64) -> InputAnswer {
        if let InputMessage::Touchpad(scroll) = message {
            self.0.push(Step::Told(scroll.phase));
            self.1.borrow_mut().push(scroll);
        }
        InputAnswer {
            taken: true,
            answer: Answer::new(NextWake::Unchanged, WindowAsk::Nothing),
        }
    }

    fn close(self: Box<Self>) -> i32 {
        self.0.push(Step::ClientClosed);
        0
    }
}

struct Rig {
    window: WindowState<Calls>,
    record: Rc<Record>,
    told: Rc<RefCell<Vec<ScrollInput>>>,
}

fn rig() -> Rig {
    let record = Rc::new(Record::default());
    let told = Rc::default();
    let (_, log) = recording_log();
    let log: Log = Arc::new(log);
    let client = Box::new(Client(Rc::clone(&record), Rc::clone(&told)));
    let calls = Calls {
        record: Rc::clone(&record),
        viewport: Viewport(Rc::clone(&record)),
    };
    Rig {
        window: WindowState::new(client, calls, log, 96),
        record,
        told,
    }
}

impl Rig {
    fn hit_test(&self, pointer: usize) -> Option<isize> {
        self.window.message(DM_POINTERHITTEST, pointer, 0)
    }

    /// One vsync tick, `ms` ms after the start, with `news` for its `Update`.
    fn tick(&self, ms: i64, news: ManipulationNews) {
        self.record.now_ns.set(ms * 1_000_000);
        self.record.queued.set(news);
        self.record.news.set(Some(VsyncNews::Tick));
        let _ = self.window.message(WM_VSYNC, 0, 0);
    }

    fn told(&self, steps: &[Step]) -> Vec<ScrollInputPhase> {
        steps
            .iter()
            .filter_map(|step| match step {
                Step::Told(phase) => Some(*phase),
                _ => None,
            })
            .collect()
    }
}

fn news(status: Option<Status>, y_px: Option<f32>) -> ManipulationNews {
    ManipulationNews {
        status,
        transform: y_px.map(|y_px| (0.0, y_px)),
    }
}

fn moved(y_px: f32) -> ManipulationNews {
    news(None, Some(y_px))
}

const NOTHING: ManipulationNews = ManipulationNews {
    status: None,
    transform: None,
};

#[test]
fn only_a_touchpad_gets_a_contact() {
    let rig = rig();
    assert_eq!(rig.hit_test(2), None, "a mouse is Windows'");
    assert_eq!(rig.hit_test(3), None, "a touch is Windows'");
    assert_eq!(rig.hit_test(9), None, "a pointer Windows refuses");
    assert_eq!(rig.record.take(), []);
    assert_eq!(
        rig.hit_test(TOUCHPAD | 0x1234_0000),
        Some(0),
        "the high word is not the id"
    );
    assert_eq!(
        rig.record.take(),
        [Step::Reset, Step::Contact(1), Step::AskTick],
        "the viewport goes to the centre first"
    );
}

#[test]
fn the_pump_runs_only_while_a_manipulation_runs() {
    let rig = rig();
    rig.tick(0, NOTHING);
    assert_eq!(rig.record.take(), [], "no contact, no Update");

    rig.hit_test(TOUCHPAD);
    rig.record.take();
    rig.tick(0, news(Some(Status::Running), Some(10.0)));
    rig.tick(16, moved(25.0));
    rig.tick(32, news(Some(Status::Idle), None));
    let steps = rig.record.take();
    let updates = steps.iter().filter(|step| **step == Step::Update).count();
    assert_eq!(updates, 3, "one each tick: {steps:?}");
    assert!(matches!(
        rig.told(&steps).as_slice(),
        [
            ScrollInputPhase::Begin,
            ScrollInputPhase::Update,
            ScrollInputPhase::Update,
            ScrollInputPhase::End { .. }
        ]
    ));
    let first = rig.told.borrow()[0];
    assert_eq!((first.x_px, first.y_px, first.dy_px), (40.0, 30.0, 10.0));
    let reset = steps.iter().position(|step| *step == Step::Reset);
    let end = steps
        .iter()
        .position(|step| matches!(step, Step::Told(ScrollInputPhase::End { .. })));
    assert!(
        reset.is_some() && reset < end,
        "the viewport goes back at the end: {steps:?}"
    );

    rig.tick(64, moved(5_000.0));
    assert_eq!(rig.record.take(), [], "no Update after the end");
}

#[test]
fn a_lost_ready_ends_by_the_status_read() {
    let rig = rig();
    rig.hit_test(TOUCHPAD);
    rig.tick(0, news(Some(Status::Running), Some(10.0)));
    // The handler's READY is lost; `GetStatus` says the run is over.
    rig.tick(16, news(Some(Status::Idle), None));
    let steps = rig.record.take();
    assert!(matches!(
        rig.told(&steps).last(),
        Some(ScrollInputPhase::End { .. })
    ));
    rig.tick(32, NOTHING);
    assert_eq!(rig.record.take(), [], "the pump stopped");
}

#[test]
fn a_reset_after_running_is_no_move() {
    let rig = rig();
    rig.hit_test(TOUCHPAD);
    rig.tick(0, news(Some(Status::Running), Some(10.0)));
    rig.tick(16, news(Some(Status::Idle), None));
    rig.hit_test(TOUCHPAD);
    rig.record.take();
    rig.tick(100, news(Some(Status::Running), Some(3.0)));
    let moves: Vec<_> = rig
        .told
        .borrow()
        .iter()
        .map(|scroll| scroll.dy_px)
        .collect();
    assert_eq!(
        moves,
        [10.0, 10.0, 0.0, 3.0, 3.0],
        "Begin, Update, End, Begin, Update"
    );
}

#[test]
fn no_tick_is_asked_at_rest() {
    let rig = rig();
    rig.hit_test(TOUCHPAD);
    rig.record.take();
    let mut asked = 0;
    let mut ms = 0;
    while ms < 2 * MAX_IDLE_PUMP_NS / 1_000_000 {
        rig.tick(ms, NOTHING);
        asked += rig
            .record
            .take()
            .iter()
            .filter(|step| **step == Step::AskTick)
            .count();
        ms += 4;
    }
    let expected = (MAX_IDLE_PUMP_NS / 1_000_000 / 4) as usize;
    assert_eq!(asked, expected, "2 s of ticks at 250 Hz, then none");
    rig.tick(100_000, NOTHING);
    assert_eq!(rig.record.take(), [], "at rest: no Update, no tick");
}

#[test]
fn the_viewport_goes_before_the_window() {
    let rig = rig();
    rig.window.close();
    assert_eq!(
        rig.record.take(),
        [Step::ClientClosed, Step::End, Step::Destroy],
        "the client, then the viewport, then the window"
    );
}
