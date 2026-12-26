//! What the elements answer on the gallery's pages, what an action does, and what is told.

use std::panic::UnwindSafe;

use framebind_host::testing::heap;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::sel;

use crate::notices;
use crate::rig::{Element, Rig, ask_inside, made, number, take_answered, take_hooks};

pub type Check = (&'static str, fn());

pub const ALL: &[Check] = &[
    (
        "nothing_is_built_before_a_question",
        nothing_is_built_before_a_question,
    ),
    (
        "attach_takes_one_view_and_no_other_object",
        attach_takes_one_view_and_no_other_object,
    ),
    (
        "home_is_read_in_appkits_roles",
        home_is_read_in_appkits_roles,
    ),
    (
        "each_element_is_held_by_what_lists_it",
        each_element_is_held_by_what_lists_it,
    ),
    (
        "frames_and_hits_agree_on_the_screen",
        frames_and_hits_agree_on_the_screen,
    ),
    ("a_press_reaches_the_app", a_press_reaches_the_app),
    (
        "an_element_offers_only_its_own_actions",
        an_element_offers_only_its_own_actions,
    ),
    ("a_switch_tells_its_new_value", a_switch_tells_its_new_value),
    (
        "a_row_deletes_through_its_custom_action",
        a_row_deletes_through_its_custom_action,
    ),
    ("the_list_scrolls_by_the_page", the_list_scrolls_by_the_page),
    (
        "a_slider_steps_and_tells_its_value",
        a_slider_steps_and_tells_its_value,
    ),
    (
        "a_dialog_is_modal_and_holds_the_focus",
        a_dialog_is_modal_and_holds_the_focus,
    ),
    (
        "a_sidebar_over_the_page_holds_the_focus",
        a_sidebar_over_the_page_holds_the_focus,
    ),
    (
        "the_focus_follows_and_is_told",
        the_focus_follows_and_is_told,
    ),
    (
        "an_announcement_is_spoken_not_listed",
        an_announcement_is_spoken_not_listed,
    ),
    (
        "a_gone_element_answers_nothing_and_is_told",
        a_gone_element_answers_nothing_and_is_told,
    ),
    (
        "the_background_drops_the_elements",
        the_background_drops_the_elements,
    ),
    (
        "a_kept_element_outlives_the_host",
        a_kept_element_outlives_the_host,
    ),
    (
        "off_the_main_thread_nothing_is_answered",
        off_the_main_thread_nothing_is_answered,
    ),
    (
        "the_view_can_be_asked_from_a_notice",
        the_view_can_be_asked_from_a_notice,
    ),
    (
        "a_stop_of_the_last_technology_drops_the_tree",
        a_stop_of_the_last_technology_drops_the_tree,
    ),
];

// `catch_unwind` takes the checks as they are: plain functions.
const _: () = {
    const fn unwind_safe<T: UnwindSafe>() {}
    unwind_safe::<fn()>();
};

/// With no assistive technology there is no tree, the flush allocates nothing, and the focus
/// question, which a program other than one may ask, builds none.
fn nothing_is_built_before_a_question() {
    let mut rig = Rig::new();
    rig.appear(false);
    assert_eq!(take_hooks(), 0, "none runs, so nothing is asked");
    assert!(rig.focused().is_none());
    let mut wanted = true;
    assert_eq!(
        heap::ops_here(|| wanted = rig.flush()),
        0,
        "a flush at rest"
    );
    assert!(!wanted, "no frame at rest");
    assert!(!rig.frame());
    assert_eq!(rig.trees(), "trees=0 assistive=0");
    assert!(notices::take().is_empty());
    assert!(!rig.elements().is_empty());
    assert_eq!(rig.trees(), "trees=1 assistive=0");
}

fn attach_takes_one_view_and_no_other_object() {
    let rig = Rig::new();
    assert!(!rig.attach(&rig.view), "a second attach");
    rig.destroy();
    let other = Rig::bare();
    assert!(!other.attach(&made(c"NSObject")), "an object");
    assert!(!other.attach(&rig.window), "a window is no view");
    assert!(other.attach(&made(c"NSTextField")), "any view is one");
}

fn home_is_read_in_appkits_roles() {
    let rig = Rig::asked();
    let add = rig.the("AXButton", "Add one");
    assert_eq!(add.subrole(), None);
    assert_eq!(add.text(), None, "a button has no value");
    assert!(add.is_enabled() && add.is_element() && !add.is_modal());
    assert_eq!(rig.the("AXHeading", "Counter").text(), None);
    let words = rig.the("AXStaticText", "A signal, no rebuild");
    assert_eq!(words.label(), None, "a text's words are its value");
    let switch = rig.the("AXCheckBox", "Reduce motion");
    assert_eq!(switch.subrole().as_deref(), Some("AXSwitch"));
    assert_eq!(switch.number(), Some(0.0));
    assert_eq!(
        said(&switch),
        "switch",
        "the system's own words for the role and the subrole"
    );
    let choice = rig.the("AXRadioGroup", "Theme choice");
    let choices = choice.children();
    assert_eq!(choices.len(), 3);
    assert!(choices.iter().all(|c| c.role() == "AXRadioButton"));
    assert_eq!(
        choices.iter().filter(|c| c.number() == Some(1.0)).count(),
        1,
        "one theme is chosen"
    );
    let pages = rig.the("AXList", "Gallery").children();
    let shown: Vec<_> = pages.iter().filter(|row| row.is_selected()).collect();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].label().as_deref(), Some("Home"));
    for (_, element) in rig.walk() {
        assert!(element.is_element(), "{element:?}");
        assert!(
            element.says().is_some() || !element.children().is_empty(),
            "{} says something or holds elements",
            element.role()
        );
        assert!(element.notifies_when_destroyed());
    }
}

