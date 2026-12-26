//! Every option of a session and of a request, what a refused one means, and the error table.

use framebind_plugin_https::platform::ErrorCode;

use super::super::{DELETE, GET, PATCH, POST, PUT, Wire, task_of};
use crate::winhttp_rules::codes::code_of;
use crate::winhttp_rules::settings::{
    Apart, Connections, Role, Setting, Value, decodes, keeps_connection, kept_apart,
    looks_for_a_new_connection, option, request_settings, set_all, set_session, timeouts,
};

const INVALID_PARAMETER: u32 = 87;
const INVALID_OPTION: u32 = 12_009;

/// One option as a line: `!` for one that protects, `?` for one that only improves.
fn shown(setting: &Setting) -> String {
    let mark = match setting.role {
        Role::Protects => "!",
        Role::Improves => "?",
    };
    let value = match setting.value {
        Value::Nothing => "nothing".to_owned(),
        Value::One([word]) => format!("{word:#x}"),
        Value::Two(words) => format!("{words:?}"),
        Value::Mark(words) => format!("{words:?}"),
    };
    format!("{mark}{} = {value}", setting.option)
}

fn request_table(wire: &Wire, keeps: bool) -> Vec<String> {
    let table = request_settings(&task_of(wire), keeps, None);
    table.iter().map(shown).collect()
}

/// Every option a session gets when WinHTTP bounds its TLS versions itself, or not.
fn session_table(is_bounded: bool) -> Vec<Setting> {
    let mut seen = Vec::new();
    let has_own_pool = set_session(is_bounded, |setting| {
        seen.push(*setting);
        Ok(())
    });
    assert_eq!(has_own_pool, Ok(true));
    seen
}

#[test]
fn a_session_gets_the_whole_table() {
    let shown = |is_bounded| {
        let table = session_table(is_bounded);
        table.iter().map(shown).collect::<Vec<_>>()
    };
    let always = ["?162 = [0, 0]", "?140 = 0x1", "?195 = 0x1"];
    assert_eq!(shown(true), always);
    // TLS 1.2 alone: such a Windows is one where 1.3 is no safe configuration.
    let mut want = vec!["!84 = 0x800", "?144 = 0x1", "?158 = 0x0"];
    want.extend(always);
    assert_eq!(shown(false), want);
}

#[test]
fn tls_13_is_never_asked_for() {
    for is_bounded in [true, false] {
        for setting in session_table(is_bounded) {
            let versions = setting.option == option::SECURE_PROTOCOLS;
            assert!(!versions || setting.value == Value::One([0x800]));
        }
    }
}

#[test]
fn an_old_windows_shares_its_connections() {
    let opened = set_session(false, |setting| match setting.option {
        option::SECURE_PROTOCOLS => Ok(()),
        _ => Err(INVALID_OPTION),
    });
    assert_eq!(opened, Ok(false));
}

/// Every table, each option once in each.
fn every_table() -> Vec<Vec<Setting>> {
    let mut tables = vec![session_table(true), session_table(false)];
    for method in [GET, POST, PUT, PATCH, DELETE] {
        let task = task_of(&Wire::new(method));
        tables.push(request_settings(&task, true, Some(7)));
        tables.push(request_settings(&task, false, None));
    }
    tables
}

#[test]
fn only_an_option_that_improves_can_be_refused() {
    for table in every_table() {
        for refused in 0..table.len() {
            for error in [INVALID_PARAMETER, INVALID_OPTION, 5] {
                let mut at = 0;
                let ended = set_all(&table, |_| {
                    at += 1;
                    if at == refused + 1 {
                        Err(error)
                    } else {
                        Ok(())
                    }
                });
                let want = match table[refused].role {
                    Role::Improves => (Ok(()), table.len()),
                    Role::Protects => (Err(ErrorCode::Io), refused + 1),
                };
                assert_eq!((ended, at), want, "{} {error}", shown(&table[refused]));
            }
        }
    }
}

#[test]
fn a_session_with_no_tls_bound_is_not_used() {
    for error in [INVALID_PARAMETER, INVALID_OPTION] {
        let set = |setting: &Setting| match setting.option {
            option::SECURE_PROTOCOLS => Err(error),
            _ => Ok(()),
        };
        assert_eq!(set_session(false, set), Err(ErrorCode::Io), "{error}");
    }
}

#[test]
fn every_option_that_protects_is_marked_so() {
    const PROTECT: [u32; 9] = [47, 63, 77, 84, 88, 91, 118, 133, 179];
    for table in every_table() {
        for setting in table {
            let protects = setting.role == Role::Protects;
            assert_eq!(
                protects,
                PROTECT.contains(&setting.option),
                "{}",
                shown(&setting)
            );
        }
    }
}

#[test]
fn a_write_asks_for_a_connection_of_its_own() {
    let marks_of = |method, keeps, mark| -> Vec<Value> {
        let table = request_settings(&task_of(&Wire::new(method)), keeps, mark);
        let marks = table.iter().filter(|setting| setting.option == 179);
        marks.map(|setting| setting.value).collect()
    };
    let marks = |method, mark| marks_of(method, false, mark);
    // A `GET` that goes out again does too.
    for method in [POST, PUT, PATCH, DELETE, GET] {
        let (one, two) = (marks(method, Some(1)), marks(method, Some(2)));
        assert_eq!((one.len(), two.len()), (1, 1));
        assert_ne!(
            one, two,
            "no connection carries the mark of another request"
        );
        // `WINHTTP_MATCH_CONNECTION_GUID_FLAG_REQUIRE_MARKED_CONNECTION`.
        assert!(matches!(one[0], Value::Mark([_, _, 1])), "{one:?}");
        assert!(marks(method, None).is_empty());
    }
    assert!(
        marks_of(GET, true, Some(1)).is_empty(),
        "a kept connection is any request's"
    );
}

