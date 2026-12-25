//! The dialog: its focus trap, Back, actions and announcement, its size and theme, and what it
//! does with a chained dialog or a snackbar shown above it.

use framebind_core::testing;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Action, Role, TreeUpdate};
use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BackEvent, BuildCx, ElementId, Env, Key, KeyEvent, Signal, View, signal,
};

use super::accessibility::{act, all, labelled, summary, tree};
use super::snackbar::shows;
use super::{
    NONE, SHIFT, Slot, app_at, bounds, fills_at, label, middle, painter, premul, probe, run_frames,
    tap,
};
use crate::{button, column, default_theme, dialog, navigator, show_snackbar, snackbar_host, text};

/// The labels of every button in the tree, in order.
pub(super) fn buttons(u: &TreeUpdate) -> Vec<String> {
    all(u, Role::Button)
        .into_iter()
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .collect()
}

/// The focused element now.
pub(super) fn focused(app: &mut App, env: Env) -> Option<ElementId> {
    app.update(move || env.focus.get_untracked())
}

pub(super) struct DialogFixture {
    pub(super) env: Env,
    pub(super) open: Signal<bool>,
    title: Signal<&'static str>,
    pub(super) opener: ElementId,
    pub(super) behind: Rc<Cell<u32>>,
    pub(super) deleted: Rc<Cell<u32>>,
}