/// The words for an element's role, in this process's language, which is English in a test.
fn said(element: &Element) -> String {
    element
        .raw_role_description()
        .map_or_else(String::new, |s| s.to_string())
}

fn each_element_is_held_by_what_lists_it() {
    let mut rig = Rig::asked();
    for page in [None, Some("Fields"), Some("List")] {
        if let Some(page) = page {
            rig.open(page);
        }
        for element in rig.elements() {
            assert_eq!(
                element.parent(),
                Some(Element(rig.window.clone())),
                "top level"
            );
        }
        let mut lists = 0;
        for (_, holder) in rig.walk() {
            assert_eq!(holder.window(), Some(Element(rig.window.clone())));
            assert_eq!(holder.top_level(), Some(Element(rig.window.clone())));
            for child in holder.children() {
                lists += 1;
                assert_eq!(child.parent(), Some(holder.clone()), "{:?}", child.says());
            }
        }
        assert!(lists > 0, "{page:?} has an element that holds others");
    }
}

/// The middle of each frame, turned back into the view's points, is a hit on the element: the
/// frame's y goes up the screen and the hit's goes down the view, and the window is away from the
/// screen's corner, so one sign or one origin wrong finds another element.
fn frames_and_hits_agree_on_the_screen() {
    let mut rig = Rig::asked();
    for page in ["Fields", "Widgets"] {
        rig.open(page);
        let mut hits = 0;
        for (_, element) in rig.walk() {
            let [x, y, width, height] = rig.in_view(element.frame());
            let middle = (x + width / 2.0, y + height / 2.0);
            let seen = (0.0..1000.0).contains(&middle.0) && (0.0..900.0).contains(&middle.1);
            if !element.children().is_empty() || !seen || width == 0.0 {
                continue;
            }
            // Another element may lie over the middle (an eye in a narrow field, a bar over the
            // page's end); then the hit is inside this element's own box all the same.
            let found = rig.hit(middle.0, middle.1).expect("an element is there");
            if found == element {
                hits += 1;
            }
        }
        assert!(
            hits > 10,
            "{page}: {hits} elements are found at their middle"
        );
    }
    assert!(rig.hit(f64::NAN, 1.0).is_none());
    assert!(rig.hit(-5.0, -5.0).is_none());
}

fn a_press_reaches_the_app() {
    let mut rig = Rig::asked();
    assert!(
        rig.find("AXStaticText", "0").is_some(),
        "{:#?}",
        rig.names()
    );
    let add = rig.the("AXButton", "Add one");
    take_hooks();
    assert!(add.press());
    assert!(add.press());
    assert_eq!(take_hooks(), 1, "one flush is asked for, for both");
    assert!(rig.flush(), "an action ran: a frame is wanted");
    rig.settle();
    assert!(
        rig.find("AXStaticText", "2").is_some(),
        "{:#?}",
        rig.names()
    );
    assert_eq!(rig.the("AXButton", "Add one"), add, "the element is kept");
}

