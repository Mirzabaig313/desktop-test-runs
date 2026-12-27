//! Every option WinHTTP is given, as data, each on the handle its page names (Microsoft's "Option
//! flags"). Each is marked as one that protects, whose refusal by the system stops the call, or as
//! one that only improves something, whose refusal does not ([`Role`]).
//!
//! None is `WINHTTP_OPTION_SECURITY_FLAGS`, whose flags turn certificate checks off: WinHTTP checks
//! the certificate and its name by default and ends the request when a check fails.

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};

use crate::engine::MAX_RESPONSE_HEADER_BYTES;

/// The options' numbers, `WINHTTP_OPTION_*` of `winhttp.h`.
pub(crate) mod option {
    pub(crate) const RECEIVE_RESPONSE_TIMEOUT: u32 = 7;
    pub(crate) const CLIENT_CERT_CONTEXT: u32 = 47;
    pub(crate) const DISABLE_FEATURE: u32 = 63;
    pub(crate) const AUTOLOGON_POLICY: u32 = 77;
    pub(crate) const SECURE_PROTOCOLS: u32 = 84;
    pub(crate) const REDIRECT_POLICY: u32 = 88;
    pub(crate) const MAX_RESPONSE_HEADER_SIZE: u32 = 91;
    pub(crate) const DECOMPRESSION: u32 = 118;
    pub(crate) const ENABLE_HTTP_PROTOCOL: u32 = 133;
    pub(crate) const IPV6_FAST_FALLBACK: u32 = 140;
    pub(crate) const DISABLE_SECURE_PROTOCOL_FALLBACK: u32 = 144;
    pub(crate) const TLS_PROTOCOL_INSECURE_FALLBACK: u32 = 158;
    pub(crate) const FAILED_CONNECTION_RETRIES: u32 = 162;
    pub(crate) const MATCH_CONNECTION_GUID: u32 = 179;
    pub(crate) const DISABLE_GLOBAL_POOLING: u32 = 195;
}

/// `WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2`.
pub(crate) const TLS_1_2: u32 = 0x800;
/// `WINHTTP_DISABLE_COOKIES`.
pub(crate) const NO_COOKIES: u32 = 0x1;
/// `WINHTTP_DISABLE_REDIRECTS`.
pub(crate) const NO_REDIRECTS: u32 = 0x2;
/// `WINHTTP_DISABLE_AUTHENTICATION`.
pub(crate) const NO_AUTHENTICATION: u32 = 0x4;
/// `WINHTTP_DISABLE_KEEP_ALIVE`.
pub(crate) const NO_KEEP_ALIVE: u32 = 0x8;
/// `WINHTTP_OPTION_REDIRECT_POLICY_NEVER`.
pub(crate) const REDIRECT_NEVER: u32 = 0;
/// `WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH`: the user's Windows credentials are not used.
pub(crate) const AUTOLOGON_HIGH: u32 = 2;
/// `WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE`.
pub(crate) const GZIP_AND_DEFLATE: u32 = 0x3;
/// `ENABLE_HTTP_PROTOCOL` with no flag: HTTP/1.1, never HTTP/2 or HTTP/3.
const HTTP_1_1: u32 = 0;
/// `WINHTTP_MATCH_CONNECTION_GUID_FLAG_REQUIRE_MARKED_CONNECTION`: "if no matching marked
/// connection is found, then a new connection is created" (the structure's page).
pub(crate) const REQUIRE_MARK: u64 = 1;
/// The first half of every mark, so none is a GUID that means something else.
const MARK_PREFIX: u64 = 0x4672_616D_6542_696E;
const TRUE: u32 = 1;
const FALSE: u32 = 0;

