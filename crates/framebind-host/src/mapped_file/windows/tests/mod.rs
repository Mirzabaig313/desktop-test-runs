//! Who can change a file, over descriptors built here byte by byte, and on Windows the mapping
//! of real files (`view`).

use super::security::{AccountKind, Refusal, only_administrators_change};

#[cfg(target_os = "windows")]
mod view;

/// Accounts by the parts of their `SID` after `S-1-5`.
const SYSTEM: &[u32] = &[18];
const ADMINISTRATORS: &[u32] = &[32, 544];
const USERS: &[u32] = &[32, 545];
const INSTALLER: &[u32] = &[
    80,
    956_008_885,
    3_418_522_649,
    1_831_038_044,
    1_853_292_631,
    2_271_478_464,
];
/// A person's account.
const PERSON: &[u32] = &[21, 1, 2, 3, 1001];

/// `FILE_ALL_ACCESS`, and reading with running.
const ALL: u32 = 0x001F_01FF;
const READ: u32 = 0x0012_00A9;

const ALLOW: u8 = 0;
const DENY: u8 = 1;
const INHERIT_ONLY: u8 = 0x0B;

/// `SE_SELF_RELATIVE | SE_DACL_PRESENT`.
const CONTROL: u16 = 0x8004;

/// One entry of an access list: its kind, flags, rights and account.
type Entry<'a> = (u8, u8, u32, &'a [u32]);

fn sid(authority: u8, parts: &[u32]) -> Vec<u8> {
    let mut bytes = vec![1, parts.len() as u8, 0, 0, 0, 0, 0, authority];
    bytes.extend(parts.iter().flat_map(|part| part.to_le_bytes()));
    bytes
}