/// What a dialog screen hands its test once built: the env, `open`, the title and the Open
/// button.
pub(super) type DialogOut =
    Rc<RefCell<Option<(Env, Signal<bool>, Signal<&'static str>, ElementId)>>>;

/// A screen with "Behind" and "Open" buttons and a dialog "Delete note?" with a body and the
/// actions Cancel and Delete.
pub(super) fn dialog_screen(
    dismissible: bool,
    behind: &Rc<Cell<u32>>,
    deleted: &Rc<Cell<u32>>,
    out: &DialogOut,
) -> impl View + use<> {
    let (b, d, o) = (behind.clone(), deleted.clone(), out.clone());
    move |cx: &mut BuildCx| {
        let open = signal(false);
        let title = signal("Delete note?");
        let opener = Slot::default();
        let root = column((
            button(label("Behind")).on_tap(move || b.set(b.get() + 1)),
            probe(
                button(label("Open")).on_tap(move || open.set(true)),
                &opener,
            ),
            dialog(
                open,
                move || title.get().to_owned(),
                text(label("It cannot be undone.")),
            )
            .button(label("Cancel"), || {})
            .button(label("Delete"), move || d.set(d.get() + 1))
            .dismissible(dismissible),
        ))
        .grow(1.0)
        .build(cx);
        *o.borrow_mut() = Some((cx.env(), open, title, opener.get().expect("built")));
        root
    }
}

/// [`dialog_app_in`] with the user's animations off: the dialog opens and closes in one
/// frame, so these tests see its settled look at once.
pub(super) fn dialog_app(dismissible: bool, w: u32) -> (App, DialogFixture) {
    dialog_app_in(dismissible, w, true)
}

/// The [`dialog_screen`] app, with `Env::reduce_motion` set to `reduce_motion`.
pub(super) fn dialog_app_in(
    dismissible: bool,
    w: u32,
    reduce_motion: bool,
) -> (App, DialogFixture) {
    let behind = Rc::new(Cell::new(0));
    let deleted = Rc::new(Cell::new(0));
    let out = Rc::new(RefCell::new(None));
    let screen = dialog_screen(dismissible, &behind, &deleted, &out);
    let mut app = app_at(w, 1.0, move || screen);
    app.set_reduce_motion(reduce_motion);
    let (env, open, title, opener) = out.borrow_mut().take().expect("built");
    (
        app,
        DialogFixture {
            env,
            open,
            title,
            opener,
            behind,
            deleted,
        },
    )
}

fn is_open(app: &mut App, d: &DialogFixture) -> bool {
    let open = d.open;
    app.update(move || open.get_untracked())
}

#[test]
fn a_dialog_traps_focus_and_restores_it() {
    let (mut app, d) = dialog_app(true, 400);
    assert_eq!(
        buttons(&tree(&mut app)),
        ["Behind", "Open"],
        "closed: not there"
    );
    // Tab to Open, and open it with Enter.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focused(&mut app, d.env), Some(d.opener));
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert!(is_open(&mut app, &d));
    app.frame(0).expect("the dialog paints");
    let u = tree(&mut app);
    let (dialog_node, node) = labelled(&u, Role::Dialog, "Delete note?");
    assert!(node.is_modal());
    assert_eq!(u.focus, dialog_node, "the focus moved into the dialog");
    assert_eq!(buttons(&u), ["Cancel", "Delete"], "nothing behind it");
    let [cancel, delete] = ["Cancel", "Delete"].map(|l| labelled(&u, Role::Button, l).0);
    // Tab and Shift+Tab go round inside it.
    for expected in [cancel, delete, cancel, delete] {
        assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
        assert_eq!(tree(&mut app).focus, expected);
    }
    for expected in [cancel, delete] {
        assert!(app.key_event(KeyEvent::new(Key::Tab, SHIFT)));
        assert_eq!(tree(&mut app).focus, expected);
    }
    // Delete (focused now) closes it: the focus is back on Open.
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(d.deleted.get(), 1);
    assert!(!is_open(&mut app, &d));
    assert_eq!(focused(&mut app, d.env), Some(d.opener));
    app.frame(0).expect("the dialog leaves");
    assert_eq!(buttons(&tree(&mut app)), ["Behind", "Open"]);

    // Closed by whoever owns `open`: the dialog follows, and gives the focus back too.
    app.update(|| d.open.set(true));
    app.frame(0);
    assert_ne!(focused(&mut app, d.env), Some(d.opener));
    app.update(|| d.open.set(false));
    assert_eq!(focused(&mut app, d.env), Some(d.opener));
}

#[test]
fn back_closes_a_dialog_and_nothing_behind_is_reachable() {
    let (mut app, d) = dialog_app(true, 400);
    let u = tree(&mut app);
    let behind = labelled(&u, Role::Button, "Behind").0;
    let behind_at = middle(bounds(&u, behind));
    assert!(!app.can_go_back());
    app.update(|| d.open.set(true));
    app.frame(0);
    assert!(app.can_go_back(), "the dialog takes Back");
    // Nothing behind it can be acted on: not by a service, nor by a touch (the scrim takes
    // it, and closes the dialog).
    let _ = tree(&mut app);
    assert!(!act(&mut app, behind, Action::Click));
    tap(&mut app, behind_at.0, behind_at.1);
    assert_eq!(d.behind.get(), 0);
    assert!(!is_open(&mut app, &d), "a tap on the scrim closes it");

    // Back closes it, and then it is the platform's again.
    app.update(|| d.open.set(true));
    app.frame(0);
    assert!(app.back(BackEvent::Started {
        edge: framebind_core::BackEdge::Left
    }));
    assert!(app.back(BackEvent::Progress { fraction: 0.5 }));
    assert!(app.back(BackEvent::Cancelled));
    assert!(is_open(&mut app, &d), "a cancelled gesture leaves it open");
    assert!(app.back(BackEvent::Invoked));
    assert!(!is_open(&mut app, &d));
    app.frame(0);
    assert!(!app.can_go_back());
    assert!(!app.back(BackEvent::Invoked));
    let _ = tree(&mut app);
    assert!(act(&mut app, behind, Action::Click));
    assert_eq!(d.behind.get(), 1, "reachable again");
}

#[test]
fn a_dialog_that_is_not_dismissible_stays_until_an_action() {
    let (mut app, d) = dialog_app(false, 400);
    let u = tree(&mut app);
    let behind_at = middle(bounds(&u, labelled(&u, Role::Button, "Behind").0));
    app.update(|| d.open.set(true));
    app.frame(0);
    assert!(app.back(BackEvent::Invoked), "taken, so the screen stays");
    tap(&mut app, behind_at.0, behind_at.1);
    assert!(is_open(&mut app, &d));
    assert_eq!(d.behind.get(), 0);
    let u = tree(&mut app);
    assert!(act(
        &mut app,
        labelled(&u, Role::Button, "Cancel").0,
        Action::Click
    ));
    assert!(!is_open(&mut app, &d));
    assert_eq!(d.deleted.get(), 0);
}

#[test]
fn a_gone_dialog_leaves_no_overlay() {
    let behind = Rc::new(Cell::new(0));
    let deleted = Rc::new(Cell::new(0));
    let out = Rc::new(RefCell::new(None));
    let nav_slot = Rc::new(Cell::new(None));
    let (o, n, b, dd) = (
        out.clone(),
        nav_slot.clone(),
        behind.clone(),
        deleted.clone(),
    );
    let mut app = app_at(400, 1.0, move || {
        let (nav, view) = navigator(|_| column((text(label("Home")),)));
        n.set(Some(nav));
        nav.push(move || dialog_screen(true, &b, &dd, &o));
        column((view,)).grow(1.0)
    });
    app.set_reduce_motion(true);
    let nav = nav_slot.get().expect("built");
    let mut ns = 0;
    run_frames(&mut app, &mut ns, 60);
    let (env, open, _, _) = out.borrow_mut().take().expect("pushed");
    app.update(|| open.set(true));
    run_frames(&mut app, &mut ns, 2);
    let scrim = premul(default_theme(false).colors.scrim);
    assert!(fills_at(&mut app, ns).contains(&scrim), "open");
    let u = tree(&mut app);
    assert_eq!(all(&u, Role::Dialog).len(), 1);

    // The screen goes, the dialog open: its scrim, its trap and its Back go with it.
    app.update(|| assert!(nav.pop()));
    run_frames(&mut app, &mut ns, 120);
    assert_eq!(app.update(|| nav.depth()), 1);
    assert!(!fills_at(&mut app, ns).contains(&scrim), "no scrim left");
    let u = tree(&mut app);
    assert!(all(&u, Role::Dialog).is_empty(), "{:?}", summary(&u));
    assert!(
        u.nodes.iter().any(|(_, n)| n.value() == Some("Home")),
        "the screen below is read again"
    );
    assert!(!app.can_go_back(), "no Back left behind");
    assert_eq!(focused(&mut app, env), None, "the focus went with it");
    assert!(app.take_warnings().is_empty());
}

#[test]
fn a_dialog_announces_its_title_once() {
    let (mut app, d) = dialog_app(true, 400);
    app.set_accessibility_active(true);
    app.update(|| d.open.set(true));
    assert_eq!(
        AppCounts::of(&app).pending_announcements,
        1,
        "its title, when it opens"
    );
    // Setting `open` again, repainting, or a new title says nothing more.
    app.update(|| d.open.set(true));
    app.update(|| d.title.set("Delete this note?"));
    assert_eq!(AppCounts::of(&app).pending_announcements, 1);
    let u = tree(&mut app);
    let said: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.live().is_some())
        .filter_map(|(_, n)| n.value())
        .collect();
    assert_eq!(
        said,
        ["Delete note?"],
        "polite, with the title it opened with"
    );
    assert!(
        u.nodes
            .iter()
            .filter(|(_, n)| n.live().is_some())
            .all(|(_, n)| n.live() == Some(accesskit::Live::Polite))
    );
    app.frame(0);
    assert_eq!(AppCounts::of(&app).pending_announcements, 0);
    // Closing says nothing; each opening says it once.
    app.update(|| d.open.set(false));
    assert_eq!(AppCounts::of(&app).pending_announcements, 0);
    app.update(|| d.open.set(true));
    assert_eq!(AppCounts::of(&app).pending_announcements, 1);
}

