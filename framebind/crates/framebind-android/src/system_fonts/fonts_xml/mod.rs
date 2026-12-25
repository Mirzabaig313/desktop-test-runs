//! Reads the part of Android's `fonts.xml` that the fallback chain needs; [`super::chain`] makes
//! the chain of it.

/// One `<font>` of a family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FontEntry {
    pub file: String,
    pub weight: u16,
    pub italic: bool,
    pub index: u32,
    pub fallback_for: bool,
}

/// One `<family>` directly under `<familyset>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Family {
    pub name: Option<String>,
    pub langs: Vec<String>,
    pub variant: Option<String>,
    pub fonts: Vec<FontEntry>,
}

/// The file is not well-formed XML (in the subset read here), or not a `<familyset>`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct XmlError;

/// Larger than any real `fonts.xml` (Android 15's is about 90 KB) by far.
const MAX_XML: usize = 4 << 20;
pub(crate) const MAX_FAMILIES: usize = 2048;
pub(crate) const MAX_FONTS_PER_FAMILY: usize = 64;
pub(crate) const MAX_FILE_NAME: usize = 255;

/// Parses `fonts.xml` as Android 12 to 15 write it: a `<familyset>` root holding `<family>`
/// elements (`name`, `lang`, `variant`) whose `<font>` children (`weight`, `style`, `index`,
/// `fallbackFor`) hold the file name as text, before any `<axis>` children. Aliases, axes,
/// unknown elements and unknown attributes are skipped.
///
/// The XML subset: elements, attributes in `'` or `"`, comments, processing instructions (the
/// XML declaration) and the five predefined entities. Anything else (a DTD, CDATA, numeric
/// character references, a tag left open) is an error, so a damaged file is refused as a whole
/// and the caller falls back to its one font.
pub(crate) fn parse(xml: &str) -> Result<Vec<Family>, XmlError> {
    if xml.len() > MAX_XML {
        return Err(XmlError);
    }
    // A UTF-8 byte order mark may come first.
    let xml = xml.strip_prefix('\u{FEFF}').unwrap_or(xml);
    let mut lexer = Lexer { s: xml, i: 0 };
    let mut stack: Vec<&str> = Vec::new();
    let mut seen_root = false;
    let mut families = Vec::new();
    let mut family: Option<Family> = None;
    // The font being read and its text so far; `None` inside a font whose attributes are unusable.
    let mut font: Option<(Option<FontEntry>, String)> = None;
    while let Some(token) = lexer.next()? {
        match token {
            Token::Start { name, attrs, empty } => {
                if stack.is_empty() {
                    if seen_root || name != "familyset" {
                        return Err(XmlError);
                    }
                    seen_root = true;
                }
                match (stack.last().copied(), name) {
                    (Some("familyset"), "family") => family = Some(family_from(&attrs)),
                    (Some("family"), "font") => font = Some((font_from(&attrs), String::new())),
                    _ => {}
                }
                if empty {
                    end_element(
                        stack.last().copied(),
                        name,
                        &mut family,
                        &mut font,
                        &mut families,
                    );
                } else {
                    stack.push(name);
                }
            }
            Token::End(name) => {
                if stack.pop() != Some(name) {
                    return Err(XmlError);
                }
                end_element(
                    stack.last().copied(),
                    name,
                    &mut family,
                    &mut font,
                    &mut families,
                );
            }
            Token::Text(text) => {
                if stack.is_empty() {
                    if !text.trim().is_empty() {
                        return Err(XmlError);
                    }
                } else if stack.last() == Some(&"font")
                    && let Some((_, buf)) = font.as_mut()
                    && buf.len() <= MAX_FILE_NAME
                {
                    buf.push_str(&text);
                }
            }
        }
        if families.len() > MAX_FAMILIES {
            return Err(XmlError);
        }
    }
    if !seen_root || !stack.is_empty() {
        return Err(XmlError);
    }
    Ok(families)
}

/// Finishes `name`, whose parent is `parent`.
fn end_element(
    parent: Option<&str>,
    name: &str,
    family: &mut Option<Family>,
    font: &mut Option<(Option<FontEntry>, String)>,
    families: &mut Vec<Family>,
) {
    match (parent, name) {
        (Some("family"), "font") => {
            let Some((Some(mut entry), text)) = font.take() else {
                return;
            };
            let file = text.trim();
            if let Some(f) = family.as_mut()
                && !file.is_empty()
                && file.len() <= MAX_FILE_NAME
                && f.fonts.len() < MAX_FONTS_PER_FAMILY
            {
                entry.file = file.to_owned();
                f.fonts.push(entry);
            }
        }
        (Some("familyset"), "family") => families.extend(family.take()),
        _ => {}
    }
}

fn attr<'a>(attrs: &'a [(&str, String)], key: &str) -> Option<&'a str> {
    // The last one wins when an attribute repeats.
    attrs
        .iter()
        .rev()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.as_str())
}

