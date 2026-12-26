//! A crate's sources as modules of items: what each module declares, imports and implements.

use std::fs;
use std::path::{Path, PathBuf};

use super::attributes::{Attributes, Standing};
use super::lexer::{Kind, Token, line, tokens};

/// A place in a run of tokens.
pub struct Cursor<'a> {
    tokens: &'a [Token],
    at: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(tokens: &'a [Token]) -> Cursor<'a> {
        Cursor { tokens, at: 0 }
    }

    fn peek(&self, ahead: usize) -> Option<&'a Token> {
        self.tokens.get(self.at + ahead)
    }

    fn done(&self) -> bool {
        self.at >= self.tokens.len()
    }

    fn rest(&self) -> &'a [Token] {
        &self.tokens[self.at.min(self.tokens.len())..]
    }

    pub fn at(&self, text: &str) -> bool {
        self.peek(0).is_some_and(|t| t.is(text))
    }

    pub fn advance(&mut self) -> Option<&'a Token> {
        let token = self.peek(0);
        self.at += 1;
        token
    }

    pub fn eat(&mut self, text: &str) -> bool {
        let found = self.at(text);
        self.at += usize::from(found);
        found
    }

    /// The tokens between the bracket the cursor stands at and its partner, which it passes.
    pub fn group(&mut self) -> &'a [Token] {
        let start = self.at + 1;
        let mut depth = 0usize;
        while let Some(token) = self.advance() {
            if ["(", "[", "{"].iter().any(|open| token.is(open)) {
                depth += 1;
            } else if [")", "]", "}"].iter().any(|close| token.is(close)) {
                depth -= 1;
            }
            if depth == 0 {
                return &self.tokens[start..self.at - 1];
            }
        }
        panic!("a bracket closes: {}", line(self.tokens));
    }

    /// The tokens up to the first of `stops` outside brackets, or to the end. With `angles`, a
    /// `<` is a bracket too, which holds for types and not for expressions.
    fn until(&mut self, stops: &[&str], angles: bool) -> &'a [Token] {
        let start = self.at;
        let mut depth = 0usize;
        while let Some(token) = self.peek(0) {
            if depth == 0 && stops.iter().any(|stop| token.is(stop)) {
                break;
            }
            if ["(", "[", "{"].iter().any(|open| token.is(open)) {
                self.group();
                continue;
            }
            if angles && token.is("<") {
                depth += 1;
            } else if angles && token.is(">") {
                depth = depth.saturating_sub(1);
            }
            self.at += 1;
        }
        &self.tokens[start..self.at]
    }

    /// The tokens of the item the cursor stands at, its body or `;` included.
    fn whole_item(&mut self) -> &'a [Token] {
        let start = self.at;
        let function = self
            .peek(1)
            .is_some_and(|t| ["fn", "unsafe", "async", "extern"].iter().any(|k| t.is(k)));
        let value = (self.at("const") && !function) || self.at("static") || self.at("use");
        self.until(if value { &[";"] } else { &["{", ";"] }, false);
        if self.at("{") {
            self.group();
        } else {
            self.advance();
        }
        &self.tokens[start..self.at.min(self.tokens.len())]
    }
}

/// `tokens` split at its commas outside brackets, `<` among them; a comma at the end adds no part.
pub fn split_commas(tokens: &[Token]) -> impl Iterator<Item = &[Token]> {
    split(tokens, true)
}

fn split(tokens: &[Token], angles: bool) -> impl Iterator<Item = &[Token]> {
    let mut cursor = Cursor::new(tokens);
    std::iter::from_fn(move || {
        if cursor.done() {
            return None;
        }
        let part = cursor.until(&[","], angles);
        cursor.advance();
        Some(part)
    })
    .filter(|part| !part.is_empty())
}

/// A path as its segments; one that starts with `::` has an empty first segment.
pub type Segments = Vec<String>;

/// What kind of item a name is, as far as the record needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// A type, a trait or an alias: what a signature can name.
    Type,
    /// A function, a constant, a static or a macro.
    Value,
}

#[derive(Debug)]
pub struct Item {
    pub name: String,
    pub kind: ItemKind,
    pub public: bool,
    pub standing: Standing,
    pub cfgs: Vec<String>,
    /// What the record prints: the kept attributes and the signature.
    pub text: String,
    pub members: Vec<Member>,
    /// The paths the signature names.
    pub mentions: Vec<Segments>,
}

/// A public field, a variant, or a method, constant or type of a trait or an `impl`.
#[derive(Clone, Debug)]
pub struct Member {
    /// `::name`, or `.name` for a field.
    pub path: String,
    pub standing: Standing,
    pub cfgs: Vec<String>,
    pub text: String,
    pub mentions: Vec<Segments>,
}