#[test]
fn a_dialog_is_centred_capped_in_width_inside_the_safe_area_and_themed() {
    // Wide: 560 dp, centred.
    let (mut app, d) = dialog_app(true, 1600);
    app.update(|| d.open.set(true));
    app.frame(0);
    let u = tree(&mut app);
    let card = bounds(&u, labelled(&u, Role::Dialog, "Delete note?").0);
    assert_eq!(card.x1 - card.x0, 560.0);
    assert_eq!(card.x0, (1600.0 - 560.0) / 2.0);
    let middle_y = (card.y0 + card.y1) / 2.0;
    assert!((middle_y - 400.0).abs() < 0.5, "centred: {card:?}");

    // Narrow: the screen less 16 dp a side, and the safe area too.
    let (mut app, builds, open) = narrow_dialog_app();
    app.update(|| open.set(true));
    app.frame(0);
    let u = tree(&mut app);
    let card = bounds(&u, labelled(&u, Role::Dialog, "Delete note?").0);
    assert_eq!((card.x0, card.x1), (40.0, 384.0), "inside the safe area");
    let height = card.y1 - card.y0;

    themed_and_following_text_settings(&mut app, height);
    assert_eq!(builds.get(), 1, "no rebuild");
    // Its actions are drawn at the control height; the hit outset reaches the 48 dp target.
    let u = tree(&mut app);
    let cancel = bounds(&u, labelled(&u, Role::Button, "Cancel").0);
    assert!(cancel.y1 - cancel.y0 >= 44.0);
}

