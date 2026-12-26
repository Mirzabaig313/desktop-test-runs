//! What an app can reach of a crate: the public items on a public path, the ones a `pub use`
//! exports, and the ones only a signature names.

use std::collections::{BTreeMap, BTreeSet};

use super::attributes::Standing;
use super::parser::{Implementation, Item, ItemKind, Member, Module, Segments};

/// An item: its module's number and its place in that module.
type Id = (usize, usize);

/// One public path to an item or a module.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Way {
    standing: Standing,
    segments: usize,
    path: String,
    cfgs: Vec<String>,
}

impl Way {
    fn root() -> Way {
        Way {
            standing: Standing::Promised,
            segments: 0,
            path: String::new(),
            cfgs: Vec::new(),
        }
    }

    fn to(&self, name: &str, standing: Standing, cfgs: &[String]) -> Way {
        let join = if self.path.is_empty() { "" } else { "::" };
        Way {
            standing: self.standing.max(of_name(name, standing)),
            segments: self.segments + 1,
            path: format!("{}{join}{name}", self.path),
            cfgs: joined(&self.cfgs, cfgs),
        }
    }
}

/// `standing`, or hidden for a name that starts with `__`.
fn of_name(name: &str, standing: Standing) -> Standing {
    if name.starts_with("__") {
        return Standing::Hidden;
    }
    standing
}

fn joined(outer: &[String], inner: &[String]) -> Vec<String> {
    let mut out = outer.to_vec();
    for cfg in inner {
        if !out.contains(cfg) {
            out.push(cfg.clone());
        }
    }
    out
}

/// A line of the record.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    /// `module::Type::method`, from the crate's root.
    pub path: String,
    pub text: String,
    pub standing: Standing,
    /// Whether a public path leads to it, and not only a signature that names it.
    pub has_path: bool,
}

/// The entries of the crate with these modules.
pub fn entries(modules: &[Module]) -> BTreeSet<Entry> {
    let mut walk = Walk {
        modules,
        ways: BTreeMap::new(),
        out: BTreeSet::new(),
        open: Vec::new(),
    };
    walk.module(0, &Way::root());
    walk.reached()
}

struct Walk<'a> {
    modules: &'a [Module],
    /// The public paths to each item.
    ways: BTreeMap<Id, BTreeSet<Way>>,
    out: BTreeSet<Entry>,
    /// The modules being walked, so a glob of a parent ends.
    open: Vec<usize>,
}

/// What a path leads to.
#[derive(Debug, Default)]
struct Found {
    items: Vec<Id>,
    modules: Vec<usize>,
}

impl Found {
    fn is_empty(&self) -> bool {
        self.items.is_empty() && self.modules.is_empty()
    }

    fn add(&mut self, other: Found) {
        self.items.extend(other.items);
        self.modules.extend(other.modules);
    }
}

