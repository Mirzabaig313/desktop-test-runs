//! The scanner's own tests: what it leaves out as test code and what it lists.

use super::*;

/// A source tree in a folder of its own under the target's temporary folder, removed on drop.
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
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().expect("a parent folder")).expect("make a folder");
        fs::write(path, text).expect("write a source file");
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_out_of_line_test_module_hides_its_file_and_folder() {
    let tree = Tree::new("hidden");
    tree.file(
        "lib.rs",
        "#[cfg(test)]\nmod hidden;\n#[cfg(test)]\n#[allow(dead_code)]\npub mod hidden_dir;\n\
         mod shown;\npub fn api() {}\n",
    );
    tree.file("hidden.rs", "pub fn leaked() {}\n");
    tree.file("hidden_dir.rs", "mod inner;\npub fn leaked_too() {}\n");
    tree.file("hidden_dir/inner.rs", "pub struct LeakedAgain;\n");
    tree.file(
        "shown.rs",
        "#[cfg(test)]\nmod only_test;\npub struct Shown {\n    pub field: u8,\n}\n",
    );
    tree.file("shown/only_test.rs", "pub fn leaked_in_a_child() {}\n");
    tree.file("shown/child.rs", "pub fn child() {}\n");
    let found = scan(&tree.0);
    let names: Vec<&str> = found.iter().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "lib.rs: fn api",
            "shown.rs: Shown.field",
            "shown.rs: struct Shown",
            "shown/child.rs: fn child",
        ],
        "{names:?}"
    );
}

#[test]
fn a_test_module_in_a_folder_module_is_hidden_too() {
    let tree = Tree::new("mod-rs");
    tree.file("lib.rs", "pub mod outer;\n");
    tree.file(
        "outer/mod.rs",
        "#[cfg(test)]\nmod helper;\npub fn visible() {}\n",
    );
    tree.file("outer/helper.rs", "pub fn leaked() {}\n");
    let found = scan(&tree.0);
    let names: Vec<&str> = found.iter().map(String::as_str).collect();
    assert_eq!(
        names,
        ["lib.rs: mod outer", "outer/mod.rs: fn visible"],
        "{names:?}"
    );
}

#[test]
fn a_pub_item_in_a_private_module_is_listed() {
    // The scanner does not follow `mod` visibility: the item shows though no path reaches it.
    let tree = Tree::new("private");
    tree.file("lib.rs", "mod private;\n");
    tree.file("private.rs", "pub fn inside() {}\n");
    let found = scan(&tree.0);
    assert!(found.contains("private.rs: fn inside"), "{found:?}");
}

#[test]
fn test_modules_reads_attributes_and_visibility() {
    let text = "#[cfg(test)]\nmod a;\n#[cfg(test)]\n#[allow(dead_code)]\npub(crate) mod b;\nmod c;\n\
                #[cfg(test)]\nmod d {\n}\n#[cfg(test)]\nfn e() {}\n";
    assert_eq!(test_modules(text), ["a", "b"]);
}

#[test]
fn a_fuzz_entry_module_is_hidden_like_a_test_module() {
    // `cfg(fuzzing)` items exist only in cargo-fuzz builds (D-TEST-11), so they are not surface.
    let tree = Tree::new("fuzzing");
    tree.file(
        "lib.rs",
        "#[cfg(fuzzing)]\n#[doc(hidden)]\npub mod fuzz_entry;\npub fn api() {}\n",
    );
    tree.file("fuzz_entry.rs", "pub fn leaked() {}\n");
    let found = scan(&tree.0);
    let names: Vec<&str> = found.iter().map(String::as_str).collect();
    assert_eq!(names, ["lib.rs: fn api"], "{names:?}");
    assert_eq!(
        test_modules("#[cfg(fuzzing)]\n#[doc(hidden)]\npub mod fuzz_entry;\n"),
        ["fuzz_entry"]
    );
}

#[test]
fn an_unsafe_trait_lists_its_unsafe_fn() {
    let tree = Tree::new("unsafe-trait");
    tree.file(
        "lib.rs",
        "pub unsafe trait Port {\n    /// Docs.\n    fn answer(&self) -> u8 {\n        1\n    }\n\n    \
         unsafe fn make(&self);\n}\n",
    );
    let found = scan(&tree.0);
    let names: Vec<&str> = found.iter().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "lib.rs: Port::answer",
            "lib.rs: Port::make",
            "lib.rs: trait Port"
        ],
        "{names:?}"
    );
}