fn an_element_offers_only_its_own_actions() {
    let rig = Rig::asked();
    let (press, up, down, focus) = (
        sel!(accessibilityPerformPress),
        sel!(accessibilityPerformIncrement),
        sel!(accessibilityPerformDecrement),
        sel!(setAccessibilityFocused:),
    );
    let button = rig.the("AXButton", "Add one");
    assert!(button.allows(press) && button.allows(focus));
    assert!(!button.allows(up) && !button.allows(down));
    let text = rig.the("AXStaticText", "A signal, no rebuild");
    for selector in [press, up, down, focus] {
        assert!(!text.allows(selector), "a text takes no {selector:?}");
    }
    take_hooks();
    assert!(!text.press() && !button.increment() && !text.decrement());
    text.focus(true);
    text.perform("AXScrollDownByPage");
    assert_eq!(take_hooks(), 0, "a refused action queues nothing");
    for element in [&button, &text] {
        assert!(
            !element.allows(sel!(setAccessibilityValue:)),
            "no process can write a value"
        );
        assert!(element.allows(sel!(accessibilityRole)));
    }
}

fn a_switch_tells_its_new_value() {
    let mut rig = Rig::asked();
    let switch = rig.the("AXCheckBox", "Reduce motion");
    notices::take();
    assert!(switch.press());
    rig.settle();
    assert_eq!(switch.number(), Some(1.0));
    let told = notices::take_named("AXValueChanged");
    assert!(
        told.iter().any(|n| n.about == notices::address(&switch.0)),
        "{told:?}"
    );
}

fn a_row_deletes_through_its_custom_action() {
    let mut rig = Rig::asked();
    rig.open("List");
    let row = rig
        .walk()
        .into_iter()
        .map(|(_, e)| e)
        .find(|e| e.actions() == ["Delete"])
        .expect("a row with a Delete");
    assert_eq!(row.role(), "AXButton", "a click on the row selects it");
    let list = row.parent().expect("a holder");
    assert_eq!(list.role(), "AXList", "no nameless group is between them");
    assert!(
        rig.find("AXButton", "Delete").is_none(),
        "it is no stop of its own"
    );
    let name = row.label().expect("a row has a name");
    let actions = row.raw_actions().expect("the row's actions");
    let delete = actions.firstObject().expect("one action");
    assert!(!row.perform_custom(&made(c"NSObject")), "any other object");
    let other = rig.the("AXHeading", "List");
    assert!(!other.perform_custom(&delete), "another element's action");
    assert!(row.perform_custom(&delete));
    rig.settle();
    assert!(
        rig.walk()
            .iter()
            .all(|(_, e)| e.label().as_ref() != Some(&name)),
        "the row is gone"
    );
    assert!(!row.perform_custom(&delete), "the action of a gone row");
}

fn the_list_scrolls_by_the_page() {
    let mut rig = Rig::asked();
    rig.open("List");
    let list = rig
        .walk()
        .into_iter()
        .map(|(_, e)| e)
        .find(|e| !e.page_scrolls().is_empty() && e.role() == "AXList")
        .unwrap_or_else(|| panic!("a list that scrolls among {:#?}", rig.names()));
    assert_eq!(list.page_scrolls(), ["AXScrollDownByPage"], "at its top");
    let first = list.children()[1].says();
    list.perform("AXScrollDownByPage");
    rig.settle();
    assert_eq!(
        list.page_scrolls(),
        ["AXScrollUpByPage", "AXScrollDownByPage"],
        "inside it"
    );
    assert_ne!(list.children()[1].says(), first, "other rows are shown");
}

