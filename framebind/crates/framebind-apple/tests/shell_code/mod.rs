//! The Swift shell read as text.

use std::fs;
use std::path::Path;

const SHELL: &str = "../../apple/FramebindHost/Sources/FramebindHost";

/// `file` without its `//` comments.
pub fn code_of(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(SHELL).join(file);
    let source =
        fs::read_to_string(path).unwrap_or_else(|_| panic!("a shell file is readable: {file}"));
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The body of the first function that holds `head`, with its braces.
pub fn body_of<'a>(code: &'a str, head: &str) -> &'a str {
    let at = code
        .find(head)
        .unwrap_or_else(|| panic!("the code has {head}"));
    let open = at + code[at..].find('{').expect("the function has a body");
    let mut depth = 0usize;
    for (offset, c) in code[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 1 => return &code[open..=open + offset],
            '}' => depth -= 1,
            _ => {}
        }
    }
    panic!("the braces of {head} close");
}

pub fn comes_before(body: &str, first: &str, then: &str) -> bool {
    matches!((body.find(first), body.find(then)), (Some(a), Some(b)) if a < b)
}

/// `code` with single spaces, and none inside a bracket, so that a call reads the same when it is
/// wrapped. A trailing comma still makes a difference.
pub fn squeezed(code: &str) -> String {
    let words: Vec<&str> = code.split_whitespace().collect();
    words
        .join(" ")
        .replace("( ", "(")
        .replace(" )", ")")
        .replace("[ ", "[")
        .replace(" ]", "]")
}
