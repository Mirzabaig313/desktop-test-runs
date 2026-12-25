//! The Pages, Fields and Lab pages, the Glass trees: what each holds and in which order, that
//! the Fields and Lab trees read and write the one state the Soft trees do, that the Glass
//! password is a masked secret, and rule 11 at rest and across a look change.

use accesskit::{Action, Role, Toggled, TreeUpdate};
use framebind_core::testing::AppCounts;
use framebind_core::{EnterAction, ImeEdit, InputKind, PlatformRequest, Rgba};
use framebind_widgets::DEFAULT_LOOK;

use super::accessibility::{act, holding, one, tree};
use super::home_page::filled_with;
use super::{FRAME_NS, H, Phone, SAFE, SCALE, W, app_on, node_box, painter, phone_with};
use crate::lab::sequence::SequenceResult;
use crate::lab::{Choice, glass as lab_glass};
use crate::scene_set::SceneId;
use crate::{Layout, Page, fields_glass, gallery_with_looks, list_glass, pages_glass, probe};

/// A screen tall enough that a whole page is in the accessibility tree.
const TALL_H: u32 = 9000;

/// A screen tall enough for the whole Lab page, which lists every frame of the scene set.
const LAB_H: u32 = 40_000;

/// The fields of the Fields page in order, as accessibility services name them.
const FIELDS: [&str; 11] = [
    "Name",
    "Email",
    "Password",
    "Note",
    "Code",
    "Digits",
    "Nickname",
    "Read only",
    "Disabled",
    "Error",
    "Search",
];

/// The roles a field of the page takes: a masked secret is a password input, the email an email
/// input, the note a multiline one.
const FIELD_ROLES: [Role; 4] = [
    Role::TextInput,
    Role::EmailInput,
    Role::PasswordInput,
    Role::MultilineTextInput,
];

/// The gallery in `layout`, with the default look's tokens, `h` px tall. The Glass trees' tests
/// share it.
pub(super) fn phone_in(layout: Layout, h: u32) -> Phone {
    phone_sized(layout, W, h)
}

/// [`phone_in`], `w` px wide.
pub(super) fn phone_sized(layout: Layout, w: u32, h: u32) -> Phone {
    let app = app_on(
        move || gallery_with_looks(DEFAULT_LOOK, DEFAULT_LOOK, layout),
        painter(),
        w,
        h,
        SAFE,
    );
    let g = probe().expect("App::new builds the gallery");
    Phone {
        app,
        g,
        now: 0,
        scale: SCALE,
    }
}

/// Shows the tab named `name` with a tap on the tab bar.
fn show_tab(p: &mut Phone, name: &str) {
    p.settle();
    let tab = node_box(p, Role::Tab, name);
    p.tap(tab);
    p.settle();
}

/// Shows the gallery's pages in `layout` and lets them settle.
pub(super) fn set_layout(p: &mut Phone, layout: Layout) {
    let shown = p.g.navigation.layout;
    p.app.update(|| shown.set(layout));
    p.settle();
}

/// The names of the nodes of `roles` in `u`, in tree order.
fn named(u: &TreeUpdate, roles: &[Role]) -> Vec<String> {
    u.nodes
        .iter()
        .filter(|(_, n)| roles.contains(&n.role()))
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .collect()
}

/// The text of the one field of the page named `name`.
fn field_value(u: &TreeUpdate, name: &str) -> String {
    let (_, n) = u
        .nodes
        .iter()
        .find(|(_, n)| FIELD_ROLES.contains(&n.role()) && n.label() == Some(name))
        .unwrap_or_else(|| panic!("a field named {name}"));
    n.value().unwrap_or_default().to_owned()
}

/// Taps the one field named `name` in the settled tree.
fn tap_field(p: &mut Phone, name: &str) {
    let u = tree(&mut p.app);
    let (_, n) = u
        .nodes
        .iter()
        .find(|(_, n)| FIELD_ROLES.contains(&n.role()) && n.label() == Some(name))
        .unwrap_or_else(|| panic!("a field named {name}"));
    let b = n.bounds().expect("bounds");
    p.tap([b.x0, b.y0, b.width(), b.height()].map(|v| v as f32 * SCALE));
    p.settle();
}

