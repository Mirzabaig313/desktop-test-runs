use harfrust::Script;

use super::*;

const LATN: Script = Script::LATIN;
const CYRL: Script = Script::CYRILLIC;

#[test]
fn latin_then_cyrillic_are_two_runs() {
    let (runs, carry) = script_runs("Hello мир", None);
    assert_eq!(runs, vec![(0..6, LATN), (6..12, CYRL)]);
    assert_eq!(carry, Some(CYRL));
}

#[test]
fn leading_common_text_takes_the_next_script() {
    let (runs, carry) = script_runs("123, мир", None);
    assert_eq!(runs, vec![(0..11, CYRL)]);
    assert_eq!(carry, Some(CYRL));
}

#[test]
fn common_text_takes_the_script_before_it() {
    // The comma, space and digits after the Latin word stay Latin, up to the Cyrillic.
    let (runs, _) = script_runs("Hi, 42 мир", None);
    assert_eq!(runs, vec![(0..7, LATN), (7..13, CYRL)]);
}

#[test]
fn text_with_no_script_is_one_common_run() {
    let text = "3.14 \u{1F600} 1,024";
    let (runs, carry) = script_runs(text, None);
    assert_eq!(runs, vec![(0..text.len(), Script::COMMON)]);
    assert_eq!(carry, None, "nothing for the text after to look back to");
}

#[test]
fn inherited_marks_stay_with_their_base() {
    // A combining acute (Inherited) on a Cyrillic letter, then a Latin letter.
    let (runs, _) = script_runs("и\u{301}a", None);
    assert_eq!(runs, vec![(0..4, CYRL), (4..5, LATN)]);
    // A mark with a script of its own (U+0610 is Arabic) on a Latin base stays in the
    // base's run: a grapheme cluster is never split between runs.
    assert_eq!(harfrust::unicode::script(0x610), Script::ARABIC);
    let (runs, _) = script_runs("a\u{610}b", None);
    assert_eq!(runs, vec![(0..4, LATN)]);
    // A cluster whose first character has no script takes the script before it, even when a
    // later character of it has one: a digit with an Arabic mark after Cyrillic.
    let text = "мир 1\u{610}";
    let (runs, _) = script_runs(text, None);
    assert_eq!(runs, vec![(0..text.len(), CYRL)]);
}

#[test]
fn emoji_between_scripts_go_with_the_text_before() {
    let text = "Hi \u{1F600} мир";
    let emoji_end = "Hi \u{1F600} ".len();
    let (runs, _) = script_runs(text, None);
    assert_eq!(
        runs,
        vec![(0..emoji_end, LATN), (emoji_end..text.len(), CYRL)]
    );
    let text = "мир \u{1F600} Hi";
    let emoji_end = "мир \u{1F600} ".len();
    let (runs, _) = script_runs(text, None);
    assert_eq!(
        runs,
        vec![(0..emoji_end, CYRL), (emoji_end..text.len(), LATN)]
    );
}

#[test]
fn the_carry_continues_a_script_across_a_chunk() {
    // Common text after a cut looks back to the script before it, as it does whole.
    let (runs, carry) = script_runs("42, Hi", Some(CYRL));
    assert_eq!(runs, vec![(0..4, CYRL), (4..6, LATN)]);
    assert_eq!(carry, Some(LATN));
    // A chunk with no script of its own passes the carry on.
    let (runs, carry) = script_runs("42 ", Some(CYRL));
    assert_eq!(runs, vec![(0..3, CYRL)]);
    assert_eq!(carry, Some(CYRL));
    // Whole and in two pieces: the same scripts.
    let text = "Hello, мир! 42 ok";
    let (whole, _) = script_runs(text, None);
    let cut = "Hello, мир! ".len();
    let (first, carry) = script_runs(&text[..cut], None);
    let (second, _) = script_runs(&text[cut..], carry);
    let joined: Vec<_> = first
        .into_iter()
        .chain(
            second
                .into_iter()
                .map(|(r, s)| (r.start + cut..r.end + cut, s)),
        )
        .collect();
    assert_eq!(merged(joined), whole);
}

#[test]
fn han_hiragana_and_katakana_are_separate_runs() {
    let (runs, _) = script_runs("日本語のテキスト", None);
    assert_eq!(
        runs,
        vec![
            (0..9, Script::HAN),
            (9..12, Script::HIRAGANA),
            (12..24, Script::KATAKANA)
        ]
    );
}

#[test]
fn empty_text_has_no_runs() {
    assert_eq!(script_runs("", Some(CYRL)), (vec![], Some(CYRL)));
}

/// Neighbouring runs of one script joined, as one piece of text would give them.
fn merged(runs: Vec<(Range<usize>, Script)>) -> Vec<(Range<usize>, Script)> {
    let mut out: Vec<(Range<usize>, Script)> = Vec::new();
    for (r, s) in runs {
        match out.last_mut() {
            Some((last, script)) if *script == s && last.end == r.start => last.end = r.end,
            _ => out.push((r, s)),
        }
    }
    out
}
