//! The answer to a finished task, from its end and the reason the half recorded, case by case
//! with no session: the error table of the design, read from `NSURLError.h`.

use framebind_plugin_https::platform::ErrorCode;

use crate::engine::{Reason, TaskEnd, Verdict, verdict};

/// Each `NSURLErrorDomain` code the table names, and its answer when no reason is recorded.
const URL_ERRORS: [(i64, ErrorCode); 25] = [
    (-1003, ErrorCode::Connect),
    (-1004, ErrorCode::Connect),
    (-1006, ErrorCode::Connect),
    (-1009, ErrorCode::Connect),
    (-1018, ErrorCode::Connect),
    (-1019, ErrorCode::Connect),
    (-1020, ErrorCode::Connect),
    (-1001, ErrorCode::Timeout),
    (-1200, ErrorCode::Tls),
    (-1201, ErrorCode::Tls),
    (-1202, ErrorCode::Tls),
    (-1203, ErrorCode::Tls),
    (-1204, ErrorCode::Tls),
    (-1205, ErrorCode::Tls),
    (-1206, ErrorCode::Tls),
    (-1022, ErrorCode::Tls),
    // A cancel from outside the half: every cancel of its own records a reason first.
    (-999, ErrorCode::Io),
    (-1005, ErrorCode::Io),
    (-1011, ErrorCode::Io),
    (-1017, ErrorCode::Io),
    (-1015, ErrorCode::Io),
    (-1016, ErrorCode::Io),
    (-1103, ErrorCode::Io),
    (-1007, ErrorCode::Io),
    (-1, ErrorCode::Io),
];

#[test]
fn each_error_code_maps_as_the_table_says() {
    for (code, answer) in URL_ERRORS {
        assert_eq!(
            verdict(TaskEnd::UrlError(code), None, false),
            Verdict::Error(answer),
            "{code}"
        );
    }
    for code in [-1012, -1013, -2000, 0, 1, i64::MIN, i64::MAX] {
        assert_eq!(
            verdict(TaskEnd::UrlError(code), None, false),
            Verdict::Error(ErrorCode::Io),
            "{code}"
        );
    }
    assert_eq!(
        verdict(TaskEnd::OtherError, None, false),
        Verdict::Error(ErrorCode::Io),
        "another domain"
    );
    assert_eq!(verdict(TaskEnd::Finished, None, false), Verdict::Reply);
}

#[test]
fn a_recorded_reason_decides_the_answer() {
    let reasons = [
        (Reason::TooLarge, Verdict::Error(ErrorCode::TooLarge)),
        (Reason::BadResponse, Verdict::Error(ErrorCode::Io)),
        (Reason::Failed, Verdict::Error(ErrorCode::Io)),
        (Reason::CancelledByRust, Verdict::Nothing),
        (Reason::Closed, Verdict::Nothing),
    ];
    for (reason, answer) in reasons {
        for end in [
            TaskEnd::UrlError(-999),
            TaskEnd::UrlError(-1005),
            TaskEnd::OtherError,
            TaskEnd::Finished,
        ] {
            for answered in [false, true] {
                assert_eq!(
                    verdict(end, Some(reason), answered),
                    answer,
                    "{reason:?} {end:?} {answered}"
                );
            }
        }
    }
}

#[test]
fn a_challenge_answer_takes_only_the_cancel_code() {
    assert_eq!(
        verdict(TaskEnd::UrlError(-999), None, true),
        Verdict::Reply,
        "the challenge was answered, then cancelled"
    );
    assert_eq!(verdict(TaskEnd::Finished, None, true), Verdict::Reply);
    for (code, answer) in URL_ERRORS.into_iter().filter(|(code, _)| *code != -999) {
        assert_eq!(
            verdict(TaskEnd::UrlError(code), None, true),
            Verdict::Error(answer),
            "{code}"
        );
    }
    assert_eq!(
        verdict(TaskEnd::OtherError, None, true),
        Verdict::Error(ErrorCode::Io)
    );
}