impl Walk<'_> {
    /// Notes every public path through `module`, which `way` leads to.
    fn module(&mut self, module: usize, way: &Way) {
        if self.open.contains(&module) {
            return;
        }
        self.open.push(module);
        let modules = self.modules;
        let here = &modules[module];
        for (i, item) in here.items.iter().enumerate().filter(|(_, i)| i.public) {
            let way = way.to(&item.name, item.standing, &item.cfgs);
            self.ways.entry((module, i)).or_default().insert(way);
        }
        for &child in here.children.iter().filter(|&&c| modules[c].public) {
            let (name, standing) = (&modules[child].name, modules[child].standing);
            self.exported_module(child, name, &way.to(name, standing, &modules[child].cfgs));
        }
        for import in here.imports.iter().filter(|i| i.public) {
            let mut found = resolve(modules, module, &import.path, &mut Vec::new());
            // A `pub use` exports what is `pub` under the name and passes over the rest, as a
            // private module of the same name; a glob reads a private module too.
            found.items.retain(|id| modules[id.0].items[id.1].public);
            found
                .modules
                .retain(|&m| import.name.is_none() || modules[m].public);
            let target = import.path.join("::");
            assert!(
                !found.is_empty() || !is_local(modules, module, &import.path),
                "the scan cannot follow `pub use {target}` in the module `{}`",
                here.name
            );
            let Some(name) = &import.name else {
                let way = Way {
                    standing: way.standing.max(import.standing),
                    cfgs: joined(&way.cfgs, &import.cfgs),
                    ..way.clone()
                };
                for &module in &found.modules {
                    self.module(module, &way);
                }
                if found.is_empty() {
                    self.export(
                        &way.to("*", Standing::Promised, &[]),
                        &format!("{target}::*"),
                    );
                }
                continue;
            };
            let way = way.to(name, import.standing, &import.cfgs);
            if found.is_empty() {
                self.export(&way, &target);
            }
            for id in found.items {
                let item = &modules[id.0].items[id.1];
                let way = Way {
                    standing: way.standing.max(item.standing),
                    cfgs: joined(&way.cfgs, &item.cfgs),
                    ..way.clone()
                };
                self.ways.entry(id).or_default().insert(way);
            }
            for &module in &found.modules {
                self.exported_module(module, name, &way);
            }
        }
        self.open.pop();
    }

    fn exported_module(&mut self, module: usize, name: &str, way: &Way) {
        self.add(
            way,
            &way.path,
            &format!("pub mod {name}"),
            &[],
            way.standing,
        );
        self.module(module, way);
    }

    /// A name of another crate, or a second path to one of this crate's.
    fn export(&mut self, way: &Way, target: &str) {
        self.add(
            way,
            &way.path,
            &format!("pub use {target}"),
            &[],
            way.standing,
        );
    }

    fn add(&mut self, way: &Way, path: &str, text: &str, cfgs: &[String], standing: Standing) {
        let mut parts = joined(&way.cfgs, cfgs);
        parts.push(text.to_owned());
        self.out.insert(Entry {
            path: path.to_owned(),
            text: parts.join(" "),
            standing: way.standing.max(standing),
            has_path: way.segments > 0,
        });
    }

    /// Prints every item with a path, then every item only a printed signature names, until no
    /// new one turns up.
    fn reached(mut self) -> BTreeSet<Entry> {
        let modules = self.modules;
        let blocks = blocks(modules);
        let mut open: Vec<Id> = self.ways.keys().copied().collect();
        let mut printed: BTreeSet<Id> = open.iter().copied().collect();
        while let Some(id) = open.pop() {
            let named = self.item(id, blocks.get(&id).map_or(&[][..], Vec::as_slice));
            for id in named {
                if printed.insert(id) {
                    open.push(id);
                }
            }
        }
        self.out
    }

    /// Prints an item with its members and `impl`s, and returns the public types they name.
    fn item(&mut self, id: Id, blocks: &[(usize, &Implementation)]) -> Vec<Id> {
        let item = &self.modules[id.0].items[id.1];
        let ways = self.ways.get(&id).cloned().unwrap_or_default();
        let nameless = Way {
            segments: 0,
            path: format!("{}{}", self.module_path(id.0), item.name),
            standing: item.standing,
            cfgs: item.cfgs.clone(),
        };
        let way = ways.first().unwrap_or(&nameless).clone();
        for other in ways.iter().filter(|w| w.path != way.path) {
            self.export(other, &format!("crate::{}", way.path));
        }
        for same in ways.iter().filter(|w| w.path == way.path) {
            self.add(same, &way.path, &item.text, &[], way.standing);
        }
        if ways.is_empty() {
            self.add(&way, &way.path, &item.text, &[], way.standing);
        }
        let mut named = self.named(id.0, &item.mentions);
        for member in &item.members {
            named.extend(self.member(&way, id.0, member, None, &[]));
        }
        for &(module, block) in blocks {
            if let Some(of_trait) = &block.of_trait {
                self.trait_block(&way, module, of_trait, block);
                continue;
            }
            // `impl Type` and `impl Type<'_>` say nothing more; bounds and named lifetimes do.
            let plain = block.header.trim_end_matches("<'_>") == format!("impl {}", item.name);
            let header = (!plain).then_some(block.header.as_str());
            let cfgs = joined(&self.module_cfgs(module), &block.cfgs);
            for member in &block.members {
                named.extend(self.member(&way, module, member, header, &cfgs));
            }
        }
        named
    }

    fn member(
        &mut self,
        way: &Way,
        module: usize,
        member: &Member,
        header: Option<&str>,
        cfgs: &[String],
    ) -> Vec<Id> {
        let text = match header {
            Some(header) => format!("[{header}] {}", member.text),
            None => member.text.clone(),
        };
        let name = member.path.trim_start_matches([':', '.']);
        let standing = of_name(name, member.standing);
        let path = format!("{}{}", way.path, member.path);
        self.add(way, &path, &text, &joined(cfgs, &member.cfgs), standing);
        if standing == Standing::Hidden {
            return Vec::new();
        }
        self.named(module, &member.mentions)
    }

    /// An `impl` of a trait, unless it names a trait or type of this crate that no app reaches.
    fn trait_block(
        &mut self,
        way: &Way,
        module: usize,
        of_trait: &Segments,
        block: &Implementation,
    ) {
        let found = resolve(self.modules, module, of_trait, &mut Vec::new());
        let reached = found.items.iter().any(|id| self.ways.contains_key(id));
        // `From<Private> for Type` is of no use outside either.
        let private = block.mentions.iter().any(|path| {
            let items = resolve(self.modules, module, path, &mut Vec::new()).items;
            !items.is_empty()
                && items
                    .iter()
                    .all(|id| !self.modules[id.0].items[id.1].public)
        });
        if (found.is_empty() || reached) && !private {
            let cfgs = joined(&self.module_cfgs(module), &block.cfgs);
            self.add(way, &way.path, &block.header, &cfgs, way.standing);
        }
    }

    /// The public types of this crate that the paths `mentions` name, read in `module`.
    fn named(&self, module: usize, mentions: &[Segments]) -> Vec<Id> {
        let found = mentions
            .iter()
            .flat_map(|path| resolve(self.modules, module, path, &mut Vec::new()).items);
        found
            .filter(|id| {
                let item: &Item = &self.modules[id.0].items[id.1];
                item.public && item.kind == ItemKind::Type
            })
            .collect()
    }

    /// The `cfg`s around `module`: its own and its parents'.
    fn module_cfgs(&self, module: usize) -> Vec<String> {
        let here = &self.modules[module];
        if module == 0 {
            return Vec::new();
        }
        joined(&self.module_cfgs(here.parent), &here.cfgs)
    }

    fn module_path(&self, module: usize) -> String {
        if module == 0 {
            return String::new();
        }
        let here = &self.modules[module];
        format!("{}{}::", self.module_path(here.parent), here.name)
    }
}