/// A 400 × 800 dp app at scale 1 over [`dialog_screen`], with a 24 dp safe area on the left;
/// its build count and the dialog's `open`.
fn narrow_dialog_app() -> (App, Rc<Cell<u32>>, Signal<bool>) {
    let builds = Rc::new(Cell::new(0));
    let behind = Rc::new(Cell::new(0));
    let deleted = Rc::new(Cell::new(0));
    let out = Rc::new(RefCell::new(None));
    let screen = Rc::new(RefCell::new(Some(dialog_screen(
        true, &behind, &deleted, &out,
    ))));
    let bb = builds.clone();
    let mut app = App::new(painter(), move || {
        let view = screen.borrow_mut().take().expect("built once");
        bb.set(bb.get() + 1);
        view
    });
    app.set_reduce_motion(true);
    app.set_viewport(400, 800, 1.0);
    app.set_safe_area(framebind_core::Edges {
        start: 24.0,
        ..framebind_core::Edges::ZERO
    });
    app.frame(0).expect("frame");
    let (_, open, _, _) = out.borrow_mut().take().expect("built");
    (app, builds, open)
}

/// The open dialog of [`narrow_dialog_app`], `height` dp tall: the theme's colours in both
/// themes, bold glyphs, and a taller card at font scale 2.
fn themed_and_following_text_settings(app: &mut App, height: f64) {
    // The theme's colours, in both themes, with no rebuild.
    for dark in [false, true] {
        app.set_system_dark(dark);
        let c = default_theme(dark).colors;
        let fills = fills_at(app, 0);
        let scrim = fills.iter().position(|f| *f == premul(c.scrim));
        // The card is the sheet material: `Surface` in light, `Fill` in the dark theme.
        let card = if dark { c.fill } else { c.surface };
        let surface = fills.iter().rposition(|f| *f == premul(card));
        assert!(
            scrim.is_some() && surface > scrim,
            "dark={dark}: the card above the scrim"
        );
    }
    // Text follows the bold-text setting (heavier glyphs) and the font scale: the card grows.
    let uvs = |app: &mut App| {
        app.repaint_all();
        let f = app.frame(0).expect("drawn");
        testing::instances(&f.scene)
            .glyphs
            .iter()
            .map(|g| g.uv)
            .collect::<Vec<_>>()
    };
    let regular = uvs(app);
    app.set_font_weight_adjustment(300);
    assert_ne!(uvs(app), regular, "bold text redraws the dialog's text");
    app.set_font_scale(2.0);
    app.frame(0);
    let u = tree(app);
    let card = bounds(&u, labelled(&u, Role::Dialog, "Delete note?").0);
    assert!(card.y1 - card.y0 > height + 20.0, "{height} → {card:?}");
}