/// The bytes of an option: none, one `DWORD` or two, kept aligned as WinHTTP reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Value {
    /// A null pointer: for `CLIENT_CERT_CONTEXT`, `WINHTTP_NO_CLIENT_CERT_CONTEXT`.
    Nothing,
    /// A `DWORD` or a `BOOL`.
    One([u32; 1]),
    /// `WINHTTP_FAILED_CONNECTION_RETRIES`: the most retries, and when.
    Two([u32; 2]),
    /// `WINHTTP_MATCH_CONNECTION_GUID`: the 16 bytes of its GUID, and its flags.
    Mark([u64; 3]),
}

/// What the system's refusal of an option means for the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// The call is refused, with nothing sent: without the option the request could reach another
    /// server, tell more than it may, go out twice or come back as something it is not.
    Protects,
    /// The call goes on, whatever the error: the option makes something better that the half does
    /// not depend on.
    Improves,
}

/// One option of a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Setting {
    pub(crate) option: u32,
    pub(crate) value: Value,
    pub(crate) role: Role,
}

const fn protects(option: u32, value: u32) -> Setting {
    Setting {
        option,
        value: Value::One([value]),
        role: Role::Protects,
    }
}

const fn improves(option: u32, value: Value) -> Setting {
    Setting {
        option,
        value,
        role: Role::Improves,
    }
}

/// The TLS versions of a session that WinHTTP does not bound itself. 1.2 alone: a Windows that does
/// not know `WINHTTP_FLAG_SECURE_DEFAULTS` is an older one, and "enabling TLS 1.3 on earlier
/// versions of Windows is not a safe system configuration" (Microsoft's page of the Schannel
/// protocols, which names Windows 11 and Server 2022 as the first).
const TLS_BOUND: [Setting; 3] = [
    protects(option::SECURE_PROTOCOLS, TLS_1_2),
    // With one version allowed there is no lower one to fall back to; these say it once more.
    improves(option::DISABLE_SECURE_PROTOCOL_FALLBACK, Value::One([TRUE])),
    improves(option::TLS_PROTOCOL_INSECURE_FALLBACK, Value::One([FALSE])),
];

/// The options of every session.
const SESSION: [Setting; 2] = [
    // WinHTTP sends nothing again by itself: not on a dead kept connection, not after a 408. A
    // Windows that refuses this (Server 2019 does) can: it never has a write's body to send again,
    // but a write with no body it has whole. The half closes that in WinHTTP's report of it
    // (`Progress::send_once`).
    improves(option::FAILED_CONNECTION_RETRIES, Value::Two([0, 0])),
    // A first IPv6 address that does not answer costs 300 ms, not its whole bound.
    improves(option::IPV6_FAST_FALLBACK, Value::One([TRUE])),
];

/// Sets a new session's options with `set`, which answers a Win32 error. `is_bounded` says that
/// WinHTTP itself allows no TLS before 1.2 in the session (`WINHTTP_FLAG_SECURE_DEFAULTS`).
/// Whether the session has a pool of connections of its own: without one, WinHTTP can hand a
/// request a connection that another session of the process left open.
///
/// # Errors
///
/// [`ErrorCode::Io`] when an option that protects is refused: the session is not used then.
pub(crate) fn set_session(
    is_bounded: bool,
    mut set: impl FnMut(&Setting) -> Result<(), u32>,
) -> Result<bool, ErrorCode> {
    if !is_bounded {
        set_all(&TLS_BOUND, &mut set)?;
    }
    set_all(&SESSION, &mut set)?;
    // Without it a write is kept off a kept connection in another way, or none is kept
    // (`kept_apart`).
    let own_pool = improves(option::DISABLE_GLOBAL_POOLING, Value::One([TRUE]));
    Ok(set(&own_pool).is_ok())
}

/// Sets each of `table` with `set`, which answers a Win32 error.
///
/// # Errors
///
/// [`ErrorCode::Io`] at the first option that protects and is refused. The caller sends nothing
/// then.
pub(crate) fn set_all(
    table: &[Setting],
    mut set: impl FnMut(&Setting) -> Result<(), u32>,
) -> Result<(), ErrorCode> {
    for setting in table {
        if set(setting).is_err() && setting.role == Role::Protects {
            return Err(ErrorCode::Io);
        }
    }
    Ok(())
}

