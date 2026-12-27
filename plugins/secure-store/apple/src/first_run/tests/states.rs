//! The rule as a table: every step with every answer.

use std::io::ErrorKind;

use framebind_plugin_secure_store::platform::ErrorCode;

use crate::first_run::{Done, FileAnswer, Next, next};
use crate::items::Status;

/// What a file system can say other than "done", "no such file" and "it is there". A locked phone
/// and a sandbox say `PermissionDenied`.
const OTHER_KINDS: [ErrorKind; 27] = [
    ErrorKind::PermissionDenied,
    ErrorKind::ConnectionRefused,
    ErrorKind::ConnectionReset,
    ErrorKind::NotConnected,
    ErrorKind::BrokenPipe,
    ErrorKind::WouldBlock,
    ErrorKind::NotADirectory,
    ErrorKind::IsADirectory,
    ErrorKind::DirectoryNotEmpty,
    ErrorKind::ReadOnlyFilesystem,
    ErrorKind::StaleNetworkFileHandle,
    ErrorKind::InvalidInput,
    ErrorKind::InvalidData,
    ErrorKind::TimedOut,
    ErrorKind::WriteZero,
    ErrorKind::StorageFull,
    ErrorKind::QuotaExceeded,
    ErrorKind::FileTooLarge,
    ErrorKind::ResourceBusy,
    ErrorKind::ExecutableFileBusy,
    ErrorKind::Deadlock,
    ErrorKind::TooManyLinks,
    ErrorKind::InvalidFilename,
    ErrorKind::Interrupted,
    ErrorKind::Unsupported,
    ErrorKind::OutOfMemory,
    ErrorKind::Other,
];

const NOT_FOUND: FileAnswer = Err(ErrorKind::NotFound);
const IS_THERE: FileAnswer = Err(ErrorKind::AlreadyExists);
const STOP: Next = Next::Stop(ErrorCode::Io);

#[test]
fn each_answer_of_the_folder_has_its_next_step() {
    type Step = fn(FileAnswer) -> Done;
    // The step; after "done", "no such file" and "it is there".
    let table: [(Step, [Next; 3]); 4] = [
        (Done::MarkerOpened, [Next::KeepItems, Next::SeekNote, STOP]),
        (
            Done::FolderMade,
            [Next::MakePending, STOP, Next::MakePending],
        ),
        (Done::PendingMade, [Next::Erase, STOP, STOP]),
        (Done::Renamed, [Next::StartedEmpty, STOP, STOP]),
    ];
    for (step, expected) in table {
        for (answer, expected) in [Ok(()), NOT_FOUND, IS_THERE].into_iter().zip(expected) {
            assert_eq!(next(step(answer)), expected, "{:?}", step(answer));
        }
        for kind in OTHER_KINDS {
            assert_eq!(next(step(Err(kind))), STOP, "{:?}", step(Err(kind)));
        }
    }
}

#[test]
fn each_answer_of_the_keychain_has_its_next_step() {
    let table = [
        (Status::SUCCESS, Next::Rename),
        (Status::ITEM_NOT_FOUND, Next::Rename),
        (
            Status::MISSING_ENTITLEMENT,
            Next::Stop(ErrorCode::NotSigned),
        ),
        (
            Status::INTERACTION_NOT_ALLOWED,
            Next::Stop(ErrorCode::Locked),
        ),
        (Status::DISK_FULL, STOP),
        (Status::IO, STOP),
        (Status::DUPLICATE_ITEM, Next::Stop(ErrorCode::Unavailable)),
        (
            Status::INTERNAL_COMPONENT,
            Next::Stop(ErrorCode::Unavailable),
        ),
        (Status(-50), Next::Stop(ErrorCode::Unavailable)),
        (Status(7), Next::Stop(ErrorCode::Unavailable)),
    ];
    for (status, expected) in table {
        assert_eq!(next(Done::Erased(status)), expected, "{status:?}");
        // The look for the note stops at the same ones.
        let sought = match status {
            Status::SUCCESS => Next::KeepItems,
            Status::ITEM_NOT_FOUND => Next::MakeFolder,
            _ => expected,
        };
        assert_eq!(next(Done::NoteSought(status)), sought, "{status:?}");
    }
}

/// The two numbers behind the two kinds that the rule goes on after, and no other number.
#[test]
fn only_one_number_is_no_such_file() {
    use std::io::Error;

    const ENOENT: i32 = 2;
    const EEXIST: i32 = 17;
    for number in 1..=200 {
        let kind = Error::from_raw_os_error(number).kind();
        assert_eq!(kind == ErrorKind::NotFound, number == ENOENT, "{number}");
        assert_eq!(
            kind == ErrorKind::AlreadyExists,
            number == EEXIST,
            "{number}"
        );
    }
}