#[test]
fn dialog_keeps_at_most_three_actions_and_warns() {
    let mut app = app_at(400, 1.0, || {
        column((
            dialog(signal(true), label("Pick"), text(label("One of these.")))
                .button(label("A"), || {})
                .button(label("B"), || {})
                .button(label("C"), || {})
                .button(label("D"), || {}),
        ))
        .grow(1.0)
    });
    app.frame(0);
    assert_eq!(buttons(&tree(&mut app)), ["A", "B", "C"]);
    let warnings = app.take_warnings();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].kind, "DialogButtonsCut");
    assert_eq!(warnings[0].count, 1);
}

/// What [`actions_app`] hands its tests.
pub(super) struct Actions {
    env: Env,
    pub(super) open: Signal<bool>,
    pub(super) second: Signal<bool>,
    /// Keeps the box holding "Open".
    alive: Signal<bool>,
    behind: ElementId,
    opener: Slot,
}

/// A screen with "Behind", "Open" (in a box that is there while `alive`) and two dialogs. The
/// second, "Next", is built first. The first, "First", has the actions "Again" (opens itself
/// again), "Elsewhere" (moves the focus to Behind) and "Chain" (opens "Next").
fn actions_app() -> (App, Actions) {
    actions_app_in(true)
}

/// [`actions_app`], with "Next" built before "First" when `next_first`, after it otherwise.
pub(super) fn actions_app_in(next_first: bool) -> (App, Actions) {
    let out: Rc<RefCell<Option<Actions>>> = Rc::default();
    let o = out.clone();
    let app = app_at(400, 1.0, move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            let (open, second, alive) = (signal(false), signal(false), signal(true));
            let (behind, opener) = (Slot::default(), Slot::default());
            let (b, op) = (behind.clone(), opener.clone());
            let holder = move |cx: &mut BuildCx| {
                let e = cx.element();
                cx.bind_children(e, move |cx| {
                    if !alive.get() {
                        return Vec::new();
                    }
                    let open_button = button(label("Open")).on_tap(move || open.set(true));
                    vec![probe(open_button, &op).build(cx)]
                });
                e
            };
            let next = dialog(second, label("Next"), text(label("The second one.")))
                .button(label("Done"), || {});
            let first = dialog(open, label("First"), text(label("The first one.")))
                .button(label("Again"), move || open.set(true))
                .button(label("Elsewhere"), move || env.focus.set(b.get()))
                .button(label("Chain"), move || second.set(true));
            let (d1, d2) = if next_first {
                (next, first)
            } else {
                (first, next)
            };
            let root = column((
                probe(button(label("Behind")).on_tap(|| {}), &behind),
                holder,
                d1,
                d2,
            ))
            .grow(1.0)
            .build(cx);
            *o.borrow_mut() = Some(Actions {
                env,
                open,
                second,
                alive,
                behind: behind.get().expect("built"),
                opener,
            });
            root
        }
    });
    let a = out.borrow_mut().take().expect("built");
    (app, a)
}

/// Clicks the one button named `name` through the keyboard: focus it, then Enter.
fn press(app: &mut App, env: Env, name: &str) {
    let u = tree(app);
    let id = labelled(&u, Role::Button, name).0;
    assert!(act(app, id, Action::Focus), "{name} takes the focus");
    let at = app.update(move || env.focus.get_untracked());
    assert!(at.is_some(), "{name} focused");
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)), "{name}");
}