/// The options of the request of `task`, set after the request handle is made and before it is
/// sent. `keeps_connection` says whether its connection stays open for a later request. `mark` is a
/// number no other request of the process has, where WinHTTP knows marks: with it, a request whose
/// connection is not kept takes none that is.
pub(crate) fn request_settings(
    task: &TaskSpec,
    keeps_connection: bool,
    mark: Option<u64>,
) -> Vec<Setting> {
    let keep_alive = if keeps_connection { 0 } else { NO_KEEP_ALIVE };
    let off = NO_COOKIES | NO_REDIRECTS | NO_AUTHENTICATION | keep_alive;
    let header_cap = u32::try_from(MAX_RESPONSE_HEADER_BYTES).unwrap_or(u32::MAX);
    let mut table = vec![
        protects(option::DISABLE_FEATURE, off),
        protects(option::REDIRECT_POLICY, REDIRECT_NEVER),
        protects(option::AUTOLOGON_POLICY, AUTOLOGON_HIGH),
        // Never a certificate of the user's, asked for or not.
        Setting {
            option: option::CLIENT_CERT_CONTEXT,
            value: Value::Nothing,
            role: Role::Protects,
        },
        // Over HTTP/2 a server can refuse a request and be sent it again.
        protects(option::ENABLE_HTTP_PROTOCOL, HTTP_1_1),
        protects(option::MAX_RESPONSE_HEADER_SIZE, header_cap),
        // Its default of 90 s is under the longest deadline.
        improves(
            option::RECEIVE_RESPONSE_TIMEOUT,
            Value::One([task.deadline_ms]),
        ),
    ];
    if let Some(mark) = mark.filter(|_| !keeps_connection) {
        table.push(new_connection(mark));
    }
    if decodes(task) {
        // Refused, a body the app cannot read could pass for the answer.
        table.push(protects(option::DECOMPRESSION, GZIP_AND_DEFLATE));
    }
    table
}

/// Puts a request on a connection that carries `mark`. The half marks no connection, so there is
/// none, and WinHTTP makes a new one, whatever its pool holds.
pub(crate) const fn new_connection(mark: u64) -> Setting {
    Setting {
        option: option::MATCH_CONNECTION_GUID,
        value: Value::Mark([MARK_PREFIX, mark, REQUIRE_MARK]),
        role: Role::Protects,
    }
}

/// Whether WinHTTP undoes the body's encoding: only for a request that names none, since it puts
/// its own `Accept-Encoding` in place of the request's.
pub(crate) fn decodes(task: &TaskSpec) -> bool {
    !task
        .headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("Accept-Encoding"))
}

/// What this Windows can do to give a write a connection no request used before.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Connections {
    /// The half's two sessions have pools of their own.
    pub(crate) has_own_pools: bool,
    /// A request can ask for a connection by its mark ([`new_connection`]).
    pub(crate) has_marks: bool,
    /// The number of this Windows' build, 0 when it is not known.
    pub(crate) build: u32,
}

/// The oldest Windows build on which a write was measured to take no connection of another session:
/// Windows 10 2004's. Before it sessions share their connections: on 17763 (Windows 10 1809 and
/// Windows Server 2019) and 18363 (Windows 10 1909) each of 104 writes after another session's read
/// was on that read's connection. On 19041, 19042 and 20348 (Windows Server 2022) none was. The
/// build is asked and not an option, since none is known to come with the change.
pub(crate) const FIRST_MEASURED_BUILD: u32 = 19_041;

