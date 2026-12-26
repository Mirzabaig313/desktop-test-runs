use super::{LabAnchor, pem};

#[test]
fn the_anchor_is_for_its_own_server_only() {
    let anchor = LabAnchor::new("LocalHost:8443", b"der").expect("a host and a port");
    let is_for = |host: &str, port| anchor.pem_for(host, port).is_some();
    assert!(is_for("localhost", 8443));
    assert!(!is_for("localhost", 443));
    assert!(!is_for("localhost", 8443 + 65_536));
    assert!(!is_for("a.localhost", 8443));
    let named = LabAnchor::new("a.example", b"der").expect("a host");
    assert!(named.pem_for("a.example", 443).is_some());
    for bad in [
        "",
        ":443",
        "a.example:",
        "a.example:0",
        "a.example:70000",
        "a.example:x",
        "127.0.0.1:8443",
    ] {
        assert!(LabAnchor::new(bad, b"der").is_none(), "{bad}");
    }
}

#[test]
fn the_certificate_is_written_as_pem() {
    // The test vectors of RFC 4648, section 10.
    for (der, digits) in [
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ] {
        let want = format!("-----BEGIN CERTIFICATE-----\n{digits}\n-----END CERTIFICATE-----\n");
        assert_eq!(pem(der.as_bytes()), want.as_bytes());
    }
    let long = pem(&[0xff; 100]);
    let lines: Vec<&[u8]> = long.split(|&byte| byte == b'\n').collect();
    assert_eq!(lines[1], [b'/'; 64]);
}
