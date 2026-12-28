//! The marker's folder on the disk. It asks for no time and no size of a file: `stat` is on Apple's
//! list of calls that an app has to give a reason for.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;

use super::{FileAnswer, Folder};

/// It is there from the first call of an install on.
const MARKER: &str = "secure-store-installed";
/// It is there while a new install erases what an old one left.
const PENDING: &str = "secure-store-pending";

/// What both hold, so that no backup leaves an empty file out. Nothing reads it.
const CONTENT: &[u8] = b"secure store\n";

/// `ENOTTY`: a file system that does not know `F_FULLFSYNC` can say this
/// (`usr/include/sys/errno.h`).
const ENOTTY: i32 = 25;

/// The folder at the path that a function gives. No path is an error of every step, and never "no
/// such file".
pub(crate) struct MarkerFolder<P> {
    path: P,
}

impl<P: Fn() -> Option<PathBuf>> MarkerFolder<P> {
    pub(crate) fn new(path: P) -> MarkerFolder<P> {
        MarkerFolder { path }
    }

    /// Runs `step` with the folder's path.
    fn with_path(&self, step: impl FnOnce(PathBuf) -> io::Result<()>) -> FileAnswer {
        // A relative path is one of another folder.
        let path = (self.path)().filter(|path| path.is_absolute());
        let path = path.ok_or(ErrorKind::Other)?;
        step(path).map_err(|error| error.kind())
    }
}

impl<P: Fn() -> Option<PathBuf> + Send + Sync + 'static> Folder for MarkerFolder<P> {
    fn open_marker(&self) -> FileAnswer {
        self.with_path(|path| File::open(path.join(MARKER)).map(drop))
    }

    fn make_folder(&self) -> FileAnswer {
        #[cfg(target_vendor = "apple")]
        use super::make_one::make_one_folder;
        #[cfg(not(target_vendor = "apple"))]
        use fs::create_dir as make_one_folder;

        self.with_path(|path| make_one_folder(&path))
    }

    fn make_pending(&self) -> FileAnswer {
        self.with_path(|path| {
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(true);
            options.open(path.join(PENDING))?.write_all(CONTENT)
        })
    }

    fn rename_pending_to_marker(&self) -> FileAnswer {
        self.with_path(|path| fs::rename(path.join(PENDING), path.join(MARKER)))
    }

    fn sync_marker(&self) -> FileAnswer {
        self.with_path(|path| sync(&File::open(path.join(MARKER))?))
    }

    fn sync_folder(&self) -> FileAnswer {
        self.with_path(|path| sync(&File::open(path)?))
    }

    fn sync_parent(&self) -> FileAnswer {
        self.with_path(|path| {
            let parent = path.parent().ok_or(ErrorKind::Other)?;
            sync(&File::open(parent)?)
        })
    }
}

/// Puts the file or the folder on the disk (`F_FULLFSYNC` on Apple systems). A file system that
/// cannot is `Unsupported`, however it says so.
fn sync(file: &File) -> io::Result<()> {
    file.sync_all().map_err(|error| {
        let cannot = matches!(
            error.kind(),
            ErrorKind::InvalidInput | ErrorKind::Unsupported
        ) || error.raw_os_error() == Some(ENOTTY);
        if cannot {
            ErrorKind::Unsupported.into()
        } else {
            error
        }
    })
}

/// The app's Application Support folder, which goes with the app and is in the phone's backup.
#[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
pub(crate) fn application_support() -> Option<PathBuf> {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::{
        NSSearchPathDirectory, NSSearchPathDomainMask, NSSearchPathForDirectoriesInDomains,
    };

    autoreleasepool(|_| {
        let paths = NSSearchPathForDirectoriesInDomains(
            NSSearchPathDirectory::ApplicationSupportDirectory,
            NSSearchPathDomainMask::UserDomainMask,
            true,
        );
        paths.firstObject().map(|path| path.to_string().into())
    })
}
