//! The platform blocks of a template text.

use crate::create::render::{Values, fill};
use crate::exit::Outcome;
use crate::project::platforms::Platforms;

fn values(list: &str) -> Values {
    Values::new("hello", "com.example.hello", "Hello")
        .with_platforms(Platforms::parse(list).expect("a platforms list"))
}

const TEXT: &str = "a\n{{#android}}\nA {{crate}}\n{{/android}}\n{{#ios}}\nI\n{{/ios}}\n\
                    {{#mac}}\nM\n{{/mac}}\n{{#apple}}\nP\n{{/apple}}\n\
                    {{#linux}}\nL\n{{/linux}}\n{{#windows}}\nW\n{{/windows}}\n\
                    {{#desktop}}\nD\n{{/desktop}}\nz\n";

#[test]
fn a_block_is_kept_for_its_platform_only() {
    let kept = |list: &str| fill("f", TEXT, &values(list)).expect("filled");
    assert_eq!(kept("android"), "a\nA hello\nz\n");
    assert_eq!(kept("ios"), "a\nI\nP\nz\n");
    assert_eq!(kept("mac"), "a\nM\nP\nz\n");
    assert_eq!(kept("ios,mac"), "a\nI\nM\nP\nz\n");
    assert_eq!(kept("android,ios,mac"), "a\nA hello\nI\nM\nP\nz\n");
    assert_eq!(kept("linux"), "a\nL\nD\nz\n");
    assert_eq!(kept("windows"), "a\nW\nD\nz\n");
    assert_eq!(kept("mac,linux,windows"), "a\nM\nP\nL\nW\nD\nz\n");
}

#[test]
fn a_text_with_no_blocks_is_unchanged() {
    assert_eq!(
        fill("f", "one\ntwo", &values("mac")).as_deref(),
        Ok("one\ntwo")
    );
}

#[test]
fn a_broken_block_fails_the_render() {
    let broken = [
        "{{#android}}\nno end\n",
        "{{/android}}\n",
        "{{#android}}\n{{#ios}}\n{{/ios}}\n{{/android}}\n",
        "{{#android}}\n{{#android}}\n{{/android}}\n",
        "{{#android}}\n{{/ios}}\n",
        "{{#web}}\n{{/web}}\n",
        "{{#}}\n{{/}}\n",
        "{{#android}} text\n{{/android}}\n",
    ];
    for text in broken {
        let failure = fill("README.md", text, &values("android")).expect_err(text);
        assert_eq!(failure.outcome(), Outcome::StepFailed, "{text}");
    }
    let failure = fill("README.md", "{{#android}}\n", &values("android")).expect_err("open");
    assert_eq!(
        failure.message(),
        Some(
            "the template file README.md holds a broken platform block; this build of framebind is broken"
        )
    );
}