/// One path of a `use`.
#[derive(Debug)]
pub struct Import {
    pub path: Segments,
    /// The name it binds; `None` for `*`.
    pub name: Option<String>,
    pub public: bool,
    pub standing: Standing,
    pub cfgs: Vec<String>,
}

#[derive(Debug)]
pub struct Implementation {
    pub header: String,
    pub target: Segments,
    pub of_trait: Option<Segments>,
    /// The paths the trait names, its arguments among them.
    pub mentions: Vec<Segments>,
    pub cfgs: Vec<String>,
    /// The public members of an `impl` without a trait.
    pub members: Vec<Member>,
}

#[derive(Debug, Default)]
pub struct Module {
    pub name: String,
    pub parent: usize,
    pub public: bool,
    pub standing: Standing,
    pub cfgs: Vec<String>,
    pub children: Vec<usize>,
    pub items: Vec<Item>,
    pub imports: Vec<Import>,
    pub implementations: Vec<Implementation>,
}

/// Every module of the crate whose root file is `root`; the first is the root.
pub fn modules(root: &Path) -> Vec<Module> {
    let mut parser = Parser {
        modules: vec![Module::default()],
    };
    let folder = root.parent().expect("a root file is in a folder");
    parser.file(root, 0, folder, &[]);
    parser.modules
}

struct Parser {
    modules: Vec<Module>,
}

/// Where the parser reads: the module, and the folder its child modules' files are in.
struct Place<'a> {
    module: usize,
    /// The folder of the file, from which `#[path]` counts.
    beside: &'a Path,
    folder: &'a Path,
    /// The `cfg_select!` arm around the items.
    cfgs: &'a [String],
}

impl Parser {
    fn file(&mut self, file: &Path, module: usize, folder: &Path, cfgs: &[String]) {
        let source = fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("read the module file {}: {e}", file.display()));
        let place = Place {
            module,
            beside: file.parent().expect("a file is in a folder"),
            folder,
            cfgs,
        };
        self.items(&tokens(&source), &place);
    }

    fn items(&mut self, tokens: &[Token], place: &Place) {
        let mut cursor = Cursor::new(tokens);
        while !cursor.done() {
            let mut attributes = Attributes::read(&mut cursor);
            let public = visibility(&mut cursor);
            let whole = cursor.whole_item();
            if whole.is_empty() || attributes.unshipped {
                continue;
            }
            attributes.cfgs.splice(0..0, place.cfgs.iter().cloned());
            self.item(whole, public, attributes, place);
        }
    }

    fn item(&mut self, whole: &[Token], public: bool, attributes: Attributes, place: &Place) {
        let mut cursor = Cursor::new(whole);
        let is_macro = whole.get(1).is_some_and(|t| t.is("!"));
        if cursor.eat("use") {
            let tree = cursor.until(&[";"], false);
            let imports = &mut self.modules[place.module].imports;
            import(tree, &[], public, &attributes, imports);
        } else if cursor.eat("mod") {
            self.module(cursor, public, &attributes, place);
        } else if cursor.at("macro_rules") {
            if attributes.exported {
                self.modules[0]
                    .items
                    .push(exported_macro(whole, &attributes));
            }
        } else if is_macro && cursor.at("cfg_select") {
            self.selected(whole, place);
        } else if !is_macro {
            self.declaration(whole, public, &attributes, place.module);
        }
    }

    fn module(&mut self, mut cursor: Cursor, public: bool, attributes: &Attributes, place: &Place) {
        let name = cursor.advance().expect("a module has a name").text.clone();
        let module = self.modules.len();
        self.modules.push(Module {
            name: name.clone(),
            parent: place.module,
            public,
            standing: attributes.standing,
            cfgs: attributes.cfgs.clone(),
            ..Module::default()
        });
        self.modules[place.module].children.push(module);
        let own_folder = place.folder.join(&name);
        if cursor.at("{") {
            let inside = Place {
                module,
                beside: place.beside,
                folder: &own_folder,
                cfgs: &[],
            };
            self.items(cursor.group(), &inside);
            return;
        }
        let beside = place.folder.join(format!("{name}.rs"));
        let (file, folder): (PathBuf, PathBuf) = match &attributes.path {
            Some(path) => (place.beside.join(path), place.beside.to_owned()),
            None if beside.is_file() => (beside, own_folder),
            None => (own_folder.join("mod.rs"), own_folder),
        };
        self.file(&file, module, &folder, &[]);
    }

    /// `cfg_select! { condition => { items } ... }`: the items of every arm, each under its
    /// condition; `_`, the last arm, is written `#[cfg(_)]`.
    fn selected(&mut self, whole: &[Token], place: &Place) {
        let mut cursor = Cursor::new(whole);
        cursor.until(&["{"], false);
        let mut arms = Cursor::new(cursor.group());
        while !arms.done() {
            let condition = format!("#[cfg({})]", line(arms.until(&["=>"], false)));
            arms.advance();
            let body = arms.group();
            arms.eat(",");
            let cfgs: Vec<String> = place.cfgs.iter().cloned().chain([condition]).collect();
            self.items(
                body,
                &Place {
                    cfgs: &cfgs,
                    ..*place
                },
            );
        }
    }

    fn declaration(
        &mut self,
        whole: &[Token],
        public: bool,
        attributes: &Attributes,
        module: usize,
    ) {
        let mut cursor = Cursor::new(whole);
        let head = cursor.until(&["{", ";"], false);
        let body = if cursor.at("{") { cursor.group() } else { &[] };
        let keyword = keyword(head);
        let module = &mut self.modules[module];
        if keyword == "impl" {
            let found = implementation(head, body, attributes);
            module.implementations.push(found);
            return;
        }
        let mut names = head;
        let (text, members) = match keyword {
            "struct" | "union" => {
                names = Cursor::new(head).until(&["("], true);
                structure(head, body)
            }
            "enum" => (line(head), variants(body)),
            "trait" => (line(head), members(body, true)),
            "const" | "static" => {
                names = Cursor::new(head).until(&["="], true);
                (constant(whole), Vec::new())
            }
            "fn" => (function(head), Vec::new()),
            "type" => (line(head), Vec::new()),
            // `extern crate`, `extern "C" { .. }`: no crate here exports from them.
            _ => return,
        };
        let mut mentions = mentions(names);
        if keyword == "struct" && names.len() < head.len() {
            mentions.extend(public_tuple_mentions(head));
        }
        let types = ["struct", "union", "enum", "trait", "type"];
        module.items.push(Item {
            name: name(whole, keyword),
            kind: if types.contains(&keyword) {
                ItemKind::Type
            } else {
                ItemKind::Value
            },
            public,
            standing: attributes.standing,
            cfgs: attributes.cfgs.clone(),
            text: with_attributes(attributes, &format!("pub {text}")),
            members,
            mentions,
        });
    }
}