fn a_slider_steps_and_tells_its_value() {
    let mut rig = Rig::sized(1000.0, 8000.0, 1.0);
    rig.elements();
    rig.open("Widgets");
    let slider = rig.the("AXSlider", "Rating");
    assert_eq!(slider.number(), Some(3.0));
    assert_eq!(number(slider.raw_min()), Some(0.0));
    assert_eq!(number(slider.raw_max()), Some(10.0));
    assert!(slider.allows(sel!(accessibilityPerformIncrement)));
    notices::take();
    assert!(slider.increment());
    rig.settle();
    assert_eq!(slider.number(), Some(4.0));
    assert!(
        notices::take_named("AXValueChanged")
            .iter()
            .any(|n| n.about == notices::address(&slider.0))
    );
    assert!(slider.decrement() && slider.decrement());
    rig.settle();
    assert_eq!(slider.number(), Some(2.0));
    let disabled = rig.the("AXSlider", "Brightness");
    assert!(!disabled.is_enabled());
    assert!(!disabled.allows(sel!(accessibilityPerformIncrement)));
    assert!(!disabled.increment());
}

fn a_dialog_is_modal_and_holds_the_focus() {
    let mut rig = Rig::sized(1000.0, 8000.0, 1.0);
    rig.elements();
    rig.open("Widgets");
    rig.press("AXButton", "Open dialog");
    let dialog = rig.the("AXGroup", "Delete note?");
    assert_eq!(dialog.subrole().as_deref(), Some("AXDialog"));
    assert!(dialog.is_modal());
    assert_eq!(said(&dialog), "dialog");
    assert!(
        rig.find("AXButton", "Open dialog").is_none(),
        "what is behind it is out of reach"
    );
    assert_eq!(
        rig.focused(),
        Some(dialog),
        "the core focuses its box first"
    );
    let cancel = rig.the("AXButton", "Cancel");
    cancel.focus(true);
    rig.settle();
    assert_eq!(rig.focused(), Some(cancel), "then what is inside it");
    rig.press("AXButton", "Cancel");
    assert!(rig.find("AXGroup", "Delete note?").is_none());
}

/// In a narrow window the sidebar shows over the page, and the page behind it is out of reach.
fn a_sidebar_over_the_page_holds_the_focus() {
    let mut rig = Rig::sized(500.0, 900.0, 2.0);
    assert!(!rig.elements().is_empty());
    assert!(rig.find("AXButton", "Home").is_none(), "hidden at first");
    rig.press("AXCheckBox", "Sidebar");
    assert!(
        rig.find("AXButton", "Add one").is_none(),
        "the page behind it"
    );
    let row = rig.the("AXButton", "Fields");
    row.focus(true);
    rig.settle();
    assert_eq!(rig.focused(), Some(row));
}

fn the_focus_follows_and_is_told() {
    let mut rig = Rig::asked();
    rig.open("Fields");
    let field = rig.the("AXTextField", "Name");
    assert!(!field.is_focused());
    notices::take();
    take_hooks();
    field.focus(false);
    assert_eq!(take_hooks(), 0, "a focus taken away asks nothing");
    field.focus(true);
    rig.settle();
    assert!(field.is_focused());
    assert_eq!(rig.focused(), Some(field.clone()));
    assert_eq!(
        rig.walk().iter().filter(|(_, e)| e.is_focused()).count(),
        1,
        "one element has the focus"
    );
    let told = notices::take_named("AXFocusedUIElementChanged");
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].about, notices::address(&field.0));

    // A password's eye is an element beside the field, so the focus can be on it.
    let eye = rig.the("AXCheckBox", "Show password");
    assert_eq!(eye.subrole().as_deref(), Some("AXToggle"), "it stays down");
    let secret = rig.the("AXTextField", "Password");
    assert_eq!(
        secret.actions(),
        [""; 0],
        "the eye is no action of the field"
    );
    eye.focus(true);
    rig.settle();
    assert_eq!(rig.focused(), Some(eye.clone()));
    assert!(!secret.is_focused());
    let [x, y, width, height] = rig.in_view(eye.frame());
    assert_eq!(rig.hit(x + width / 2.0, y + height / 2.0), Some(eye));
}

fn an_announcement_is_spoken_not_listed() {
    let mut rig = Rig::sized(1000.0, 8000.0, 1.0);
    rig.elements();
    rig.open("Widgets");
    rig.press("AXButton", "Open dialog");
    notices::take();
    rig.the("AXButton", "Delete").press();
    for _ in 0..30 {
        rig.frame();
    }
    let spoken: Vec<_> = notices::take_named("AXAnnouncementRequested");
    // About the application, as `NSAccessibilityConstants.h` asks, not the window.
    let about = notices::address(&rig.application());
    assert!(
        spoken.iter().any(|n| n.about == about
            && n.spoken
                .as_ref()
                .is_some_and(|(text, level)| text.contains("Note deleted") && *level == 50)),
        "{spoken:?}"
    );
    let empty = rig
        .walk()
        .iter()
        .filter(|(_, e)| e.frame().size.width == 0.0)
        .count();
    assert_eq!(empty, 0, "the spoken node is in no list");
}