/// Clicks the node of `role` named `label`, as a service does, scrolling the page down to it.
pub(super) fn press(p: &mut Phone, role: Role, label: &str) {
    loop {
        let u = tree(&mut p.app);
        if let Some((id, _)) = u
            .nodes
            .iter()
            .find(|(_, n)| n.role() == role && n.label() == Some(label))
        {
            assert!(act(&mut p.app, *id, Action::Click), "{label}: clicks");
            p.settle();
            return;
        }
        let list = u
            .nodes
            .iter()
            .find(|(_, n)| n.supports_action(Action::ScrollDown))
            .map(|(id, _)| *id);
        let scrolled = list.is_some_and(|id| act(&mut p.app, id, Action::ScrollDown));
        assert!(scrolled, "no node named {label:?} of {role:?}");
        p.settle();
    }
}

/// The text of the one node that holds `needle`.
fn line(u: &TreeUpdate, needle: &str) -> String {
    let found = holding(u, needle);
    assert_eq!(found.len(), 1, "one line holds {needle:?}");
    let (_, n) = u
        .nodes
        .iter()
        .find(|(id, _)| *id == found[0])
        .expect("node");
    n.value().or(n.label()).expect("text").to_owned()
}

fn lists(u: &TreeUpdate) -> Vec<String> {
    named(u, &[Role::List])
}

#[test]
fn glass_pages_page_lists_every_page() {
    let mut p = phone_in(Layout::Glass, TALL_H);
    show_tab(&mut p, "Pages");
    let u = tree(&mut p.app);
    one(&u, Role::Heading, "Pages");
    let pages = one(&u, Role::List, "Pages");
    let (_, list) = u.nodes.iter().find(|(i, _)| *i == pages).expect("list");
    assert_eq!(list.size_of_set(), Some(11), "one group of eleven");
    let titles: Vec<&str> = Page::ALL.iter().map(|page| page.title()).collect();
    assert_eq!(named(&u, &[Role::ListItem]), titles);
    // Rows as on the Glass home: List's count as its value, and no subtitle.
    let count = Page::List.count().expect("List has a count");
    assert_eq!(holding(&u, &count).len(), 1, "List's count shows");
    for page in Page::ALL {
        assert_eq!(
            holding(&u, page.subtitle()),
            [],
            "{} has no subtitle",
            page.title()
        );
    }
    assert_eq!(pages_glass::builds(), 1, "the Glass tree is the one shown");
}

#[test]
fn glass_fields_keep_their_names_and_order() {
    let mut soft = phone_with(painter(), W, TALL_H, SAFE);
    show_tab(&mut soft, "Fields");
    let soft_fields = named(&tree(&mut soft.app), &FIELD_ROLES);
    assert_eq!(soft_fields, FIELDS, "the Soft tree's fields");

    let mut p = phone_in(Layout::Glass, TALL_H);
    show_tab(&mut p, "Fields");
    let u = tree(&mut p.app);
    assert_eq!(
        named(&u, &FIELD_ROLES),
        FIELDS,
        "the same fields in the same order"
    );
    assert_eq!(
        lists(&u),
        ["Account", "Note", "States", "Keys"],
        "four inset groups"
    );
    let buttons = named(&u, &[Role::Button]);
    assert!(
        buttons.iter().any(|b| b == "Continue") && buttons.iter().any(|b| b == "Disable"),
        "{buttons:?}"
    );
    let sliders = named(&u, &[Role::Slider]);
    assert_eq!(sliders, ["Number"], "the Keys box");
    assert_eq!(
        super::accessibility::holding(&u, "0 / 20").len(),
        1,
        "the nickname's counter"
    );
    // A form row's label is the field's name, read once: by the field.
    for name in FIELDS {
        let again: Vec<_> = u
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Label)
            .filter(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
            .collect();
        assert!(again.is_empty(), "{name} is read once: {again:?}");
    }
    assert_eq!(fields_glass::builds(), 1, "the Glass tree is the one shown");
}