/// Passes `pub`; whether it says the item is public everywhere, which `pub(crate)` does not.
fn visibility(cursor: &mut Cursor) -> bool {
    if !cursor.eat("pub") {
        return false;
    }
    let restricted = cursor.at("(")
        && cursor
            .peek(1)
            .is_some_and(|t| ["crate", "self", "super", "in"].iter().any(|k| t.is(k)));
    if restricted {
        cursor.group();
    }
    !restricted
}

/// The word that says what the item with this head is.
fn keyword(head: &[Token]) -> &str {
    let word = |before: &[&str]| {
        head.iter()
            .find(|t| t.kind == Kind::Ident && !before.contains(&t.text.as_str()))
            .map_or("", |t| t.text.as_str())
    };
    if word(&["const", "async", "unsafe", "extern"]) == "fn" {
        return "fn";
    }
    word(&["unsafe", "auto"])
}

fn name(tokens: &[Token], keyword: &str) -> String {
    let mut after = tokens.iter().skip_while(|t| !t.is(keyword)).skip(1);
    after
        .find(|t| t.kind == Kind::Ident && t.text != "mut")
        .map_or_else(String::new, |t| t.text.clone())
}

fn with_attributes(attributes: &Attributes, text: &str) -> String {
    let mut parts = attributes.kept.clone();
    parts.push(text.to_owned());
    parts.join(" ")
}

/// A struct's head and its public fields. ` { .. }` says that it has private ones, so that only
/// its own crate can write it out; a private field of a tuple struct is `_`.
fn structure(head: &[Token], body: &[Token]) -> (String, Vec<Member>) {
    let mut cursor = Cursor::new(head);
    let start = cursor.until(&["("], true);
    if cursor.at("(") {
        let fields: Vec<String> = split_commas(cursor.group())
            .map(|field| {
                let mut field = Cursor::new(field);
                Attributes::read(&mut field);
                if visibility(&mut field) {
                    format!("pub {}", line(field.rest()))
                } else {
                    String::from("_")
                }
            })
            .collect();
        let end = match cursor.rest() {
            [] => String::new(),
            bounds => format!(" {}", line(bounds)),
        };
        return (
            format!("{}({}){end}", line(start), fields.join(", ")),
            Vec::new(),
        );
    }
    let mut fields = Vec::new();
    let mut private = false;
    for field in split_commas(body) {
        let mut cursor = Cursor::new(field);
        let attributes = Attributes::read(&mut cursor);
        if !visibility(&mut cursor) {
            private = true;
            continue;
        }
        let text = format!("pub {}", line(cursor.rest()));
        let name = &cursor.rest()[0].text;
        fields.push(member(format!(".{name}"), text, cursor.rest(), &attributes));
    }
    let end = if private { " { .. }" } else { "" };
    (format!("{}{end}", line(head)), fields)
}

