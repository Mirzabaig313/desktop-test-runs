use std::process::Command;
use std::sync::mpsc;

use super::super::tests::{Scratch, read, write_file};
use super::*;
use crate::testing::WAIT;

/// The size from `fstat` and from a seek, which iOS uses.
fn both_sizes(path: &Path) -> [Result<u64, ImageError>; 2] {
    let mut file = open_without_waiting(path).expect("opened");
    let by_metadata = size_by_metadata(&file, &NO_KERNEL_DEVICES);
    let by_seek = size_by_seek(&mut file);
    [by_metadata, by_seek]
}

#[test]
fn both_ways_read_a_files_size() {
    let scratch = Scratch::new("sizes");
    let path = scratch.path("picture");
    write_file(&path, b"encoded picture");
    assert_eq!(both_sizes(&path), [Ok(15), Ok(15)]);
}

#[test]
fn a_folder_has_no_size() {
    let scratch = Scratch::new("folder-size");
    assert_eq!(
        size_by_metadata(&File::open(&scratch.0).expect("opened"), &NO_KERNEL_DEVICES),
        Err(ImageError::Io)
    );
}

#[test]
fn a_drive_path_is_refused_here() {
    for path in [r"C:\x.png", "C:/x.png", r"C:\..\x.png"] {
        assert!(is_refused_path(path), "{path}");
        assert_eq!(read(Path::new(path), 1024), Err(ImageError::Io), "{path}");
    }
}

#[test]
fn the_file_reader_refuses_a_fifo_without_blocking() {
    let scratch = Scratch::new("fifo");
    let path = scratch.path("pipe");
    let made = Command::new("mkfifo")
        .arg(&path)
        .status()
        .expect("mkfifo runs");
    assert!(made.success(), "mkfifo made the pipe");
    let (tx, rx) = mpsc::channel();
    let fifo = path.clone();
    std::thread::spawn(move || {
        let _ = tx.send((read(&fifo, 1024), both_sizes(&fifo)));
    });
    let (result, sizes) = rx.recv_timeout(WAIT).expect("the reader did not block");
    assert_eq!(result, Err(ImageError::Io));
    assert_eq!(sizes, [Err(ImageError::Io), Err(ImageError::Io)]);
}

#[test]
fn the_file_reader_refuses_a_device() {
    for device in ["/dev/null", "/dev/zero"] {
        let path = Path::new(device);
        assert_eq!(read(path, 1024), Err(ImageError::Io), "{device}");
        let [by_metadata, by_seek] = both_sizes(path);
        assert_eq!(by_metadata, Err(ImageError::Io), "{device} to fstat");
        assert_eq!(by_seek, Ok(0), "{device} to the seek: refused as empty");
    }
}

#[test]
fn the_file_reader_refuses_proc() {
    for path in [
        "/proc",
        "/proc/self/status",
        "/proc/self/mem",
        "//proc/./self/maps",
        "/sys",
        "/sys/kernel/notes",
    ] {
        assert_eq!(read(Path::new(path), 1024), Err(ImageError::Io), "{path}");
    }
    // The path check alone. Where `/proc` exists its files are also refused by their size.
    for path in [
        "/proc",
        "/proc/self/status",
        "//proc/./self/maps",
        "/sys",
        "/sys/kernel/notes",
        "/data/../proc/self/maps",
        "/x/../sys/kernel/notes",
        "/data/user/0/app/../files/photo.jpg",
    ] {
        assert!(is_refused_path(path), "{path}");
    }
    for path in [
        "/procfs/x",
        "/data/proc/x",
        "/data/sys/photo.jpg",
        "/data/.../x",
    ] {
        assert!(!is_refused_path(path), "{path}");
    }
}

#[test]
fn a_parent_component_is_refused() {
    let scratch = Scratch::new("parent");
    std::fs::create_dir_all(scratch.path("sub")).expect("a sub-folder");
    write_file(&scratch.path("picture"), b"encoded picture");
    assert!(
        read(&scratch.path("picture"), 1024).is_ok(),
        "the plain path reads"
    );
    let climbing = scratch.0.join("sub").join("..").join("picture");
    assert_eq!(read(&climbing, 1024), Err(ImageError::Io));
}

#[cfg(not(target_os = "ios"))]
fn device_of(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).expect("metadata").dev()
}

/// The scratch folder's device stands in for `/proc`, which a Mac does not have.
#[cfg(not(target_os = "ios"))]
#[test]
fn a_file_on_a_kernel_device_is_refused() {
    use framebind_core::image::{FilePath, FileReader};
    use framebind_core::plugin::CancelToken;

    use super::super::HostFiles;

    let scratch = Scratch::new("kernel-device");
    let target = scratch.path("status");
    write_file(&target, b"kernel numbers");
    let link = scratch.path("link");
    std::os::unix::fs::symlink(&target, &link).expect("a symbolic link");
    let file_path = |path: &Path| FilePath::new(path.to_str().expect("UTF-8")).expect("valid");
    let cancel = CancelToken::new();
    for kernel in [
        [Some(device_of(&scratch.0)), None],
        [None, Some(device_of(&scratch.0))],
    ] {
        let reader = HostFiles {
            opener: Opener {
                kernel_devices: kernel,
            },
        };
        for path in [&target, &link] {
            assert_eq!(
                reader.read(&file_path(path), 1024, &cancel),
                Err(ImageError::Io),
                "{kernel:?}"
            );
        }
    }
    assert!(
        HostFiles::new()
            .read(&file_path(&link), 1024, &cancel)
            .is_ok(),
        "the same link reads where its device is no kernel folder's"
    );
}

/// A Mac has neither folder. The test above covers it there.
#[cfg(not(target_os = "ios"))]
#[test]
fn a_link_into_proc_or_sys_is_refused() {
    let scratch = Scratch::new("kernel-link");
    for (n, target) in ["/proc/self/status", "/sys/kernel/notes", "/sys/power/state"]
        .iter()
        .enumerate()
    {
        let target = Path::new(target);
        if !target.exists() {
            continue;
        }
        let link = scratch.path(&format!("link{n}"));
        std::os::unix::fs::symlink(target, &link).expect("a symbolic link");
        assert_eq!(
            read(&link, 1 << 20),
            Err(ImageError::Io),
            "{}",
            target.display()
        );
    }
}