fn a_gone_element_answers_nothing_and_is_told() {
    let mut rig = Rig::asked();
    rig.open("Fields");
    let field = rig.the("AXTextField", "Name");
    notices::take();
    rig.open("List");
    let told = notices::take();
    assert!(
        told.iter()
            .any(|n| n.name == "AXUIElementDestroyed" && n.about == notices::address(&field.0)),
        "its end is told"
    );
    assert!(
        told.iter()
            .any(|n| n.name == "AXLayoutChanged" && n.about == notices::address(&rig.window)),
        "and that the window's elements changed"
    );
    answers_nothing(&field);
}

/// An element whose node, tree or host is gone.
fn answers_nothing(element: &Element) {
    assert_eq!(element.raw_role(), None);
    assert_eq!(element.says(), None);
    assert!(element.raw_value().is_none());
    assert_eq!(element.parent(), None);
    assert_eq!(element.window(), None);
    assert!(!element.is_element() && !element.is_enabled() && !element.is_focused());
    assert!(element.children().is_empty());
    assert_eq!(element.frame().size.width, 0.0);
    take_hooks();
    assert!(!element.press() && !element.allows_press());
    assert_eq!(take_hooks(), 0);
}

fn the_background_drops_the_elements() {
    let mut rig = Rig::asked();
    let add = rig.the("AXButton", "Add one");
    assert!(add.press(), "queued, and not run before the window hides");
    notices::take();
    rig.foreground(false);
    let told = notices::take_named("AXUIElementDestroyed");
    assert!(
        told.iter().any(|n| n.about == notices::address(&add.0)),
        "its end is told, and it is let go"
    );
    answers_nothing(&add);
    rig.foreground(true);
    rig.settle();
    assert!(!rig.elements().is_empty(), "the next question builds again");
    assert!(
        rig.find("AXStaticText", "0").is_some(),
        "the action that waited is gone"
    );
}

fn a_kept_element_outlives_the_host() {
    let rig = Rig::asked();
    let kept = rig.the("AXButton", "Add one");
    let group = rig.the("AXRadioGroup", "Theme choice");
    rig.destroy();
    answers_nothing(&kept);
    answers_nothing(&group);
}

/// An element's last release and a question can come from another thread, where the shared state
/// cannot be reached: it answers nothing, and the main thread's state is unharmed.
fn off_the_main_thread_nothing_is_answered() {
    let rig = Rig::asked();
    let add = rig.the("AXButton", "Add one");
    let address = Retained::into_raw(add.0.clone()).expose_provenance();
    let (role, pressed) = std::thread::spawn(move || {
        let object = std::ptr::with_exposed_provenance_mut::<AnyObject>(address);
        // SAFETY: the object is kept by the reference this thread was handed, which it gives up
        // at the end.
        let element = Element(unsafe { Retained::from_raw(object) }.expect("not null"));
        (element.role(), element.press())
    })
    .join()
    .expect("no panic");
    assert_eq!((role.as_str(), pressed), ("", false));
    assert_eq!(add.role(), "AXButton", "and here it answers");
}

fn the_view_can_be_asked_from_a_notice() {
    let mut rig = Rig::asked();
    notices::take();
    take_answered();
    let switch = rig.the("AXCheckBox", "Reduce motion");
    assert!(switch.press());
    notices::on_notice(Some(ask_inside));
    rig.settle();
    assert!(!notices::take().is_empty(), "the new value is told");
    assert!(
        take_answered() > 0,
        "the host is free while a notice is posted"
    );
}

fn a_stop_of_the_last_technology_drops_the_tree() {
    let rig = Rig::new();
    rig.appear(true);
    assert_eq!(take_hooks(), 1);
    rig.flush();
    assert_eq!(rig.trees(), "trees=1 assistive=0", "built with no question");
    let add = rig.the("AXButton", "Add one");
    rig.appear(false);
    rig.flush();
    answers_nothing(&add);
}