/// The paths the public fields of a tuple struct name.
fn public_tuple_mentions(head: &[Token]) -> Vec<Segments> {
    let mut cursor = Cursor::new(head);
    cursor.until(&["("], true);
    split_commas(cursor.group())
        .filter(|field| visibility(&mut Cursor::new(field)))
        .flat_map(mentions)
        .collect()
}

fn variants(body: &[Token]) -> Vec<Member> {
    split(body, false)
        .map(|variant| {
            let mut cursor = Cursor::new(variant);
            let attributes = Attributes::read(&mut cursor);
            let variant = cursor.rest();
            let path = format!("::{}", variant[0].text);
            member(path, line(variant), variant, &attributes)
        })
        .collect()
}

/// The members of a trait, or the public ones of an `impl`. ` { .. }` after a trait's method says
/// that it has a body, so that an implementor may leave it out.
fn members(body: &[Token], of_trait: bool) -> Vec<Member> {
    let mut out = Vec::new();
    let mut cursor = Cursor::new(body);
    while !cursor.done() {
        let attributes = Attributes::read(&mut cursor);
        let public = visibility(&mut cursor);
        let whole = cursor.whole_item();
        if attributes.unshipped || !(public || of_trait) || whole.is_empty() {
            continue;
        }
        let mut item = Cursor::new(whole);
        let head = item.until(&["{", ";"], false);
        let keyword = keyword(head);
        let text = match keyword {
            "const" => constant(whole),
            "fn" if of_trait && item.at("{") => format!("{} {{ .. }}", function(head)),
            "fn" => function(head),
            "type" => line(head),
            _ => continue,
        };
        let head = match keyword {
            "const" => Cursor::new(head).until(&["="], true),
            _ => head,
        };
        let text = if of_trait {
            text
        } else {
            format!("pub {text}")
        };
        let path = format!("::{}", name(whole, keyword));
        out.push(member(path, text, head, &attributes));
    }
    out
}

/// A function's head without the `mut` of `mut self` and `mut name: Type`, which is its body's
/// affair and not its caller's.
fn function(head: &[Token]) -> String {
    let own = |i: usize| {
        i > 0
            && head[i].is("mut")
            && (head[i - 1].is("(") || head[i - 1].is(","))
            && head.get(i + 1).is_some_and(|t| t.kind == Kind::Ident)
    };
    let mut kept = Vec::new();
    for (i, token) in head.iter().enumerate().filter(|(i, _)| !own(*i)) {
        let mut token = token.clone();
        if i > 0 && own(i - 1) {
            token.gap = head[i - 1].gap;
        }
        kept.push(token);
    }
    line(&kept)
}

fn member(path: String, text: String, tokens: &[Token], attributes: &Attributes) -> Member {
    Member {
        path,
        standing: attributes.standing,
        cfgs: attributes.cfgs.clone(),
        text: with_attributes(attributes, &text),
        mentions: mentions(tokens),
    }
}

/// A constant or static, with its value where that is made of plain literals.
fn constant(whole: &[Token]) -> String {
    let mut cursor = Cursor::new(whole);
    let head = line(cursor.until(&["=", ";"], true));
    if !cursor.eat("=") {
        return head;
    }
    let value = cursor.until(&[";"], false);
    let plain = value.iter().all(|t| match t.kind {
        Kind::Number | Kind::Text => true,
        Kind::Ident => t.is("true") || t.is("false"),
        Kind::Punct => ["-", "+", "*", "/", "<", "(", ")"].iter().any(|p| t.is(p)),
        Kind::Lifetime => false,
    });
    if plain {
        format!("{head} = {}", line(value))
    } else {
        head
    }
}

