//! [`Locale`]'s tag and its parts, [`Env::locale`], and [`App::set_locale`].

use std::cell::Cell;
use std::rc::Rc;

use super::{FRAME_NS, painter, slot, take};
use crate::{App, BuildCx, Env, HostValues, Locale, MAX_LOCALE_TAG_BYTES, effect};

fn locale(tag: &str) -> Locale {
    Locale::parse(tag).expect("a good tag")
}

/// [`MAX_LOCALE_TAG_BYTES`] bytes.
fn longest_tag() -> String {
    format!("{}a", "abcdefgh-".repeat(7))
}

#[test]
fn locale_parse_accepts_bcp47_tags() {
    for tag in [
        "en",
        "en-GB",
        "zh-Hant-TW",
        "sr-Latn-RS",
        "es-419",
        "und",
        "de-abcdefgh",
    ] {
        assert_eq!(locale(tag).tag(), tag, "kept as given");
    }
    let longest = longest_tag();
    assert_eq!(longest.len(), MAX_LOCALE_TAG_BYTES);
    assert_eq!(locale(&longest).tag(), longest, "a tag at the bound");
    assert_eq!(Locale::UNDETERMINED.tag(), "und");
    assert_eq!(locale("und"), Locale::UNDETERMINED);
    assert_eq!(format!("{:?}", locale("en-GB")), "Locale(\"en-GB\")");
}

#[test]
fn locale_refuses_bad_tags() {
    // One byte past the bound, with every subtag within its 8 characters.
    let past = format!("{}a", longest_tag());
    for bad in [
        "",
        past.as_str(),
        "caf\u{e9}",
        "en--GB",
        "-en",
        "en-",
        "-",
        "en GB",
        "en_GB",
        "en\0",
        "en-abcdefghi",
    ] {
        assert_eq!(Locale::parse(bad), None, "{bad:?}");
    }
}

/// Language, script and region, with `-` for a missing one.
fn parts(tag: &str) -> String {
    let l = locale(tag);
    let part = |p: Option<&str>| p.unwrap_or("-").to_owned();
    format!("{}/{}/{}", l.language(), part(l.script()), part(l.region()))
}

#[test]
fn locale_parts_split_language_script_region() {
    assert_eq!(parts("en"), "en/-/-");
    assert_eq!(parts("en-GB"), "en/-/GB");
    assert_eq!(parts("zh-Hant-TW"), "zh/Hant/TW");
    assert_eq!(parts("sr-Latn"), "sr/Latn/-");
    assert_eq!(parts("sr-Latn-RS"), "sr/Latn/RS");
    assert_eq!(parts("es-419"), "es/-/419");
    assert_eq!(parts("zh-yue-HK"), "zh/-/HK");
    assert_eq!(parts("de-1996"), "de/-/-");
    assert_eq!(parts("en-x-gb"), "en/-/-");
    assert_eq!(parts("und"), "und/-/-");
}

/// The count is of the runs of an effect that reads the locale; the last value is what the first
/// build read.
fn app(values: HostValues) -> (App, Env, Rc<Cell<u32>>, Locale) {
    let made = slot::<Env>();
    let first = slot::<Locale>();
    let runs = Rc::new(Cell::new(0));
    let (m, f, r) = (made.clone(), first.clone(), Rc::clone(&runs));
    let app = App::with_host_values(painter(), values, move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            f.set(Some(env.locale.get_untracked()));
            effect(move || {
                env.locale.with(|_| ());
                r.set(r.get() + 1);
            });
            m.set(Some(env));
            cx.element()
        }
    });
    (app, take(&made), runs, take(&first))
}

#[test]
fn set_locale_writes_only_a_change() {
    let (mut app, env, runs, first) = app(HostValues::new());
    assert_eq!(first, Locale::UNDETERMINED, "no host value: und");
    app.set_viewport(100, 100, 1.0);
    drop(app.frame(FRAME_NS));
    assert_eq!(runs.get(), 1);
    app.set_locale(Locale::UNDETERMINED);
    assert_eq!(runs.get(), 1, "an equal locale writes nothing");
    assert!(app.frame(2 * FRAME_NS).is_none());
    app.set_locale(locale("en-GB"));
    assert_eq!(runs.get(), 2, "a change does");
    assert_eq!(app.update(|| env.locale.get_untracked()), locale("en-GB"));
    app.set_locale(locale("en-GB"));
    assert_eq!(runs.get(), 2);
}

#[test]
fn the_root_build_reads_the_host_locale() {
    let given = locale("sr-Latn-RS");
    let (mut app, env, _, first) = app(HostValues::new().with_locale(given));
    assert_eq!(first, given, "the root's build reads the host's locale");
    assert_eq!(app.update(|| env.locale.get_untracked()), given);
}