/// An action that opens its dialog again keeps it open (no second
/// announcement, the focus stays in it); one that moves the focus keeps that move.
#[test]
fn dialog_action_may_reopen_it_or_move_focus() {
    let (mut app, a) = actions_app();
    app.set_accessibility_active(true);
    app.update(|| a.open.set(true));
    app.frame(0);
    assert_eq!(AppCounts::of(&app).pending_announcements, 1);
    let _ = tree(&mut app);
    press(&mut app, a.env, "Again");
    assert!(app.update(|| a.open.get_untracked()), "still open");
    assert_eq!(
        AppCounts::of(&app).pending_announcements,
        0,
        "not announced again"
    );
    let u = tree(&mut app);
    let again = labelled(&u, Role::Button, "Again").0;
    assert_eq!(u.focus, again, "the focus stays in the dialog");
    app.frame(0);

    press(&mut app, a.env, "Elsewhere");
    assert!(!app.update(|| a.open.get_untracked()));
    assert_eq!(
        focused(&mut app, a.env),
        Some(a.behind),
        "the action's move is kept"
    );
}

/// The focus goes back only to an element that is still there. A
/// dialog opened from another one's action, and built before it, gives it back to that
/// action's button, closed with its dialog and so out of the tree: the app clears a focus on a
/// detached element, so it ends on nothing (the documented limit).
#[test]
fn a_dialog_gives_the_focus_back_only_to_what_is_still_there() {
    let (mut app, a) = actions_app();
    let opener = a.opener.get().expect("built");
    app.update(|| a.env.focus.set(Some(opener)));
    app.update(|| a.open.set(true));
    app.frame(0);
    // The element the focus came from goes while the dialog is open.
    app.update(|| a.alive.set(false));
    app.frame(0);
    app.update(|| a.open.set(false));
    assert_eq!(
        focused(&mut app, a.env),
        None,
        "not to an element that is gone"
    );

    // The chain: First's Chain opens Next, which records Chain's button (focused then).
    app.update(|| a.open.set(true));
    app.frame(0);
    let u = tree(&mut app);
    let node = labelled(&u, Role::Button, "Chain").0;
    assert!(act(&mut app, node, Action::Focus));
    let chain = focused(&mut app, a.env);
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_ne!(focused(&mut app, a.env), chain, "into Next");
    app.frame(0);
    let u = tree(&mut app);
    assert_eq!(buttons(&u), ["Done"], "Next is open, First closed");
    app.update(|| a.second.set(false));
    app.frame(0);
    assert!(chain.is_some());
    assert_eq!(
        focused(&mut app, a.env),
        None,
        "Chain's button is out of the tree: the focus ends on nothing (the limit)"
    );
}

/// The dialog itself never writes a focus on an element that is gone: every value the focus
/// signal takes while it closes is seen, not only the one the app leaves after its own check.
#[test]
fn a_closing_dialog_never_writes_the_focus_to_an_element_that_is_gone() {
    let (mut app, a) = actions_app();
    let opener = a.opener.get().expect("built");
    let focus = a.env.focus;
    let written: Rc<RefCell<Vec<Option<ElementId>>>> = Rc::default();
    let w = written.clone();
    app.update(move || framebind_core::effect(move || w.borrow_mut().push(focus.get())));
    app.update(|| focus.set(Some(opener)));
    app.update(|| a.open.set(true));
    app.frame(0);
    app.update(|| a.alive.set(false));
    app.frame(0);
    written.borrow_mut().clear();
    app.update(|| a.open.set(false));
    let written = written.borrow();
    assert!(!written.is_empty(), "the close wrote the focus");
    assert!(
        !written.contains(&Some(opener)),
        "never to the opener, which is gone: {}",
        written.len()
    );
}