/// What keeps a write off a connection that a `GET` left open. The writes have a session of their
/// own on every Windows, none of whose requests leaves a connection open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Apart {
    /// One of the two options, whose pages say so. A write's reports are not looked at: two of them
    /// are deprecated, and a Windows that stopped giving them would fail every write.
    ByOption,
    /// The two sessions alone. Microsoft's "About WinHTTP" page says that WinHTTP shares anonymous
    /// connections "across sessions"; from [`FIRST_MEASURED_BUILD`] on it did not: none of 200
    /// writes beside four readers was on a kept connection. A page that says otherwise is no ground for a
    /// promise, so each write's reports are looked at too ([`looks_for_a_new_connection`]).
    BySession,
    /// Nothing: the half keeps no connection, and one that another user of WinHTTP in the process
    /// left open can be given to a write. The same look finds that.
    Nothing,
}

/// What keeps a write off a kept connection on a Windows with these `ways`.
pub(crate) fn kept_apart(ways: Connections) -> Apart {
    if ways.has_own_pools || ways.has_marks {
        Apart::ByOption
    } else if ways.build >= FIRST_MEASURED_BUILD {
        Apart::BySession
    } else {
        Apart::Nothing
    }
}

/// Whether the connection of `task` stays open for a later request: a `GET`'s only, and only
/// where something keeps a write off it. So WinHTTP never finds a dead kept connection under a
/// write, and never sends it again for that.
pub(crate) fn keeps_connection(task: &TaskSpec, ways: Connections) -> bool {
    is_get(task) && kept_apart(ways) != Apart::Nothing
}

/// The Windows builds under [`FIRST_MEASURED_BUILD`] whose WinHTTP is known to report each new
/// connection: Windows 10 1809, which is Windows Server 2019 too, and Windows 10 1903 and 1909.
///
/// 17763 and 18363 were measured. 1903 and 1909 "share a common core operating system with an
/// identical set of system files" (Microsoft's KB4517245). So do Windows 10 2004 to 22H2, builds
/// 19041 to 19045 (KB5015684), of which 19041 and 19042 were measured.
pub(crate) const REPORTING_BUILDS: [u32; 3] = [17_763, 18_362, 18_363];

/// Whether `task` is given up unless WinHTTP reports a new connection for it before it goes out: a
/// write that no option keeps off a kept connection
/// ([`Progress::needs_a_new_connection`](super::progress::Progress::needs_a_new_connection)).
///
/// Only on a build whose reports are known: Microsoft calls them deprecated, and on one that gave
/// none every write would fail. That is every released Windows from 10 1809 on; a build between, or
/// one that Windows does not name, goes without the look.
pub(crate) fn looks_for_a_new_connection(task: &TaskSpec, ways: Connections) -> bool {
    let has_reports = ways.build >= FIRST_MEASURED_BUILD || REPORTING_BUILDS.contains(&ways.build);
    !is_get(task) && has_reports && kept_apart(ways) != Apart::ByOption
}

/// Whether `task` is a `GET`, the one method that can be sent twice with no harm.
pub(crate) fn is_get(task: &TaskSpec) -> bool {
    task.method == c"GET"
}

/// How many addresses that do not answer the connect bound has room for: WinHTTP gives each address
/// of a server a bound of its own, so with the whole bound for the first, a second would never be
/// tried. Two, for the common case of a server with an IPv6 and an IPv4 address.
const ADDRESSES_IN_THE_CONNECT_BOUND: u32 = 2;

/// The four arguments of `WinHttpSetTimeouts`, in ms: the name lookup, the connect to one address,
/// the send and the receive. They improve only: the half keeps its own bounds over the whole
/// connect and the whole request (`progress`). None is 0, which would mean no bound.
pub(crate) fn timeouts(task: &TaskSpec) -> [i32; 4] {
    let ms = |ms: u32| i32::try_from(ms.max(1)).unwrap_or(i32::MAX);
    let (connect, deadline) = (task.connect_timeout_ms, ms(task.deadline_ms));
    let address = connect / ADDRESSES_IN_THE_CONNECT_BOUND;
    [ms(connect), ms(address), deadline, deadline]
}
