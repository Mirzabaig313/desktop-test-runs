//! Who can change a file, read from its security descriptor: a file is mapped only when nobody
//! but the system and its administrators can.
//!
//! The descriptor is the self-relative form `GetKernelObjectSecurity` writes: one block of bytes,
//! whose parts are found by offsets. It is read here as bytes, with no pointer and no Windows
//! call, so every rule is tested on any machine. A descriptor that is cut short, or that holds an
//! entry of a kind not known here, is refused: the file is then read, not mapped.
//!
//! The layouts are those of `SECURITY_DESCRIPTOR_RELATIVE`, `ACL`, `ACE_HEADER`,
//! `ACCESS_ALLOWED_ACE` and `SID` in `winnt.h`.

/// `SE_DACL_PRESENT`: the descriptor says something about its access list.
const SE_DACL_PRESENT: u16 = 0x0004;
/// `SE_SELF_RELATIVE`: the parts are in the block, at their offsets.
const SE_SELF_RELATIVE: u16 = 0x8000;

/// `ACCESS_ALLOWED_ACE_TYPE` and `ACCESS_DENIED_ACE_TYPE`.
const ACCESS_ALLOWED: u8 = 0;
const ACCESS_DENIED: u8 = 1;
/// `INHERIT_ONLY_ACE`: the entry is for what is made inside the folder, not for the folder.
const INHERIT_ONLY: u8 = 0x08;

/// The rights that change nothing: `FILE_READ_DATA` (`FILE_LIST_DIRECTORY`), `FILE_READ_EA`,
/// `FILE_EXECUTE` (`FILE_TRAVERSE`), `FILE_READ_ATTRIBUTES`, `READ_CONTROL`, `SYNCHRONIZE`,
/// `GENERIC_EXECUTE` and `GENERIC_READ`. Every other right counts as a change, one this list does
/// not know among them.
const READ_ONLY_RIGHTS: u32 = 0x0000_0001
    | 0x0000_0008
    | 0x0000_0020
    | 0x0000_0080
    | 0x0002_0000
    | 0x0010_0000
    | 0x2000_0000
    | 0x8000_0000;

/// The length of a descriptor's header and the places of its offsets.
const CONTROL_AT: usize = 2;
const OWNER_AT: usize = 4;
const DACL_AT: usize = 16;

/// The length of an `ACL`'s header, and of an entry's before its mask.
const ACL_HEADER_BYTES: usize = 8;
const ACE_HEADER_BYTES: usize = 4;

/// The most parts (`SubAuthority`) a `SID` has.
const MAX_SUB_AUTHORITIES: usize = 15;

/// The authority of every account below (`SECURITY_NT_AUTHORITY`), big-endian.
const NT_AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 5];
/// The authorities of everyone (`SECURITY_WORLD_SID_AUTHORITY`), of the creator's entries
/// (`SECURITY_CREATOR_SID_AUTHORITY`) and of app containers (`SECURITY_APP_PACKAGE_AUTHORITY`).
const WORLD_AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 1];
const CREATOR_AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 3];
const PACKAGE_AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 15];

/// The accounts that may own or change a mapped file, by the parts of their `SID`: the system
/// (`S-1-5-18`), the administrators' group (`S-1-5-32-544`) and Windows' own installer
/// (`NT SERVICE\TrustedInstaller`), which owns the files Windows came with.
const ADMINISTRATORS: [&[u32]; 3] = [
    &[18],
    &[32, 544],
    &[
        80,
        956_008_885,
        3_418_522_649,
        1_831_038_044,
        1_853_292_631,
        2_271_478_464,
    ],
];