fn family_from(attrs: &[(&str, String)]) -> Family {
    Family {
        name: attr(attrs, "name").map(str::to_owned),
        langs: attr(attrs, "lang")
            .unwrap_or("")
            .split([',', ' '])
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect(),
        variant: attr(attrs, "variant").map(str::to_owned),
        fonts: Vec::new(),
    }
}

/// `None` when the face index is not a number: that font cannot be opened.
fn font_from(attrs: &[(&str, String)]) -> Option<FontEntry> {
    let index = match attr(attrs, "index") {
        Some(i) => i.trim().parse().ok()?,
        None => 0,
    };
    Some(FontEntry {
        file: String::new(),
        weight: attr(attrs, "weight")
            .and_then(|w| w.trim().parse().ok())
            .unwrap_or(400),
        italic: attr(attrs, "style") == Some("italic"),
        index,
        fallback_for: attr(attrs, "fallbackFor").is_some(),
    })
}

enum Token<'a> {
    Start {
        name: &'a str,
        attrs: Vec<(&'a str, String)>,
        empty: bool,
    },
    End(&'a str),
    Text(String),
}

/// Splits the input into tags and text. Indices only ever stop on ASCII delimiters, so every
/// slice is on a char boundary.
struct Lexer<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }

    fn next(&mut self) -> Result<Option<Token<'a>>, XmlError> {
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return Ok(None);
            }
            if let Some(body) = rest.strip_prefix("<!--") {
                let end = body.find("-->").ok_or(XmlError)?;
                self.i += 4 + end + 3;
                continue;
            }
            if let Some(body) = rest.strip_prefix("<?") {
                let end = body.find("?>").ok_or(XmlError)?;
                self.i += 2 + end + 2;
                continue;
            }
            if rest.starts_with("<!") {
                // A DTD or CDATA section: not part of the subset.
                return Err(XmlError);
            }
            if rest.starts_with("</") {
                self.i += 2;
                let name = self.name()?;
                self.skip_space();
                self.expect(">")?;
                return Ok(Some(Token::End(name)));
            }
            if rest.starts_with('<') {
                self.i += 1;
                return self.start_tag().map(Some);
            }
            let end = rest.find('<').unwrap_or(rest.len());
            self.i += end;
            return Ok(Some(Token::Text(decode(&rest[..end])?)));
        }
    }

    fn start_tag(&mut self) -> Result<Token<'a>, XmlError> {
        let name = self.name()?;
        let mut attrs = Vec::new();
        loop {
            let spaced = self.skip_space();
            let rest = self.rest();
            if rest.starts_with("/>") {
                self.i += 2;
                return Ok(Token::Start {
                    name,
                    attrs,
                    empty: true,
                });
            }
            if rest.starts_with('>') {
                self.i += 1;
                return Ok(Token::Start {
                    name,
                    attrs,
                    empty: false,
                });
            }
            if !spaced {
                return Err(XmlError);
            }
            let key = self.name()?;
            self.skip_space();
            self.expect("=")?;
            self.skip_space();
            let rest = self.rest();
            let quote = match rest.chars().next() {
                Some(q @ ('"' | '\'')) => q,
                _ => return Err(XmlError),
            };
            let body = &rest[1..];
            let end = body.find(quote).ok_or(XmlError)?;
            let raw = &body[..end];
            if raw.contains('<') {
                return Err(XmlError);
            }
            attrs.push((key, decode(raw)?));
            self.i += 1 + end + 1;
        }
    }

    /// An ASCII name: a letter, `_` or `:`, then letters, digits, `_`, `:`, `-` or `.`.
    fn name(&mut self) -> Result<&'a str, XmlError> {
        let rest = self.rest();
        let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'-' | b'.'))
            .count();
        let name = &rest[..len];
        match name.bytes().next() {
            Some(b) if b.is_ascii_alphabetic() || b == b'_' || b == b':' => {
                self.i += len;
                Ok(name)
            }
            _ => Err(XmlError),
        }
    }

    /// Skips XML white space; returns whether there was any.
    fn skip_space(&mut self) -> bool {
        let rest = self.rest();
        let len = rest
            .bytes()
            .take_while(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            .count();
        self.i += len;
        len > 0
    }

    fn expect(&mut self, s: &str) -> Result<(), XmlError> {
        if self.rest().starts_with(s) {
            self.i += s.len();
            Ok(())
        } else {
            Err(XmlError)
        }
    }
}

/// Replaces the five predefined entities; any other `&` is an error.
fn decode(raw: &str) -> Result<String, XmlError> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let (ch, len) = [
            ("&amp;", '&'),
            ("&lt;", '<'),
            ("&gt;", '>'),
            ("&quot;", '"'),
            ("&apos;", '\''),
        ]
        .iter()
        .find(|(e, _)| tail.starts_with(e))
        .map(|(e, c)| (*c, e.len()))
        .ok_or(XmlError)?;
        out.push(ch);
        rest = &tail[len..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests;