fn list(entries: &[Entry<'_>]) -> Vec<u8> {
    let entries: Vec<_> = entries
        .iter()
        .map(|&(kind, flags, rights, account)| (kind, flags, rights, 5, account))
        .collect();
    list_of(&entries)
}

/// [`list`] with each account's authority given: `(kind, flags, rights, authority, parts)`.
fn list_of(entries: &[(u8, u8, u32, u8, &[u32])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, flags, rights, authority, account) in entries {
        let account = sid(*authority, account);
        body.extend([*kind, *flags]);
        body.extend((8 + account.len() as u16).to_le_bytes());
        body.extend(rights.to_le_bytes());
        body.extend(account);
    }
    let mut bytes = vec![2, 0];
    bytes.extend((8 + body.len() as u16).to_le_bytes());
    bytes.extend((entries.len() as u16).to_le_bytes());
    bytes.extend([0, 0]);
    bytes.extend(body);
    bytes
}

/// A self-relative descriptor with this owner and access list, either of them left out with an
/// offset of 0.
fn descriptor(control: u16, owner: Option<Vec<u8>>, list: Option<Vec<u8>>) -> Vec<u8> {
    let owner_at = owner.as_ref().map_or(0, |_| 20);
    let after_owner = 20 + owner.as_ref().map_or(0, Vec::len);
    let list_at = list.as_ref().map_or(0, |_| after_owner);
    let mut bytes = vec![1, 0];
    bytes.extend(control.to_le_bytes());
    for offset in [owner_at, 0, 0, list_at as u32] {
        bytes.extend(offset.to_le_bytes());
    }
    bytes.extend(owner.unwrap_or_default());
    bytes.extend(list.unwrap_or_default());
    bytes
}

fn judged(owner: &[u32], entries: &[Entry<'_>]) -> Result<(), Refusal> {
    let bytes = descriptor(CONTROL, Some(sid(5, owner)), Some(list(entries)));
    only_administrators_change(&bytes)
}

#[test]
fn a_font_windows_came_with_passes() {
    let entries = [
        (ALLOW, 0, ALL, INSTALLER),
        (ALLOW, 0, READ, ADMINISTRATORS),
        (ALLOW, 0, READ, SYSTEM),
        (ALLOW, 0, READ, USERS),
    ];
    assert_eq!(judged(INSTALLER, &entries), Ok(()));
}

#[test]
fn a_font_an_administrator_added_passes() {
    let entries = [
        (ALLOW, 0x10, ALL, SYSTEM),
        (ALLOW, 0x10, ALL, ADMINISTRATORS),
        (ALLOW, 0x10, READ, USERS),
    ];
    assert_eq!(judged(ADMINISTRATORS, &entries), Ok(()));
    assert_eq!(judged(SYSTEM, &entries), Ok(()));
}

#[test]
fn a_persons_own_file_is_refused() {
    let entries = [(ALLOW, 0, READ, USERS)];
    assert_eq!(judged(PERSON, &entries), Err(Refusal::Owner));
}

#[test]
fn each_right_to_change_is_refused() {
    // Write data, append, write extended attributes, delete a child, write attributes, delete,
    // change the access list, take the ownership, generic write, generic all, and a right that
    // has no name.
    let changes = [
        0x2,
        0x4,
        0x10,
        0x40,
        0x100,
        0x1_0000,
        0x4_0000,
        0x8_0000,
        0x4000_0000,
        0x1000_0000,
        0x200,
    ];
    for right in changes {
        let entries = [(ALLOW, 0, READ, USERS), (ALLOW, 0, READ | right, PERSON)];
        let refused = Refusal::Writer {
            entry: 1,
            rights: READ | right,
            account: AccountKind::MachineOrDomain,
        };
        assert_eq!(judged(INSTALLER, &entries), Err(refused), "{right:#x}");
    }
}

#[test]
fn generic_reading_changes_nothing() {
    let entries = [(ALLOW, 0, 0xA000_0000, USERS)];
    assert_eq!(judged(INSTALLER, &entries), Ok(()));
}

#[test]
fn a_denial_before_a_writer_changes_nothing() {
    let entries = [(DENY, 0, ALL, PERSON), (ALLOW, 0, ALL, PERSON)];
    let refused = Refusal::Writer {
        entry: 1,
        rights: ALL,
        account: AccountKind::MachineOrDomain,
    };
    assert_eq!(judged(SYSTEM, &entries), Err(refused));
}

#[test]
fn a_writer_is_named_by_its_kind_only() {
    for (authority, parts, kind) in [
        (1, &[0][..], AccountKind::Everyone),
        (3, &[0], AccountKind::CreatorOwner),
        (3, &[4], AccountKind::OwnerRights),
        (5, &[11], AccountKind::AuthenticatedUsers),
        (5, USERS, AccountKind::Users),
        (5, &[5, 0, 371_234], AccountKind::LogonSession),
        (5, PERSON, AccountKind::MachineOrDomain),
        (5, &[80, 1, 2, 3, 4, 5], AccountKind::Service),
        (15, &[2, 1, 2, 3, 4, 5, 6, 7], AccountKind::AppPackage),
        (5, &[32, 546], AccountKind::Other),
        (16, &[12_288], AccountKind::Other),
    ] {
        let entries = [(ALLOW, 0, ALL, authority, parts)];
        let bytes = descriptor(CONTROL, Some(sid(5, SYSTEM)), Some(list_of(&entries)));
        let judged = only_administrators_change(&bytes);
        let refused = Refusal::Writer {
            entry: 0,
            rights: ALL,
            account: kind,
        };
        assert_eq!(judged, Err(refused), "{kind:?}");
        let printed = format!("{judged:?}");
        assert!(!printed.contains("371234") && !printed.contains("1001"));
    }
}

#[test]
fn an_entry_for_children_only_is_passed_over() {
    // `CREATOR OWNER` on the fonts folder: whoever makes a file there owns that file.
    let entries = [(ALLOW, INHERIT_ONLY, ALL, PERSON)];
    assert_eq!(judged(INSTALLER, &entries), Ok(()));
}

#[test]
fn an_unknown_kind_of_entry_is_refused() {
    // A conditional permission (`ACCESS_ALLOWED_CALLBACK_ACE_TYPE`).
    let entries = [(9, 0, READ, USERS)];
    let refused = Refusal::UnknownEntry { entry: 0, kind: 9 };
    assert_eq!(judged(INSTALLER, &entries), Err(refused));
}

#[test]
fn an_account_of_another_authority_is_refused() {
    // `S-1-1-18` has the system's number under another authority.
    let bytes = descriptor(CONTROL, Some(sid(1, SYSTEM)), Some(list(&[])));
    assert_eq!(only_administrators_change(&bytes), Err(Refusal::Owner));
    for longer in [&[18, 0][..], &[32], &[32, 544, 0]] {
        assert_eq!(judged(longer, &[]), Err(Refusal::Owner), "{longer:?}");
    }
}

#[test]
fn no_access_list_lets_everyone_write() {
    let owner = || Some(sid(5, SYSTEM));
    for (case, control, entries) in [
        ("not present", 0x8000, Some(list(&[]))),
        ("a null list", CONTROL, None),
    ] {
        let bytes = descriptor(control, owner(), entries);
        let judged = only_administrators_change(&bytes);
        assert_eq!(judged, Err(Refusal::NoAccessList), "{case}");
    }
    // A list with no entry lets nobody in.
    assert_eq!(judged(SYSTEM, &[]), Ok(()));
}

#[test]
fn a_descriptor_with_no_owner_is_refused() {
    let bytes = descriptor(CONTROL, None, Some(list(&[])));
    assert_eq!(only_administrators_change(&bytes), Err(Refusal::Owner));
}

#[test]
fn a_descriptor_cut_anywhere_is_refused() {
    let entries = [(ALLOW, 0, READ, USERS), (ALLOW, 0, ALL, SYSTEM)];
    let whole = descriptor(CONTROL, Some(sid(5, SYSTEM)), Some(list(&entries)));
    assert_eq!(only_administrators_change(&whole), Ok(()));
    for len in 0..whole.len() {
        let judged = only_administrators_change(&whole[..len]);
        assert_eq!(judged, Err(Refusal::Malformed), "{len} bytes");
    }
}

#[test]
fn numbers_that_lead_outside_are_refused() {
    let entries = [(ALLOW, 0, READ, USERS)];
    let whole = descriptor(CONTROL, Some(sid(5, SYSTEM)), Some(list(&entries)));
    let list_at = 20 + sid(5, SYSTEM).len();
    for (case, at, bytes) in [
        ("owner offset", 4, &[0xFF, 0xFF, 0xFF, 0xFF][..]),
        ("list offset", 16, &[0xFF, 0xFF, 0xFF, 0xFF]),
        ("not self-relative", 2, &[0x04, 0x00]),
        ("owner revision", 20, &[2]),
        ("owner parts", 21, &[16]),
        ("list length", list_at + 2, &[0xFF, 0xFF]),
        ("list shorter than its header", list_at + 2, &[4, 0]),
        ("entry count", list_at + 4, &[2, 0]),
        ("entry length 0", list_at + 10, &[0, 0]),
        ("entry length past the list", list_at + 10, &[0xFF, 0]),
    ] {
        let mut bad = whole.clone();
        bad[at..at + bytes.len()].copy_from_slice(bytes);
        let judged = only_administrators_change(&bad);
        assert_eq!(judged, Err(Refusal::Malformed), "{case}");
    }
}