/// What kind of account an entry names, by fixed words: a log line or a test's message says whose
/// entry it is without the account's own number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AccountKind {
    /// `S-1-1-0`.
    Everyone,
    /// `S-1-3-0`, `CREATOR OWNER`.
    CreatorOwner,
    /// `S-1-3-4`, `OWNER RIGHTS`.
    OwnerRights,
    /// `S-1-5-11`.
    AuthenticatedUsers,
    /// `S-1-5-32-545`, the users' group.
    Users,
    /// `S-1-5-5-...`, the session of one sign-in.
    LogonSession,
    /// `S-1-5-21-...`: a person's account or a group of this machine or of a domain.
    MachineOrDomain,
    /// `S-1-5-80-...`, a service.
    Service,
    /// `S-1-15-...`, an app container or its capability.
    AppPackage,
    /// Any other account.
    Other,
}

/// Why a file is not left to administrators alone. It holds numbers and fixed words only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The descriptor is cut short, or an offset or a length in it leads outside it.
    Malformed,
    /// The owner, who can always change the access list, is none of [`ADMINISTRATORS`].
    Owner,
    /// There is no access list: everyone may do everything.
    NoAccessList,
    /// The entry at this place lets someone else change the file, with these rights.
    Writer {
        /// Its place in the list.
        entry: u16,
        /// Its access mask.
        rights: u32,
        /// Whose entry it is.
        account: AccountKind,
    },
    /// The entry at this place is of a kind this check does not know.
    UnknownEntry {
        /// Its place in the list.
        entry: u16,
        /// Its `AceType`.
        kind: u8,
    },
}

/// Whether only [`ADMINISTRATORS`] can change the object whose self-relative `descriptor` (with
/// its owner and its access list) this is.
///
/// # Errors
/// The first reason found against it.
pub(super) fn only_administrators_change(descriptor: &[u8]) -> Result<(), Refusal> {
    let control = u16_at(descriptor, CONTROL_AT)?;
    if control & SE_SELF_RELATIVE == 0 {
        return Err(Refusal::Malformed);
    }
    let owner = part(descriptor, OWNER_AT)?.ok_or(Refusal::Owner)?;
    if !is_administrator(owner)? {
        return Err(Refusal::Owner);
    }
    if control & SE_DACL_PRESENT == 0 {
        return Err(Refusal::NoAccessList);
    }
    let list = part(descriptor, DACL_AT)?.ok_or(Refusal::NoAccessList)?;
    check_entries(list)
}

/// The bytes from the part whose offset is at `at` to the block's end, or `None` for no such
/// part (an offset of 0).
fn part(descriptor: &[u8], at: usize) -> Result<Option<&[u8]>, Refusal> {
    let offset = usize::try_from(u32_at(descriptor, at)?).map_err(|_| Refusal::Malformed)?;
    if offset == 0 {
        return Ok(None);
    }
    descriptor.get(offset..).map(Some).ok_or(Refusal::Malformed)
}

/// Checks every entry of the access list that starts `list`.
fn check_entries(list: &[u8]) -> Result<(), Refusal> {
    let len = usize::from(u16_at(list, 2)?);
    let count = u16_at(list, 4)?;
    let mut rest = list.get(ACL_HEADER_BYTES..len).ok_or(Refusal::Malformed)?;
    for entry in 0..count {
        let len = usize::from(u16_at(rest, 2)?);
        // A length below the header would never reach the list's end.
        if len < ACE_HEADER_BYTES {
            return Err(Refusal::Malformed);
        }
        let (one, after) = rest.split_at_checked(len).ok_or(Refusal::Malformed)?;
        check_entry(one, entry)?;
        rest = after;
    }
    Ok(())
}

/// Checks the one entry `bytes`, at the place `entry` of the list. A denial takes rights away
/// only, so it is passed over.
fn check_entry(bytes: &[u8], entry: u16) -> Result<(), Refusal> {
    let (kind, flags) = (bytes[0], bytes[1]);
    if flags & INHERIT_ONLY != 0 || kind == ACCESS_DENIED {
        return Ok(());
    }
    if kind != ACCESS_ALLOWED {
        return Err(Refusal::UnknownEntry { entry, kind });
    }
    let rights = u32_at(bytes, ACE_HEADER_BYTES)?;
    let account = Sid::read(&bytes[ACE_HEADER_BYTES + 4..])?;
    if rights & !READ_ONLY_RIGHTS != 0 && !account.is_administrator() {
        let account = account.kind();
        return Err(Refusal::Writer {
            entry,
            rights,
            account,
        });
    }
    Ok(())
}