#[test]
fn a_request_gets_the_whole_table() {
    let want = |feature: &str| {
        [
            feature,
            "!88 = 0x0",
            "!77 = 0x2",
            "!47 = nothing",
            "!133 = 0x0",
            "!91 = 0x4b000",
            "?7 = 0x7530",
            "!118 = 0x3",
        ]
        .map(str::to_owned)
    };
    // Cookies, redirects and authentication off; keep-alive too.
    assert_eq!(request_table(&Wire::new(GET), false), want("!63 = 0xf"));
    assert_eq!(request_table(&Wire::new(GET), true), want("!63 = 0x7"));
}

#[test]
fn no_option_turns_a_certificate_check_off() {
    // `WINHTTP_OPTION_SECURITY_FLAGS` and `WINHTTP_OPTION_DISABLE_CERT_CHAIN_BUILDING`.
    let options = every_table().concat();
    assert!(
        !options
            .iter()
            .any(|setting| [31, 171].contains(&setting.option))
    );
}

/// Windows 10 1809, 1909 and 22H2, Windows Server 2022, Windows 11's first and Windows Server 2025;
/// 0 is a Windows that does not say.
const BUILDS: [u32; 7] = [0, 17_763, 18_363, 19_045, 20_348, 22_000, 26_100];

fn ways(has_own_pools: bool, has_marks: bool, build: u32) -> Connections {
    Connections {
        has_own_pools,
        has_marks,
        build,
    }
}

#[test]
fn an_option_keeps_a_write_apart_on_every_windows() {
    for build in BUILDS {
        for (pools, marks) in [(true, false), (false, true), (true, true)] {
            assert_eq!(kept_apart(ways(pools, marks, build)), Apart::ByOption);
        }
    }
}

#[test]
fn two_sessions_keep_a_write_apart_only_where_it_was_measured() {
    for build in [19_041, 19_042, 19_045, 20_348, 22_000, 26_100] {
        assert_eq!(kept_apart(ways(false, false, build)), Apart::BySession);
    }
    for build in [0, 17_763, 18_362, 18_363, 19_040] {
        assert_eq!(kept_apart(ways(false, false, build)), Apart::Nothing);
    }
}

#[test]
fn only_a_get_keeps_its_connection() {
    for method in [GET, POST, PUT, PATCH, DELETE] {
        let task = task_of(&Wire::new(method));
        for ways in [
            ways(true, false, 0),
            ways(false, true, 0),
            ways(false, false, 19_041),
        ] {
            assert_eq!(keeps_connection(&task, ways), method == GET, "{method}");
        }
        // A write could be handed a connection left open.
        assert!(
            !keeps_connection(&task, ways(false, false, 18_363)),
            "{method}"
        );
    }
}

#[test]
fn a_write_is_looked_at_where_reports_are_known() {
    for method in [GET, POST, PUT, PATCH, DELETE] {
        let task = task_of(&Wire::new(method));
        for (build, is_known) in [
            (0, false),
            (17_763, true),
            (18_361, false),
            (18_362, true),
            (18_363, true),
            (19_040, false),
            (19_041, true),
            (19_045, true),
            (20_348, true),
            (26_100, true),
        ] {
            for (pools, marks) in [(false, false), (true, false), (false, true)] {
                let ways = ways(pools, marks, build);
                let looks = looks_for_a_new_connection(&task, ways);
                let want = is_known && method != GET && !pools && !marks;
                assert_eq!(looks, want, "{method} {ways:?}");
                // Wherever the half keeps a connection, an option or the look guards a write.
                let keeps = keeps_connection(&task_of(&Wire::new(GET)), ways);
                assert!(!keeps || pools || marks || looks || method == GET);
            }
        }
    }
}

#[test]
fn a_named_encoding_is_left_alone() {
    let named = Wire::new(GET).header("accept-ENCODING", b"br");
    assert!(!decodes(&task_of(&named)));
    assert!(
        !request_table(&named, true)
            .iter()
            .any(|line| line.starts_with("!118"))
    );
}

#[test]
fn one_address_gets_a_part_of_the_connect_bound() {
    let bounds = |connect_timeout_ms, deadline_ms| {
        let wire = Wire {
            connect_timeout_ms,
            deadline_ms,
            ..Wire::new(GET)
        };
        assert!(request_table(&wire, true).contains(&format!("?7 = {deadline_ms:#x}")));
        timeouts(&task_of(&wire))
    };
    assert_eq!(bounds(10_000, 90_001), [10_000, 5_000, 90_001, 90_001]);
    // 0 would mean no bound.
    assert_eq!(bounds(1, 1), [1, 1, 1, 1]);
}

#[test]
fn every_winhttp_error_reads_as_one_of_the_wires() {
    const CONNECT: [u32; 8] = [
        12_007, 12_029, 12_166, 12_167, 12_176, 12_177, 12_178, 12_180,
    ];
    const TLS: [u32; 14] = [
        12_037, 12_038, 12_044, 12_045, 12_057, 12_157, 12_169, 12_170, 12_175, 12_179, 12_185,
        12_186, 12_187, 12_188,
    ];
    for error in (0..200).chain(12_000..12_200) {
        let want = match error {
            12_002 => ErrorCode::Timeout,
            _ if CONNECT.contains(&error) => ErrorCode::Connect,
            _ if TLS.contains(&error) => ErrorCode::Tls,
            _ => ErrorCode::Io,
        };
        assert_eq!(code_of(error), want, "error {error}");
    }
}