/// The glyphs of the form-row label beside the field named `name`: those that end before the
/// field starts, inside the field's row, `[x, y, w, h]` px.
fn label_glyphs(p: &mut Phone, scene: &framebind_core::Scene, name: &str) -> Vec<[f32; 4]> {
    let u = tree(&mut p.app);
    let (_, n) = u
        .nodes
        .iter()
        .find(|(_, n)| FIELD_ROLES.contains(&n.role()) && n.label() == Some(name))
        .unwrap_or_else(|| panic!("a field named {name}"));
    let b = n.bounds().expect("bounds");
    let (start, top, bottom) = (
        b.x0 as f32 * SCALE,
        (b.y0 as f32 - 16.0) * SCALE,
        (b.y1 as f32 + 16.0) * SCALE,
    );
    framebind_core::testing::instances(scene)
        .glyphs
        .iter()
        .map(|g| g.bounds)
        .filter(|g| g[0] + g[2] <= start + 0.5 && g[1] >= top && g[1] + g[3] <= bottom)
        .collect()
}

#[test]
fn form_labels_keep_one_line_at_large_scales() {
    for scale in [1.0, 1.5, 2.0] {
        let mut p = phone_in(Layout::Glass, TALL_H);
        show_tab(&mut p, "Fields");
        let built = fields_glass::builds();
        p.app.set_font_scale(scale);
        let scene = p.settle();
        for name in ["Nickname", "Password", "Read only"] {
            let glyphs = label_glyphs(&mut p, &scene, name);
            let letters = name.chars().filter(|c| !c.is_whitespace()).count();
            assert_eq!(
                glyphs.len(),
                letters,
                "{name} at {scale}: every letter beside its field"
            );
            let tops = glyphs.iter().map(|g| g[1]);
            let (low, high) = tops.fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(y), h.max(y)));
            let tallest = glyphs.iter().map(|g| g[3]).fold(0.0, f32::max);
            assert!(
                high - low < tallest,
                "{name} at {scale}: one line ({low} to {high})"
            );
        }
        assert_eq!(fields_glass::builds(), built, "a font scale builds nothing");
    }
}

#[test]
fn glass_password_is_a_masked_secret() {
    let mut p = phone_in(Layout::Glass, TALL_H);
    show_tab(&mut p, "Fields");
    p.app.take_requests();
    tap_field(&mut p, "Password");
    let kinds: Vec<InputKind> = p
        .app
        .take_requests()
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::StartInput { config, .. } => Some(config.kind),
            _ => None,
        })
        .collect();
    assert_eq!(kinds.len(), 1, "the keyboard starts for the password");
    assert!(kinds[0].holds_secret(false), "{kinds:?}: a secret field");
    assert!(p.app.ime_edit(ImeEdit::Commit {
        text: "hunter2".to_owned(),
        cursor: 1,
    }));
    p.settle();
    let u = tree(&mut p.app);
    // Masked by default: only bullets, and the eye is off.
    let field = one(&u, Role::PasswordInput, "Password");
    let (_, node) = u.nodes.iter().find(|(i, _)| *i == field).expect("field");
    assert_eq!(node.value(), Some("•••••••"));
    assert_eq!(holding(&u, "hunter"), [], "no node holds the password");
    let eye = one(&u, Role::Button, "Show password");
    let (_, eye) = u.nodes.iter().find(|(i, _)| *i == eye).expect("eye");
    assert_eq!(eye.toggled(), Some(Toggled::False));
}

#[test]
fn glass_lab_reads_as_its_groups() {
    let mut p = phone_in(Layout::Glass, LAB_H);
    show_tab(&mut p, "Lab");
    let u = tree(&mut p.app);
    one(&u, Role::Heading, "Lab");
    let mut want = vec!["Look".to_owned(), "Frame".to_owned()];
    want.extend(
        SceneId::ALL
            .into_iter()
            .filter(|id| !matches!(id, SceneId::Calibration(_)))
            .map(|id| id.name().to_owned()),
    );
    want.push("Calibration".to_owned());
    want.push("Runs".to_owned());
    assert_eq!(lists(&u), want);
    // The caption says what a tap does; the scripts read its first words.
    assert_eq!(holding(&u, "Choose a frame").len(), 1);
    assert_eq!(holding(&u, "No run yet").len(), 1);
    assert_eq!(lab_glass::builds(), 1, "the Glass tree is the one shown");
}

