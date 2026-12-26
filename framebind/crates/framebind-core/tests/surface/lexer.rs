//! Rust source text as tokens, without its comments, and a run of tokens as one line of text that
//! does not depend on where `rustfmt` broke the lines.

/// What stood between a token and the one before it. A comment counts as the space or line break
/// around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gap {
    None,
    Space,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ident,
    Number,
    /// A string, byte string or character, with its quotes.
    Text,
    Lifetime,
    /// One character, but for `::`, `->` and `=>`.
    Punct,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub text: String,
    pub kind: Kind,
    pub gap: Gap,
}

impl Token {
    pub fn is(&self, text: &str) -> bool {
        self.text == text && self.kind != Kind::Text
    }
}

/// What a doc line holds that keeps an item apart from the version promise, whatever else it says:
/// a link to the statement. The scan reads such a line as the attribute `#[outside_promise]`.
pub const OUTSIDE_PROMISE: &str = "[outside the version promise](";

/// The tokens of `source`.
pub fn tokens(source: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut gap = Gap::None;
    let mut at = 0;
    while let Some(c) = source[at..].chars().next() {
        let rest = &source[at..];
        if c.is_whitespace() {
            gap = gap.max(if c == '\n' { Gap::Line } else { Gap::Space });
            at += c.len_utf8();
            continue;
        }
        if rest.starts_with("//") {
            let line = rest.lines().next().unwrap_or("");
            if line.starts_with("///") && line.contains(OUTSIDE_PROMISE) {
                out.extend(outside_promise());
            }
            at += rest.find('\n').unwrap_or(rest.len());
            continue;
        }
        if rest.starts_with("/*") {
            gap = gap.max(Gap::Space);
            at += block_comment(rest);
            continue;
        }
        let (kind, len) = token(rest, c);
        out.push(Token {
            text: rest[..len].to_owned(),
            kind,
            gap,
        });
        gap = Gap::None;
        at += len;
    }
    out
}

fn outside_promise() -> [Token; 4] {
    let token = |text: &str, kind| Token {
        text: text.to_owned(),
        kind,
        gap: Gap::Line,
    };
    [
        token("#", Kind::Punct),
        token("[", Kind::Punct),
        token("outside_promise", Kind::Ident),
        token("]", Kind::Punct),
    ]
}

/// The kind and length of the token `rest` starts with; `c` is its first character.
fn token(rest: &str, c: char) -> (Kind, usize) {
    if let Some(len) = text_literal(rest) {
        return (Kind::Text, len);
    }
    if c == '\'' {
        return quote(rest);
    }
    if c.is_ascii_digit() {
        return (Kind::Number, number(rest));
    }
    if is_ident(c) {
        return (Kind::Ident, ident_len(rest));
    }
    let pair = ["::", "->", "=>"].iter().any(|p| rest.starts_with(p));
    (Kind::Punct, if pair { 2 } else { c.len_utf8() })
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn ident_len(rest: &str) -> usize {
    // A raw identifier, `r#type`.
    let start = if rest.starts_with("r#") { 2 } else { 0 };
    rest[start..]
        .find(|c| !is_ident(c))
        .map_or(rest.len(), |end| start + end)
}

/// The length of a string or byte literal at the start of `rest`, raw or not.
fn text_literal(rest: &str) -> Option<usize> {
    let prefix = rest
        .find(|c: char| !matches!(c, 'b' | 'c' | 'r'))
        .filter(|&len| len <= 2)?;
    let body = &rest[prefix..];
    if prefix == 1 && rest.starts_with("b'") {
        return Some(1 + quote(body).1);
    }
    if rest[..prefix].ends_with('r') {
        let hashes = body.find(|c| c != '#')?;
        if !body[hashes..].starts_with('"') {
            return None;
        }
        let end = format!("\"{}", "#".repeat(hashes));
        let open = prefix + hashes + 1;
        let len = rest[open..].find(&end).expect("a raw string ends");
        return Some(open + len + end.len());
    }
    body.starts_with('"').then(|| prefix + quoted(body, '"'))
}

/// The length of the literal between two `quote`s that `body` starts with.
fn quoted(body: &str, quote: char) -> usize {
    let mut escaped = false;
    for (i, c) in body.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            c if c == quote => return i + 1,
            _ => {}
        }
    }
    panic!("a literal ends: {}", body.lines().next().unwrap_or(""));
}

/// A character literal or a lifetime.
fn quote(rest: &str) -> (Kind, usize) {
    let mut chars = rest.chars().skip(1);
    let first = chars.next();
    if first == Some('\\') || chars.next() == Some('\'') {
        return (Kind::Text, quoted(rest, '\''));
    }
    (Kind::Lifetime, 1 + ident_len(&rest[1..]))
}

fn number(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    let mut len = ident_len(rest);
    let fraction = bytes.get(len) == Some(&b'.')
        && !matches!(
            bytes.get(len + 1),
            Some(b'.' | b'_' | b'a'..=b'z' | b'A'..=b'Z')
        );
    if fraction {
        len += 1 + ident_len(&rest[len + 1..]);
    }
    let exponent = rest[..len].ends_with(['e', 'E']) && !rest.starts_with("0x");
    if exponent && matches!(bytes.get(len), Some(b'-' | b'+')) {
        len += 1 + ident_len(&rest[len + 1..]);
    }
    len
}

/// The length of the block comment `rest` starts with; they nest.
fn block_comment(rest: &str) -> usize {
    let (mut depth, mut at) = (0usize, 0);
    loop {
        let left = &rest[at..];
        if left.starts_with("/*") {
            depth += 1;
            at += 2;
        } else if left.starts_with("*/") {
            depth -= 1;
            at += 2;
        } else {
            at += left.chars().next().expect("a comment ends").len_utf8();
        }
        if depth == 0 {
            return at;
        }
    }
}

/// `tokens` as one line: spaces joined, and a list `rustfmt` broke over several lines written as
/// it writes a list that fits on one.
pub fn line(tokens: &[Token]) -> String {
    let mut out = String::new();
    let mut before: Option<&Token> = None;
    for (i, token) in tokens.iter().enumerate() {
        if token.is(",") && ends_broken_list(tokens.get(i + 1)) {
            continue;
        }
        let space = before.is_some_and(|before| match token.gap {
            Gap::None => false,
            Gap::Space => true,
            Gap::Line => {
                let opened = ["(", "[", "<"].iter().any(|open| before.is(open));
                !opened && ![")", "]", ">"].iter().any(|close| token.is(close))
            }
        });
        if space {
            out.push(' ');
        }
        // A string may hold a line break; the record has one item per line.
        out.push_str(&token.text.replace('\n', "\\n"));
        before = Some(token);
    }
    out
}

/// Whether the token after a comma shows that the comma only ended the last line of a broken
/// list. A tuple of one, `(T,)`, has no line break there and keeps its comma.
fn ends_broken_list(next: Option<&Token>) -> bool {
    next.is_none_or(|next| {
        next.gap == Gap::Line && [")", "]", ">", "}"].iter().any(|close| next.is(close))
    })
}
