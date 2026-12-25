//! `wire_vectors`: the sections, the hex readers, the text field and the pairs, with every
//! refusal.

use framebind_test::wire_vectors::{
    Vector, VectorError, hex_bytes, hex_field, hex_text, pairs, sections, text_field,
};

const FILE: &str = "\
# A comment, then a blank line.

state => - => -
reply => online=true | kind=wifi => 0101
# invalid
reply => 01 => BadMessage
";

#[test]
fn sections_split_valid_and_invalid_lines() {
    let (valid, invalid) = sections(FILE).expect("well formed");
    assert_eq!(
        valid,
        [
            Vector {
                name: "state",
                line: "state => - => -",
                fields: "-",
                hex: "-",
                reason: "",
            },
            Vector {
                name: "reply",
                line: "reply => online=true | kind=wifi => 0101",
                fields: "online=true | kind=wifi",
                hex: "0101",
                reason: "",
            },
        ]
    );
    assert_eq!(
        invalid,
        [Vector {
            name: "reply",
            line: "reply => 01 => BadMessage",
            fields: "",
            hex: "01",
            reason: "BadMessage",
        }]
    );
}

#[test]
fn a_line_without_three_parts_is_refused() {
    let text = "# head\nok => - => -\nshort => 00\n";
    assert_eq!(sections(text), Err(VectorError::BadLine { line: 3 }));
    let four = "a => b => c => d\n";
    assert_eq!(sections(four), Err(VectorError::BadLine { line: 1 }));
    let trimmed = "a =>b => c\n";
    assert_eq!(
        sections(trimmed),
        Err(VectorError::BadLine { line: 1 }),
        "the separator is exact"
    );
}

#[test]
fn plain_hex_reads_lower_case_digit_pairs() {
    assert_eq!(hex_bytes("00ff7a10"), Ok(vec![0x00, 0xff, 0x7a, 0x10]));
    assert_eq!(hex_bytes(""), Ok(Vec::new()));
}

#[test]
fn plain_hex_refuses_every_other_form() {
    assert_eq!(hex_bytes("0"), Err(VectorError::OddLength));
    assert_eq!(hex_bytes("abc"), Err(VectorError::OddLength));
    for bad in ["AB", "0A", "+f", "-1", "0x", "g0", " 0", "-", "61{3}"] {
        assert_eq!(hex_bytes(bad), Err(VectorError::NotLowerHex), "{bad}");
    }
}

#[test]
fn a_hex_field_reads_dash_and_repeats() {
    assert_eq!(hex_field("-"), Ok(Vec::new()));
    assert_eq!(hex_field("61{3}"), Ok(vec![0x61; 3]));
    assert_eq!(hex_field("0061{1}62{2}"), Ok(vec![0x00, 0x61, 0x62, 0x62]));
    assert_eq!(hex_field("01"), Ok(vec![1]));
    let big = hex_field("00{33554433}").expect("within 64 MiB");
    assert_eq!(big.len(), 33_554_433);
}

#[test]
fn a_hex_field_refuses_a_bad_repeat() {
    for bad in [
        "{3}",
        "61{",
        "61{3",
        "61{}",
        "61{x}",
        "61{-1}",
        "61{0}",
        "61{67108865}",
        "61{99999999999999999999}",
    ] {
        assert_eq!(hex_field(bad), Err(VectorError::BadRepeat), "{bad}");
    }
    assert_eq!(hex_field("6{3}"), Err(VectorError::NotLowerHex));
    assert_eq!(hex_field("61{2}a"), Err(VectorError::OddLength));
    assert_eq!(hex_field("61{2}AB"), Err(VectorError::NotLowerHex));
    assert_eq!(hex_field("--"), Err(VectorError::NotLowerHex));
}

#[test]
fn hex_text_writes_what_a_hex_field_reads() {
    assert_eq!(hex_text(&[]), "-");
    assert_eq!(hex_text(&[0x00, 0xab, 0x10]), "00ab10");
    for bytes in [&[][..], &[0], &[0xff, 0x01, 0x7f]] {
        assert_eq!(hex_field(&hex_text(bytes)), Ok(bytes.to_vec()));
    }
}

#[test]
fn a_text_field_reads_dash_and_repeats() {
    assert_eq!(text_field("-"), Ok(String::new()));
    assert_eq!(text_field("image/png"), Ok("image/png".to_owned()));
    assert_eq!(text_field("a{3}"), Ok("aaa".to_owned()));
    assert_eq!(text_field("x/é{2}z"), Ok("x/ééz".to_owned()));
    assert_eq!(text_field("a}"), Ok("a}".to_owned()), "a lone `}}` is text");
}

#[test]
fn a_text_field_refuses_a_bad_repeat() {
    for bad in ["{2}", "a{", "a{2", "a{}", "a{b}", "a{0}", "a{67108865}"] {
        assert_eq!(text_field(bad), Err(VectorError::BadRepeat), "{bad}");
    }
}

#[test]
fn pairs_split_at_the_first_equals() {
    assert_eq!(
        pairs("online=true | kind=wifi | url=a=b"),
        Ok(vec![("online", "true"), ("kind", "wifi"), ("url", "a=b")])
    );
    assert_eq!(pairs("types=-"), Ok(vec![("types", "-")]));
}

#[test]
fn a_field_without_equals_is_refused() {
    for bad in ["-", "", "online=true | kind", "kind | online=true"] {
        assert_eq!(pairs(bad), Err(VectorError::NotAPair), "{bad}");
    }
}

#[test]
fn each_refusal_reads_as_a_fixed_sentence() {
    let errors = [
        VectorError::BadLine { line: 7 },
        VectorError::OddLength,
        VectorError::NotLowerHex,
        VectorError::BadRepeat,
        VectorError::NotAPair,
    ];
    let shown: Vec<String> = errors.iter().map(ToString::to_string).collect();
    for text in &shown {
        assert!(!text.contains('7'), "no line number in {text}");
        assert!(!text.is_empty());
    }
    let error: &dyn std::error::Error = &VectorError::OddLength;
    assert_eq!(error.to_string(), "the hex has an odd number of digits");
}