/// Whether the `SID` that starts `bytes` is one of [`ADMINISTRATORS`].
fn is_administrator(bytes: &[u8]) -> Result<bool, Refusal> {
    Ok(Sid::read(bytes)?.is_administrator())
}

/// A `SID` read from the bytes that start with it.
struct Sid<'a> {
    authority: &'a [u8],
    /// The parts, each 4 bytes, little-endian.
    parts: &'a [[u8; 4]],
}

impl<'a> Sid<'a> {
    fn read(bytes: &'a [u8]) -> Result<Sid<'a>, Refusal> {
        let header = bytes.first_chunk::<8>().ok_or(Refusal::Malformed)?;
        let (revision, count) = (header[0], usize::from(header[1]));
        if revision != 1 || count > MAX_SUB_AUTHORITIES {
            return Err(Refusal::Malformed);
        }
        let (parts, _) = bytes
            .get(8..8 + count * 4)
            .ok_or(Refusal::Malformed)?
            .as_chunks::<4>();
        let authority = &bytes[2..8];
        Ok(Sid { authority, parts })
    }

    /// The part at `at`, if there is one.
    fn part(&self, at: usize) -> Option<u32> {
        self.parts.get(at).map(|bytes| u32::from_le_bytes(*bytes))
    }

    /// Whether its authority is `authority` and its parts are `parts`.
    fn is(&self, authority: [u8; 6], parts: &[u32]) -> bool {
        self.authority == authority
            && self.parts.len() == parts.len()
            && parts
                .iter()
                .enumerate()
                .all(|(at, part)| self.part(at) == Some(*part))
    }

    fn is_administrator(&self) -> bool {
        ADMINISTRATORS
            .iter()
            .any(|parts| self.is(NT_AUTHORITY, parts))
    }

    fn kind(&self) -> AccountKind {
        let named: [([u8; 6], &[u32], AccountKind); 5] = [
            (WORLD_AUTHORITY, &[0], AccountKind::Everyone),
            (CREATOR_AUTHORITY, &[0], AccountKind::CreatorOwner),
            (CREATOR_AUTHORITY, &[4], AccountKind::OwnerRights),
            (NT_AUTHORITY, &[11], AccountKind::AuthenticatedUsers),
            (NT_AUTHORITY, &[32, 545], AccountKind::Users),
        ];
        if let Some((.., kind)) = named.iter().find(|(at, parts, _)| self.is(*at, parts)) {
            return *kind;
        }
        if self.authority == PACKAGE_AUTHORITY {
            return AccountKind::AppPackage;
        }
        if self.authority != NT_AUTHORITY {
            return AccountKind::Other;
        }
        match self.part(0) {
            Some(5) => AccountKind::LogonSession,
            Some(21) => AccountKind::MachineOrDomain,
            Some(80) => AccountKind::Service,
            _ => AccountKind::Other,
        }
    }
}

/// The little-endian number at `at`.
fn u16_at(bytes: &[u8], at: usize) -> Result<u16, Refusal> {
    let number = bytes.get(at..).and_then(|rest| rest.first_chunk());
    number
        .map(|bytes| u16::from_le_bytes(*bytes))
        .ok_or(Refusal::Malformed)
}

/// The little-endian number at `at`.
fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Refusal> {
    let number = bytes.get(at..).and_then(|rest| rest.first_chunk());
    number
        .map(|bytes| u32::from_le_bytes(*bytes))
        .ok_or(Refusal::Malformed)
}