#[test]
fn glass_lab_frame_rows_open_their_frames() {
    let frames = [
        (SceneId::CardFeed, 0),
        (SceneId::StackedSheets, 1),
        (SceneId::SmallChange, 0),
        (SceneId::List, 1),
        (SceneId::List, 2),
    ];
    for (id, frame) in frames {
        let mut p = phone_in(Layout::Glass, H);
        show_tab(&mut p, "Lab");
        let label = format!("{}: {}", id.name(), id.frames()[frame].name);
        press(&mut p, Role::ListItem, &label);
        let lab = p.g.lab;
        let shown = p.app.update(|| lab.shown());
        if id != SceneId::List {
            assert_eq!(shown, Some(Choice::of(id, frame)), "{label}");
            continue;
        }
        // S1 is the List page pushed, here its Glass tree, scrolled to the frame's offset.
        assert_eq!(shown, None, "{label}");
        let want = p.app.update(|| lab.list_offset());
        let glass = list_glass::probe().expect("the Glass List is built");
        let got = p.app.update(|| glass.get_untracked());
        assert!(want > 1_000.0, "{label}: a far row ({want})");
        assert_eq!(
            got, want,
            "{label}: the Glass list is at the frame's offset"
        );
    }
}

#[test]
fn layout_switch_keeps_the_keys_number() {
    let mut p = phone_in(Layout::Soft, LAB_H);
    show_tab(&mut p, "Fields");
    let s = crate::fields::probe().expect("the Fields page is built");
    p.app.update(|| s.number.set(8));
    set_layout(&mut p, Layout::Glass);
    let u = tree(&mut p.app);
    let (_, number) = u
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Slider && n.label() == Some("Number"))
        .expect("the Glass tree's Keys box");
    assert_eq!(number.value(), Some("8"), "set in Soft, shown in Glass");
}

#[test]
fn layout_switch_keeps_the_shared_state() {
    let mut p = phone_in(Layout::Soft, LAB_H);
    show_tab(&mut p, "Fields");
    tap_field(&mut p, "Name");
    assert!(p.app.ime_edit(ImeEdit::Commit {
        text: "Ana".to_owned(),
        cursor: 1,
    }));
    set_layout(&mut p, Layout::Glass);
    let u = tree(&mut p.app);
    assert_eq!(
        lists(&u),
        ["Account", "Note", "States", "Keys"],
        "the Glass tree"
    );
    assert_eq!(
        field_value(&u, "Name"),
        "Ana",
        "typed in Soft, shown in Glass"
    );
    // The focus handles are the state's: Next on the Glass name moves to the Glass email.
    tap_field(&mut p, "Name");
    assert!(p.app.ime_edit(ImeEdit::Action(EnterAction::Next)));
    assert_eq!(p.app.input_config().map(|c| c.kind), Some(InputKind::Email));
    assert!(p.app.ime_edit(ImeEdit::Commit {
        text: "a@b".to_owned(),
        cursor: 1,
    }));
    set_layout(&mut p, Layout::Soft);
    let u = tree(&mut p.app);
    assert_eq!(
        field_value(&u, "Email"),
        "a@b",
        "typed in Glass, shown in Soft"
    );

    // The Lab page: a run counted in one tree shows in the other, and so does a sequence.
    show_tab(&mut p, "Lab");
    press(&mut p, Role::Button, "Run 20 frames");
    p.settle();
    set_layout(&mut p, Layout::Glass);
    let u = tree(&mut p.app);
    assert!(lists(&u).contains(&"Runs".to_owned()), "the Glass tree");
    assert_eq!(line(&u, "Frames run"), "Frames run: 20 of 20");
    let (lab, env) = (p.g.lab, p.g.env);
    assert!(
        p.app.update(|| env.show_frame_stats.get_untracked()),
        "stats stay on"
    );
    let result = SequenceResult {
        frames: 300,
        gpu_median_ns: None,
        p90_ns: None,
        damage_pixels: 0,
    };
    p.app.update(|| lab.sequence.set(Some(result)));
    p.settle();
    let u = tree(&mut p.app);
    assert_eq!(holding(&u, "sequence scene=6 frames=300").len(), 1, "Glass");
    // The Look control's own tap switches back, from inside the tree it replaces.
    press(&mut p, Role::RadioButton, "Soft");
    let layout = p.g.navigation.layout;
    assert_eq!(p.app.update(|| layout.get_untracked()), Layout::Soft);
    let u = tree(&mut p.app);
    assert_eq!(holding(&u, "sequence scene=6 frames=300").len(), 1, "Soft");
    assert!(
        p.app.update(|| env.show_frame_stats.get_untracked()),
        "stats stay on"
    );
}

