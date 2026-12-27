//! The scan's own tests: what it leaves out, what it follows and how it writes a line.

use super::*;

/// A crate in a folder of its own under the target's temporary folder, removed on drop.
struct Tree(PathBuf);

impl Tree {
    fn new(name: &str) -> Tree {
        // The `public_api` binary of every recorded crate runs these tests at the same time.
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("surface-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("make the tree's folder");
        Tree(dir)
    }

    fn file(&self, rel: &str, text: &str) {
        let path = self.0.join("src").join(rel);
        fs::create_dir_all(path.parent().expect("a parent folder")).expect("make a folder");
        fs::write(path, text).expect("write a source file");
    }

    /// The record's lines, a part's heading among them, without the notes at its top.
    fn lines(&self) -> Vec<String> {
        let record = record(&self.0, "a-crate");
        let items = record.lines().skip(4).filter(|l| !l.is_empty());
        items.map(str::to_owned).collect()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The lines of a crate that is one file.
fn lines_of(name: &str, source: &str) -> Vec<String> {
    let tree = Tree::new(name);
    tree.file("lib.rs", source);
    tree.lines()
}

#[test]
fn test_and_fuzz_code_is_left_out() {
    let tree = Tree::new("unshipped");
    tree.file(
        "lib.rs",
        "#[cfg(test)]\nmod tests;\n#[cfg(fuzzing)]\n#[doc(hidden)]\npub mod fuzz_entry;\n\
         #[cfg(all(test, unix))]\npub fn leaked() {}\n#[cfg(test)]\npub mod inline {\n    \
         pub fn leaked() {}\n}\n#[cfg(any(test, unix))]\npub fn on_unix() {}\n\
         #[cfg(not(test))]\npub fn api() {}\n",
    );
    assert_eq!(
        tree.lines(),
        [
            "api: pub fn api()",
            "on_unix: #[cfg(any(test, unix))] pub fn on_unix()",
        ]
    );
}

#[test]
fn only_reachable_items_are_listed() {
    let tree = Tree::new("reachable");
    tree.file(
        "lib.rs",
        "mod private;\npub mod open;\npub(crate) fn ours() {}\n\
         pub use private::{Shown, deep::Renamed as Named};\n",
    );
    tree.file(
        "private/mod.rs",
        "pub mod deep;\npub struct Shown;\npub fn unreachable() {}\nimpl Shown {\n    \
         pub fn call(&self) {}\n    fn own(&self) {}\n}\n",
    );
    tree.file("private/deep.rs", "pub enum Renamed { One }\n");
    tree.file(
        "open.rs",
        "pub use crate::private::Shown;\npub use std::fmt;\n",
    );
    assert_eq!(
        tree.lines(),
        [
            "Named: pub enum Renamed",
            "Named::One: One",
            "Shown: pub struct Shown",
            "Shown::call: pub fn call(&self)",
            "open: pub mod open",
            "open::Shown: pub use crate::Shown",
            "open::fmt: pub use std::fmt",
        ]
    );
}

#[test]
fn inline_modules_and_globs_are_followed() {
    let source = "pub mod heap {\n    pub fn count() {}\n    pub mod deep {\n        \
                  pub const N: u8 = 1;\n    }\n}\nmod all {\n    pub fn one() {}\n}\npub use all::*;\n";
    assert_eq!(
        lines_of("inline", source),
        [
            "heap: pub mod heap",
            "heap::count: pub fn count()",
            "heap::deep: pub mod deep",
            "heap::deep::N: pub const N: u8 = 1",
            "one: pub fn one()",
        ]
    );
}

#[test]
fn a_private_module_hides_no_function_of_its_name() {
    let tree = Tree::new("same-name");
    tree.file(
        "lib.rs",
        "pub mod outer;\nmod memo;\npub use memo::memo;\npub use outer::effect;\n",
    );
    tree.file("memo.rs", "pub fn memo() {}\n");
    tree.file("outer/mod.rs", "mod effect;\npub use effect::effect;\n");
    tree.file("outer/effect.rs", "pub fn effect() {}\n");
    assert_eq!(
        tree.lines(),
        [
            "effect: pub fn effect()",
            "memo: pub fn memo()",
            "outer: pub mod outer",
            "outer::effect: pub use crate::effect",
        ]
    );
}

#[test]
fn a_parameters_own_mut_is_left_out() {
    let source = "pub struct S;\nimpl S {\n    pub fn set(mut self, a: &mut u8, mut f: impl Fn(&mut u8)) {}\n    \
                  pub fn long(\n        mut self,\n        mut b: u8,\n    ) {\n    }\n}\n";
    assert_eq!(
        lines_of("own-mut", source),
        [
            "S: pub struct S",
            "S::long: pub fn long(self, b: u8)",
            "S::set: pub fn set(self, a: &mut u8, f: impl Fn(&mut u8))",
        ]
    );
}

#[test]
fn every_cfg_select_arm_is_listed() {
    let source = "cfg_select! {\n    any(unix, windows) => {\n        pub fn map() -> u8 {\n            \
                  1\n        }\n    }\n    _ => {\n        pub fn map() {}\n    }\n}\n";
    assert_eq!(
        lines_of("cfg-select", source),
        [
            "map: #[cfg(_)] pub fn map()",
            "map: #[cfg(any(unix, windows))] pub fn map() -> u8",
        ]
    );
}

#[test]
fn an_exported_macro_shows_its_patterns() {
    let source = "mod macros {\n    #[macro_export]\n    macro_rules! app {\n        \
                  (@own $a:expr) => {};\n        ($config:expr $(,)?) => { 1 };\n    }\n    \
                  macro_rules! unexported { () => {}; }\n}\n";
    assert_eq!(
        lines_of("macro", source),
        ["app!: macro_rules! app { ($config:expr $(,)?) => .. }"]
    );
}

#[test]
fn hidden_items_are_a_part_of_their_own() {
    let source = "#[doc(hidden)]\npub mod inner {\n    pub fn deep() {}\n}\npub fn __ours() {}\n\
                  pub struct S;\nimpl S {\n    #[doc(hidden)]\n    pub fn own(&self) {}\n    \
                  pub fn shown(&self) {}\n}\n";
    assert_eq!(
        lines_of("hidden", source),
        [
            "S: pub struct S",
            "S::shown: pub fn shown(&self)",
            PARTS[3].1,
            "S::own: pub fn own(&self)",
            "__ours: pub fn __ours()",
            "inner: pub mod inner",
            "inner::deep: pub fn deep()",
        ]
    );
}

#[test]
fn a_type_only_a_signature_names_is_listed() {
    let source = "mod private {\n    pub struct Handle;\n    impl Handle {\n        \
                  pub fn stop(self) {}\n    }\n    pub struct Unnamed;\n    pub fn free() {}\n}\n\
                  use private::Handle;\npub fn start() -> Handle {\n    Handle\n}\n";
    assert_eq!(
        lines_of("no-path", source),
        [
            "start: pub fn start() -> Handle",
            PARTS[2].1,
            "private::Handle: pub struct Handle",
            "private::Handle::stop: pub fn stop(self)",
        ]
    );
}

#[test]
fn a_line_holds_attributes_and_types() {
    let source = "/// Docs, with `pub fn fake()`.\n#[derive(Debug, Clone)]\n#[must_use]\n\
                  #[non_exhaustive]\npub struct Open {\n    /// Docs.\n    pub a: Vec<u8>, // why\n    \
                  #[cfg(unix)]\n    pub b: HashMap<String, u8>,\n}\npub struct Closed {\n    \
                  own: u8,\n}\npub struct Pair(pub u8, Inner);\npub enum E {\n    #[default]\n    A,\n    \
                  B { x: u8, y: Map<u8, u8> },\n    C(u8) = 3,\n}\n";
    assert_eq!(
        lines_of("attributes", source),
        [
            "Closed: pub struct Closed { .. }",
            "E: pub enum E",
            "E::A: #[default] A",
            "E::B: B { x: u8, y: Map<u8, u8> }",
            "E::C: C(u8) = 3",
            "Open.a: pub a: Vec<u8>",
            "Open.b: #[cfg(unix)] pub b: HashMap<String, u8>",
            "Open: #[derive(Clone, Debug)] #[non_exhaustive] pub struct Open",
            "Pair: pub struct Pair(pub u8, _)",
        ]
    );
}

#[test]
fn traits_and_impls_are_listed() {
    let source = "pub unsafe trait Port: Sized {\n    type Out;\n    const N: u8 = 2;\n    \
                  fn must(&self);\n    unsafe fn may(&self) {}\n}\npub struct S<T>(T);\n\
                  impl<T: Clone> S<T> {\n    pub const fn new(t: T) -> Self {\n        S(t)\n    }\n}\n\
                  impl<T> Drop for S<T> {\n    fn drop(&mut self) {}\n}\ntrait Own {}\n\
                  impl Own for S<u8> {}\nstruct Kept;\nimpl From<Kept> for S<u8> {}\nunsafe impl Port for u8 {\n    type Out = u8;\n}\n";
    assert_eq!(
        lines_of("traits", source),
        [
            "Port: pub unsafe trait Port: Sized",
            "Port: unsafe impl Port for u8",
            "Port::N: const N: u8 = 2",
            "Port::Out: type Out",
            "Port::may: unsafe fn may(&self) { .. }",
            "Port::must: fn must(&self)",
            "S: impl<T> Drop for S<T>",
            "S: pub struct S<T>(_)",
            "S::new: [impl<T: Clone> S<T>] pub const fn new(t: T) -> Self",
        ]
    );
}

#[test]
fn a_constant_shows_a_literal_value_only() {
    let source = "pub const A: u64 = 64 << 20;\npub const B: &str = \"a // b\";\n\
                  pub const C: u8 = other();\npub static D: [u8; 2] = [1, 2];\npub const E: f32 = -1.5e-3;\n";
    assert_eq!(
        lines_of("constants", source),
        [
            "A: pub const A: u64 = 64 << 20",
            "B: pub const B: &str = \"a // b\"",
            "C: pub const C: u8",
            "D: pub static D: [u8; 2]",
            "E: pub const E: f32 = -1.5e-3",
        ]
    );
}

#[test]
fn a_line_ignores_how_rustfmt_broke_it() {
    let one =
        "pub fn f<'a, T>(a: &'a T, b: (u8,)) -> Result<A, B>\nwhere\n    T: Fn(u8) -> u8,\n{\n}\n";
    let many = "pub fn f<\n    'a,\n    T,\n>(\n    a: &'a T, // why\n    b: (u8,),\n) -> Result<\n    A,\n    \
                B,\n>\nwhere\n    T: Fn(\n        u8,\n    ) -> u8,\n{\n}\n";
    let expected = ["f: pub fn f<'a, T>(a: &'a T, b: (u8,)) -> Result<A, B> where T: Fn(u8) -> u8"];
    assert_eq!(lines_of("one-line", one), expected);
    assert_eq!(lines_of("many-lines", many), expected);
    assert_eq!(
        lines_of("windows-lines", &many.replace('\n', "\r\n")),
        expected
    );
}

#[test]
fn literals_and_comments_hide_no_item() {
    let source = "/* { /* nested { */ */\npub fn a() {\n    let _ = ('{', b'\\'', \"\\\"{\", r#\"}\"{\"#, 'x');\n}\n\
                  pub fn b<'r>(r#type: &'r u8) {}\n";
    assert_eq!(
        lines_of("literals", source),
        ["a: pub fn a()", "b: pub fn b<'r>(r#type: &'r u8)"]
    );
}

#[test]
#[should_panic(expected = "cannot follow `pub use crate::gone::Item`")]
fn an_export_the_scan_cannot_follow_fails() {
    lines_of("unknown", "pub use crate::gone::Item;\n");
}

#[test]
fn a_partly_promised_crate_is_split() {
    let entry = |path: &str| Entry {
        path: path.to_owned(),
        text: String::new(),
        standing: Standing::Promised,
        has_path: true,
    };
    let parts = |path| part("framebind-host", &entry(path));
    assert_eq!(parts("AppConfig::new"), 0);
    assert_eq!(parts("app_config::WindowIdentity"), 0);
    assert_eq!(parts("AppConfigs"), 1);
    assert_eq!(parts("host::HostCore"), 1);
    assert_eq!(part("framebind-portal", &entry("connect")), 1);
    assert_eq!(part("framebind-core", &entry("App")), 0);
}

#[test]
fn a_doc_link_keeps_an_item_apart() {
    let source = "/// Docs.\npub struct S;\nimpl S {\n    /// Docs.\n    ///\n    \
                  /// For hosts, [outside the version promise](crate#what-is-promised).\n    \
                  #[must_use]\n    pub fn host(&self) {}\n    // [outside the version promise](no doc)\n    \
                  pub fn app(&self) {}\n}\n/// It is [outside the version promise](x).\n\
                  pub use other::Thing;\n/// It is [outside the version promise](x).\npub mod m {\n    \
                  pub fn deep() {}\n}\n";
    assert_eq!(
        lines_of("apart", source),
        [
            "S: pub struct S",
            "S::app: pub fn app(&self)",
            PARTS[1].1,
            "S::host: pub fn host(&self)",
            "Thing: pub use other::Thing",
            "m: pub mod m",
            "m::deep: pub fn deep()",
        ]
    );
}

#[test]
fn a_difference_names_each_line_and_what_to_do() {
    let old = "# Notes.\nA: pub struct A\nA::b: pub fn b(&self)\nC: pub fn c()\n";
    let new = "# Notes.\nA: pub struct A\nA::b: pub fn b(&self) -> u8\nD: pub fn d()\n";
    assert_eq!(difference("a-crate", old, old), None);
    let message = difference("a-crate", old, new).expect("they differ");
    for part in [
        "changed: A::b\n    recorded: pub fn b(&self)\n    now:      pub fn b(&self) -> u8\n",
        "removed: C: pub fn c()\n",
        "added: D: pub fn d()\n",
        "UPDATE_PUBLIC_API=1 cargo test -p a-crate --test public_api",
        "CHANGELOG.md",
    ] {
        assert!(message.contains(part), "{part:?} is not in {message}");
    }
}

#[test]
fn a_line_that_changes_part_is_a_difference() {
    let line = "A: pub fn a()\n";
    let hidden = format!("{}\n{line}", PARTS[3].1);
    let message = difference("a-crate", line, &hidden).expect("they differ");
    assert!(
        message.contains("added: (hidden) A: pub fn a()"),
        "{message}"
    );
}

#[test]
fn a_lab_item_an_app_would_get_is_found() {
    let list = "# the lab\n\
         AppConfig::with_lab_root: pub fn with_lab_root()\n\
         LabScreen: pub enum LabScreen\n\
         Stage::PartialRedraw: PartialRedraw\n\
         Role::Label: Label\n\
         Env.available: pub available: bool\n\
         codes::LAB_OFF: pub const LAB_OFF: i32 = -1\n\
         LabStart: #[cfg(any(test, feature = \"lab\"))] pub enum LabStart\n\
         Half::with_lab_anchor: #[cfg(framebind_lab)] pub fn with_lab_anchor()\n";
    let found = unmarked_lab_lines(list);
    let paths: Vec<&str> = found
        .iter()
        .filter_map(|line| line.split(": ").next())
        .collect();
    assert_eq!(
        paths,
        [
            "AppConfig::with_lab_root",
            "LabScreen",
            "Stage::PartialRedraw"
        ]
    );
}
