//! The attributes above an item: which of them a record keeps, and whether they take the item out
//! of a shipped build.

use super::lexer::{Token, line};
use super::parser::{Cursor, split_commas};

/// What a name is to an app, the best first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    #[default]
    Promised,
    /// A doc line links to the statement that it is outside the version promise.
    Outside,
    /// `#[doc(hidden)]`, or a name that starts with `__`.
    Hidden,
}

/// What the attributes above one item say.
#[derive(Clone, Debug, Default)]
pub struct Attributes {
    pub standing: Standing,
    /// `#[macro_export]`.
    pub exported: bool,
    /// The file `#[path = "..."]` names.
    pub path: Option<String>,
    /// Under a `cfg` that no shipped build meets: a test's, or cargo-fuzz's (D-TEST-11).
    pub unshipped: bool,
    /// The other `cfg` attributes, as written.
    pub cfgs: Vec<String>,
    /// The attributes that are part of the promise: `non_exhaustive`, `repr`, the derives (in
    /// alphabetical order, as their order means nothing) and an enum's `default` variant.
    pub kept: Vec<String>,
}

impl Attributes {
    /// Reads the attributes `cursor` stands at.
    pub fn read(cursor: &mut Cursor) -> Attributes {
        let mut out = Attributes::default();
        while cursor.at("#") {
            cursor.advance();
            // `#![...]`, a module's own attribute, says nothing the record keeps.
            let inner = cursor.eat("!");
            let body = cursor.group();
            if !inner {
                out.add(body);
            }
        }
        out.kept.sort();
        out
    }

    fn add(&mut self, body: &[Token]) {
        let Some(name) = body.first() else { return };
        let argument = body.get(2..body.len().max(3) - 1).unwrap_or(&[]);
        match name.text.as_str() {
            "cfg" => match shipped(argument) {
                Some(true) => {}
                Some(false) => self.unshipped = true,
                None => self.cfgs.push(format!("#[{}]", line(body))),
            },
            "cfg_attr" => self.add_conditional(argument),
            "doc" if argument.iter().any(|t| t.is("hidden")) => self.standing = Standing::Hidden,
            "outside_promise" => self.standing = self.standing.max(Standing::Outside),
            "macro_export" => self.exported = true,
            "path" => self.path = body.last().map(|t| t.text.trim_matches('"').to_owned()),
            "derive" => {
                let mut names: Vec<String> = split_commas(argument).map(line).collect();
                names.sort();
                self.kept.push(format!("#[derive({})]", names.join(", ")));
            }
            "non_exhaustive" | "repr" | "default" => self.kept.push(format!("#[{}]", line(body))),
            _ => {}
        }
    }

    /// `#[cfg_attr(condition, attributes...)]`: kept as written when one of them would be.
    fn add_conditional(&mut self, argument: &[Token]) {
        let mut parts = split_commas(argument);
        let condition = parts.next().unwrap_or(&[]);
        let kept = ["derive", "non_exhaustive", "repr"];
        for attribute in parts {
            match shipped(condition) {
                Some(true) => self.add(attribute),
                Some(false) => {}
                None if kept.iter().any(|k| attribute[0].is(k)) => self.kept.push(format!(
                    "#[cfg_attr({}, {})]",
                    line(condition),
                    line(attribute)
                )),
                None => {}
            }
        }
    }
}

/// Whether a shipped build meets the `cfg` condition: `None` when it depends on the target or on
/// a feature.
fn shipped(condition: &[Token]) -> Option<bool> {
    let name = condition.first()?.text.as_str();
    let argument = condition.get(2..condition.len().max(3) - 1).unwrap_or(&[]);
    let parts: Vec<Option<bool>> = split_commas(argument).map(shipped).collect();
    let all = |met: bool| parts.iter().all(|part| *part == Some(met));
    match name {
        "test" | "fuzzing" => Some(false),
        "not" => parts.first()?.map(|met| !met),
        "all" if parts.contains(&Some(false)) => Some(false),
        "all" => all(true).then_some(true),
        "any" if parts.contains(&Some(true)) => Some(true),
        "any" => all(false).then_some(false),
        _ => None,
    }
}