/// Whether `u` has a button named "Back".
fn has_back(u: &TreeUpdate) -> bool {
    u.nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Button && n.label() == Some("Back"))
}

#[test]
fn only_pushed_glass_pages_show_back() {
    // Pushed from a Glass home row: the standard bar with Back, which pops the page.
    for title in ["Fields", "Lab"] {
        let mut p = phone_in(Layout::Glass, TALL_H);
        p.settle();
        let row = node_box(&mut p, Role::ListItem, title);
        p.tap(row);
        p.settle();
        assert_eq!(p.depth(), 2, "{title} pushed");
        let u = tree(&mut p.app);
        assert!(has_back(&u), "{title} pushed has Back");
        one(&u, Role::Heading, title);
        press(&mut p, Role::Button, "Back");
        assert_eq!(p.depth(), 1, "{title}: Back pops it");
    }
    // At a tab's root: no Back, and the large title moves up with the content.
    for tab in ["Fields", "Lab"] {
        let mut p = phone_in(Layout::Glass, H);
        show_tab(&mut p, tab);
        let u = tree(&mut p.app);
        assert!(!has_back(&u), "{tab}: a tab root has no Back");
        let at_rest = heading_bottom(&u, tab).expect("the title shows");
        let list = u
            .nodes
            .iter()
            .find(|(_, n)| n.supports_action(Action::ScrollDown))
            .map(|(id, _)| *id)
            .expect("the page scrolls");
        assert!(act(&mut p.app, list, Action::ScrollDown));
        p.settle();
        let moved = heading_bottom(&tree(&mut p.app), tab);
        assert!(
            moved.is_none_or(|bottom| bottom < at_rest - 1.0),
            "{tab}: the title moves with the content: {at_rest} to {moved:?}"
        );
    }
}

/// The bottom edge of the heading named `title` in `u`, in dp, or `None` when it is not there
/// (the scroll view clips a title's top edge once it scrolls under it).
fn heading_bottom(u: &TreeUpdate, title: &str) -> Option<f64> {
    u.nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Heading && n.label() == Some(title))
        .and_then(|(_, n)| n.bounds())
        .map(|b| b.y1)
}

/// A page's tab, and how many times its Glass tree was built.
type GlassPage = (&'static str, fn() -> u32);

/// The three pages of this file.
fn glass_pages() -> [GlassPage; 3] {
    [
        ("Pages", pages_glass::builds),
        ("Fields", fields_glass::builds),
        ("Lab", lab_glass::builds),
    ]
}

#[test]
fn glass_pages_at_rest_want_no_frame() {
    for (tab, _) in glass_pages() {
        let mut p = phone_in(Layout::Glass, H);
        show_tab(&mut p, tab);
        for _ in 0..3 {
            p.now += FRAME_NS;
            assert!(p.app.frame(p.now).is_none(), "{tab}: no frame at rest");
        }
        assert_eq!(p.app.next_deadline_ns(), None, "{tab}: no wake at rest");
    }
}

#[test]
fn glass_pages_build_once_across_a_look_change() {
    for (tab, builds) in glass_pages() {
        let mut p = phone_in(Layout::Glass, H);
        show_tab(&mut p, tab);
        assert_eq!(builds(), 1, "{tab}: the Glass tree is shown");
        let elements = AppCounts::of(&p.app).live_elements;
        for fill in [Rgba(200, 40, 40, 255), Rgba(30, 90, 220, 255)] {
            p.app
                .update(|| framebind_widgets::set_look(filled_with(fill)));
            p.settle();
        }
        p.app.set_system_dark(true);
        p.app.set_font_scale(1.5);
        p.settle();
        assert_eq!(builds(), 1, "{tab}: built once");
        assert_eq!(
            AppCounts::of(&p.app).live_elements,
            elements,
            "{tab}: no element made"
        );
    }
}