fn implementation(head: &[Token], body: &[Token], attributes: &Attributes) -> Implementation {
    let mut cursor = Cursor::new(head);
    cursor.eat("unsafe");
    cursor.advance();
    if cursor.at("<") {
        cursor.advance();
        cursor.until(&[">"], true);
        cursor.advance();
    }
    let types = cursor.until(&["where"], true);
    let mut types = Cursor::new(types);
    let first = types.until(&["for"], true);
    let of_trait = types.eat("for").then(|| type_path(first));
    let target = match of_trait {
        Some(_) => type_path(types.rest()),
        None => type_path(first),
    };
    let members = if of_trait.is_none() {
        members(body, false)
    } else {
        Vec::new()
    };
    Implementation {
        header: line(head),
        target,
        mentions: of_trait.iter().flat_map(|_| mentions(first)).collect(),
        of_trait,
        cfgs: attributes.cfgs.clone(),
        members,
    }
}

/// The path of the type or trait `tokens` names, without its arguments; empty for a tuple, a
/// slice and the like.
fn type_path(tokens: &[Token]) -> Segments {
    let start = tokens
        .iter()
        .position(|t| {
            let before = ["&", "mut", "dyn", "!"].iter().any(|b| t.is(b));
            !before && t.kind != Kind::Lifetime
        })
        .unwrap_or(tokens.len());
    paths(&tokens[start..])
        .next()
        .filter(|(at, _)| *at == 0)
        .map_or_else(Vec::new, |(_, path)| path)
}

fn mentions(tokens: &[Token]) -> Vec<Segments> {
    paths(tokens).map(|(_, path)| path).collect()
}

/// The paths in `tokens`, each with where it starts.
fn paths(tokens: &[Token]) -> impl Iterator<Item = (usize, Segments)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < tokens.len() && tokens[at].kind != Kind::Ident && !tokens[at].is("::") {
            at += 1;
        }
        let start = at;
        let mut path = Vec::new();
        if tokens.get(at)?.is("::") {
            path.push(String::new());
            at += 1;
        }
        while let Some(segment) = tokens.get(at).filter(|t| t.kind == Kind::Ident) {
            path.push(segment.text.clone());
            at += 1;
            let more = tokens.get(at).is_some_and(|t| t.is("::"))
                && tokens.get(at + 1).is_some_and(|t| t.kind == Kind::Ident);
            if !more {
                break;
            }
            at += 1;
        }
        Some((start, path))
    })
}

/// Adds every path of the `use` tree `tree` after `prefix`.
fn import(
    tree: &[Token],
    prefix: &[String],
    public: bool,
    attributes: &Attributes,
    out: &mut Vec<Import>,
) {
    let mut path = prefix.to_vec();
    let mut name = None;
    let mut cursor = Cursor::new(tree);
    if cursor.eat("::") && path.is_empty() {
        path.push(String::new());
    }
    while !cursor.done() {
        if cursor.at("{") {
            for part in split_commas(cursor.group()) {
                import(part, &path, public, attributes, out);
            }
            return;
        }
        if cursor.eat("as") {
            name = cursor.advance().map(|t| t.text.clone());
        } else if cursor.eat("*") {
            path.push(String::from("*"));
        } else if !cursor.eat("::") {
            path.push(cursor.advance().expect("not done").text.clone());
        }
    }
    // `a::{self}` names `a`.
    if path.len() > 1 && path.last().is_some_and(|last| last == "self") {
        path.pop();
    }
    let glob = path.last().is_some_and(|last| last == "*");
    let bound = if glob {
        path.pop();
        None
    } else {
        name.or_else(|| path.last().cloned())
    };
    out.push(Import {
        path,
        name: bound,
        public,
        standing: attributes.standing,
        cfgs: attributes.cfgs.clone(),
    });
}

/// An exported macro with the patterns an app may write; a pattern that starts with `@` is the
/// macro's own.
fn exported_macro(whole: &[Token], attributes: &Attributes) -> Item {
    let name = whole[2].text.clone();
    let mut cursor = Cursor::new(whole);
    cursor.at = 3;
    let mut arms = Cursor::new(cursor.group());
    let mut patterns = Vec::new();
    while !arms.done() {
        let start = arms.at;
        let pattern = arms.group();
        if !pattern.first().is_some_and(|t| t.is("@")) {
            patterns.push(format!("{} => ..", line(&arms.tokens[start..arms.at])));
        }
        arms.eat("=>");
        arms.group();
        arms.eat(";");
    }
    Item {
        name: format!("{name}!"),
        kind: ItemKind::Value,
        public: true,
        standing: attributes.standing,
        cfgs: attributes.cfgs.clone(),
        text: format!("macro_rules! {name} {{ {} }}", patterns.join("; ")),
        members: Vec::new(),
        mentions: Vec::new(),
    }
}
