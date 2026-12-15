use super::*;

/// The buffer `PR_GET_NAME` fills: the name, then NUL bytes.
fn comm(name: &[u8]) -> [u8; MAX_THREAD_NAME_BYTES + 1] {
    let mut buffer = [0u8; MAX_THREAD_NAME_BYTES + 1];
    buffer[..name.len()].copy_from_slice(name);
    buffer
}

#[test]
fn render_name_is_what_the_kernel_keeps_of_the_builders_name() {
    let kernel = KernelName::of(RENDER_THREAD_NAME);
    assert_eq!(kernel.text(), b"framebind-rende");
    assert!(RENDER_THREAD_NAME.as_bytes().starts_with(kernel.text()));
}

#[test]
fn short_name_is_kept_whole_and_ends_in_nul() {
    let kernel = KernelName::of("abc");
    assert_eq!(kernel.text(), b"abc");
    assert!(kernel.bytes[3..].iter().all(|&b| b == 0));
}

#[test]
fn name_of_the_longest_length_keeps_its_nul() {
    let kernel = KernelName::of("0123456789abcde");
    assert_eq!(kernel.text().len(), MAX_THREAD_NAME_BYTES);
    assert_eq!(kernel.bytes[MAX_THREAD_NAME_BYTES], 0);
}

#[test]
fn long_name_is_cut_to_fifteen_bytes() {
    let kernel = KernelName::of("0123456789abcdefghij");
    assert_eq!(kernel.text(), b"0123456789abcde");
    assert_eq!(kernel.bytes[MAX_THREAD_NAME_BYTES], 0);
}

#[test]
fn cut_never_splits_a_character() {
    // 14 bytes of ASCII, then a 3-byte character that would end at byte 17.
    let kernel = KernelName::of("0123456789abcd\u{20ac}");
    assert_eq!(kernel.text(), b"0123456789abcd");
    assert!(std::str::from_utf8(kernel.text()).is_ok());
}

#[test]
fn name_stops_at_an_interior_nul() {
    let kernel = KernelName::of("ab\0cd");
    assert_eq!(kernel.text(), b"ab");
    assert!(kernel.bytes[2..].iter().all(|&b| b == 0));
}

#[test]
fn empty_name_is_all_nul() {
    let kernel = KernelName::of("");
    assert_eq!(kernel.text(), b"");
    assert_eq!(kernel.bytes, [0u8; MAX_THREAD_NAME_BYTES + 1]);
}

#[test]
fn name_matches_only_the_same_text() {
    let kernel = KernelName::of(RENDER_THREAD_NAME);
    assert!(kernel.matches(&comm(b"framebind-rende")));
    assert!(!kernel.matches(&comm(b"Thread-2")));
    assert!(!kernel.matches(&comm(b"framebind-rend")));
    assert!(!kernel.matches(&comm(b"")));
}