/// Fix wave: when the chained dialog is built after the one that opens it, the first one's
/// close runs first and gives the focus back to its opener, which the second one then hands
/// back when it closes.
#[test]
fn a_chained_dialog_built_after_its_opener_gives_the_focus_back_to_the_first_opener() {
    let (mut app, a) = actions_app_in(false);
    let opener = a.opener.get().expect("built");
    app.update(|| a.env.focus.set(Some(opener)));
    app.update(|| a.open.set(true));
    app.frame(0);
    press(&mut app, a.env, "Chain");
    app.frame(0);
    let u = tree(&mut app);
    assert_eq!(buttons(&u), ["Done"], "Next is open, First closed");
    app.update(|| a.second.set(false));
    app.frame(0);
    assert_eq!(focused(&mut app, a.env), Some(opener), "back to Open");
}

/// Pins the current behaviour of a snackbar shown while a dialog is open,
/// which the docs tell callers to avoid. It paints above the scrim, but the modal dialog keeps
/// it from accessibility services. A window-level overlay layer will change this test.
#[test]
fn a_snackbar_shown_during_a_dialog_paints_above_it_but_is_out_of_reach() {
    let behind = Rc::new(Cell::new(0));
    let deleted = Rc::new(Cell::new(0));
    let out: DialogOut = Rc::new(RefCell::new(None));
    let screen = dialog_screen(true, &behind, &deleted, &out);
    let mut app = app_at(400, 1.0, move || snackbar_host(screen));
    app.set_reduce_motion(true);
    let (_, open, _, _) = out.borrow_mut().take().expect("built");
    app.update(|| open.set(true));
    app.frame(0);
    app.update(|| show_snackbar("Saved"));
    let c = default_theme(false).colors;
    let fills = fills_at(&mut app, 0);
    let scrim = fills.iter().position(|f| *f == premul(c.scrim));
    let bar = fills.iter().rposition(|f| *f == premul(c.on_surface));
    assert!(
        scrim.is_some() && bar > scrim,
        "the bar paints above the scrim"
    );
    assert!(
        !shows(&mut app, "Saved"),
        "but a screen reader cannot reach it"
    );
}

#[test]
fn the_scrim_covers_the_window_from_a_padded_page() {
    let open = Rc::new(Cell::new(None));
    let o = Rc::clone(&open);
    // The dialog is built in the inner column: the 400 x 800 window less 40 dp at the sides and
    // 60 dp above and below.
    let mut app = app_at(400, 1.0, move || {
        let shown = signal(false);
        o.set(Some(shown));
        let boxed = column((
            dialog(shown, label("Boxed"), text(label("Body"))).button(label("Close"), || {}),
        ))
        .grow(1.0);
        column((boxed,)).grow(1.0).padding_xy(40.0, 60.0)
    });
    app.set_reduce_motion(true);
    let shown = open.get().expect("built");
    app.update(|| shown.set(true));
    app.repaint_all();
    let frame = app.frame(1).expect("drawn");
    let scrim = premul(default_theme(false).colors.scrim);
    let instances = testing::instances(&frame.scene);
    let covers: Vec<_> = instances
        .quads
        .iter()
        .filter(|q| q.fill == scrim)
        .map(|q| q.bounds)
        .collect();
    assert_eq!(
        covers,
        [[0.0, 0.0, 400.0, 800.0]],
        "the window, not the box"
    );
    let u = tree(&mut app);
    let card = bounds(&u, labelled(&u, Role::Dialog, "Boxed").0);
    assert_eq!((card.x0, card.x1), (16.0, 384.0), "in the window's width");
    assert!((card.y0 + card.y1 - 800.0).abs() < 1.0, "in its middle");
    // The strip above the box is the scrim's too: a tap there closes the dialog.
    tap(&mut app, 200.0, 10.0);
    assert!(!app.update(move || shown.get_untracked()));
}