/// The `impl`s of each item, with the module each is written in. One of a trait of this crate for
/// a type that is not is the trait's.
fn blocks(modules: &[Module]) -> BTreeMap<Id, Vec<(usize, &Implementation)>> {
    let mut out: BTreeMap<Id, Vec<(usize, &Implementation)>> = BTreeMap::new();
    for (number, module) in modules.iter().enumerate() {
        for block in &module.implementations {
            let mut items = resolve(modules, number, &block.target, &mut Vec::new()).items;
            if let (true, Some(of_trait)) = (items.is_empty(), &block.of_trait) {
                items = resolve(modules, number, of_trait, &mut Vec::new()).items;
            }
            for id in items {
                out.entry(id).or_default().push((number, block));
            }
        }
    }
    out
}

/// Whether the first segment of `path` is this crate's: a keyword, or a name `module` knows.
fn is_local(modules: &[Module], module: usize, path: &[String]) -> bool {
    let first = path.first().map_or("", String::as_str);
    ["crate", "self", "super"].contains(&first)
        || !lookup(modules, module, first, &mut Vec::new()).is_empty()
}

/// What `path` leads to from `module`: empty when it is a name of another crate. `open` holds the
/// names being looked up, so that `use a::a` ends.
fn resolve(
    modules: &[Module],
    module: usize,
    path: &[String],
    open: &mut Vec<(usize, String)>,
) -> Found {
    let mut found = Found {
        items: Vec::new(),
        modules: vec![module],
    };
    for (i, segment) in path.iter().enumerate() {
        let mut next = Found::default();
        for &at in &found.modules {
            match segment.as_str() {
                "crate" if i == 0 => next.modules.push(0),
                "self" if i == 0 => next.modules.push(at),
                "super" => next.modules.push(modules[at].parent),
                name => next.add(lookup(modules, at, name, open)),
            }
        }
        found = next;
    }
    if path.is_empty() {
        return Found::default();
    }
    found
}

/// What `name` is in `module`: its items, its child modules and what its `use`s bind.
fn lookup(modules: &[Module], module: usize, name: &str, open: &mut Vec<(usize, String)>) -> Found {
    let here = &modules[module];
    let mut found = Found::default();
    let items = here.items.iter().enumerate();
    found.items.extend(
        items
            .filter(|(_, i)| i.name == name)
            .map(|(i, _)| (module, i)),
    );
    let children = here.children.iter().copied();
    found
        .modules
        .extend(children.filter(|&c| modules[c].name == name));
    // A module and a function may share a name: `mod effect;` beside `pub use effect::effect;`.
    let key = (module, name.to_owned());
    if open.contains(&key) {
        return found;
    }
    open.push(key);
    for import in &here.imports {
        match &import.name {
            Some(bound) if bound == name => {
                found.add(resolve(modules, module, &import.path, open));
            }
            Some(_) => {}
            None => {
                for at in resolve(modules, module, &import.path, open).modules {
                    found.add(lookup(modules, at, name, open));
                }
            }
        }
    }
    open.pop();
    found
}
