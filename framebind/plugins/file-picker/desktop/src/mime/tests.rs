use super::type_by_name;

const GLOBS: &str = "\
# made by hand
60:application/x-sharedlib:*.so.[0-9]*
55:text/x-diff:*.patch
50:application/pdf:*.pdf
50:application/gzip:*.gz
50:application/x-compressed-tar:*.tar.gz
50:text/plain:*.txt
50:text/x-csrc:*.c
50:text/x-c++src:*.C:cs
50:application/x-perf-data:perf.data:cs
50:application/x-perf-data:perf.data
50:audio/ogg:*.ogg
50:video/ogg:*.ogg
50:text/x-makefile:makefile
80:text/x-late:*file
40:text/x-old:*.patch
40:text/x-long:*.x.pdf
10:text/x-readme:readme*
50:application/x-trash:*~
50:text/x-new:*.new:newflag,cs:more:fields
";

fn type_of(name: &str) -> Option<&'static str> {
    type_by_name(name.as_bytes(), GLOBS.as_bytes())
}

#[test]
fn a_name_has_its_type() {
    for (name, mime_type) in [
        ("report.pdf", Some("application/pdf")),
        ("REPORT.PDF", Some("application/pdf")),
        (".pdf", Some("application/pdf")),
        ("note.txt~", Some("application/x-trash")),
        ("pdf", None),
        ("report.pdf ", None),
        ("report", None),
        ("", None),
    ] {
        assert_eq!(type_of(name), mime_type, "{name}");
    }
}

#[test]
fn the_heaviest_then_the_longest_wins() {
    assert_eq!(type_of("a.patch"), Some("text/x-diff"), "55 over 40");
    assert_eq!(type_of("a.x.pdf"), Some("application/pdf"), "50 over 40");
    assert_eq!(type_of("a.tar.gz"), Some("application/x-compressed-tar"));
    assert_eq!(type_of("a.gz"), Some("application/gzip"));
    // A whole name before every pattern, whatever the weight.
    assert_eq!(type_of("Makefile"), Some("text/x-makefile"));
}

#[test]
fn case_counts_where_the_list_says() {
    assert_eq!(type_of("main.c"), Some("text/x-csrc"));
    assert_eq!(type_of("main.C"), Some("text/x-c++src"));
    assert_eq!(type_of("a.new"), Some("text/x-new"));
    assert_eq!(type_of("a.NEW"), None, "`cs` among other flags");
}

#[test]
fn a_name_two_types_claim_has_none() {
    assert_eq!(type_of("a.ogg"), None);
    // The same type twice is one.
    assert_eq!(type_of("perf.data"), Some("application/x-perf-data"));
}

#[test]
fn other_wildcards_are_not_used() {
    assert_eq!(type_of("readme.first"), None);
    assert_eq!(type_of("libc.so.6"), None);
    // Nor as the text they are.
    assert_eq!(type_of("readme*"), None);
}

#[test]
fn a_malformed_line_is_passed_over() {
    for line in [
        &b""[..],
        b"#50:text/x-bad:*.pdf",
        b"50",
        b"50:text/x-bad",
        b"50:text/x-bad:",
        b":text/x-bad:*.pdf",
        b"heavy:text/x-bad:*.pdf",
        b"+99:text/x-bad:*.pdf",
        b"-99:text/x-bad:*.pdf",
        b"101:text/x-bad:*.pdf",
        b"99999999999999999999:text/x-bad:*.pdf",
        b"99::*.pdf",
        b"99:bad:*.pdf",
        b"99:text/x bad:*.pdf",
        b"99:text/x-b\xc3\xa9:*.pdf",
        b"99:text/x-bad\xff:*.pdf",
        b"0:text/x-bad:__NOGLOBS__",
        b"99:text/x-bad:*",
    ] {
        let mut globs = line.to_vec();
        globs.extend_from_slice(b"\n50:application/pdf:*.pdf");
        let shown = String::from_utf8_lossy(line);
        let mime_type = type_by_name(b"a.pdf", &globs);
        assert_eq!(mime_type, Some("application/pdf"), "{shown}");
        let marker = type_by_name(b"__NOGLOBS__", &globs);
        assert_eq!(marker, None, "{shown}");
    }
}
