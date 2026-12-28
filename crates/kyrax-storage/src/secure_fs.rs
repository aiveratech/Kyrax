//! Unix directory-handle-based snapshot operations.
//!
//! Every path component is traversed without following symlinks. Once the parent
//! directory is opened, snapshot reads, temporary-file creation, rename, cleanup,
//! and directory sync are all relative to that same directory descriptor.

#![cfg(unix)]

use std::ffi::{CString, OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) struct SecureSnapshotPath {
    parent: OwnedFd,
    file_name: OsString,
    // Keep the advisory lock's open file description alive for this storage owner's lifetime.
    _lock: File,
}

impl SecureSnapshotPath {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let file_name = path
            .file_name()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "snapshot path has no file name",
                )
            })?
            .to_os_string();

        let mut current = open_start_directory(path.is_absolute())?;
        let parent = path.parent().unwrap_or_else(|| Path::new("."));

        for component in parent.components() {
            let name = match component {
                Component::RootDir | Component::CurDir => continue,
                Component::Normal(name) => name,
                Component::ParentDir => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "parent-directory components are not allowed in snapshot paths",
                    ));
                }
                Component::Prefix(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "platform path prefixes are not supported on Unix",
                    ));
                }
            };

            let name = c_string(name)?;
            let next = unsafe {
                libc::openat(
                    current.as_raw_fd(),
                    name.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };

            let next = if next >= 0 {
                unsafe { OwnedFd::from_raw_fd(next) }
            } else {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::NotFound {
                    return Err(error);
                }

                let mkdir_result =
                    unsafe { libc::mkdirat(current.as_raw_fd(), name.as_ptr(), 0o700) };
                if mkdir_result < 0 {
                    let mkdir_error = io::Error::last_os_error();
                    // A concurrent creator is acceptable only if the subsequent
                    // no-follow directory open succeeds.
                    if mkdir_error.kind() != io::ErrorKind::AlreadyExists {
                        return Err(mkdir_error);
                    }
                }

                let fd = unsafe {
                    libc::openat(
                        current.as_raw_fd(),
                        name.as_ptr(),
                        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                    )
                };
                if fd < 0 {
                    return Err(io::Error::last_os_error());
                }
                unsafe { OwnedFd::from_raw_fd(fd) }
            };

            current = next;
        }

        // Lock acquisition must precede every snapshot read. The descriptor remains
        // owned by this object, and the stable lock inode is intentionally never unlinked.
        let lock = acquire_snapshot_lock(current.as_raw_fd(), &file_name)?;

        Ok(Self {
            parent: current,
            file_name,
            _lock: lock,
        })
    }

    pub(crate) fn open_snapshot(&self) -> io::Result<Option<File>> {
        let name = c_string(&self.file_name)?;
        let fd = unsafe {
            libc::openat(
                self.parent.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };

        if fd < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::NotFound {
                return Ok(None);
            }
            return Err(error);
        }

        let file = unsafe { File::from_raw_fd(fd) };
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "snapshot path is not a regular file",
            ));
        }
        Ok(Some(file))
    }

    pub(crate) fn replace_snapshot(&self, bytes: &[u8]) -> io::Result<()> {
        let target = c_string(&self.file_name)?;
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_name = format!(
            ".{}.tmp.{}.{}",
            self.file_name.to_string_lossy(),
            std::process::id(),
            nonce
        );
        let temp = CString::new(temp_name).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid temporary file name")
        })?;

        let fd = unsafe {
            libc::openat(
                self.parent.as_raw_fd(),
                temp.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }

        let mut file = unsafe { File::from_raw_fd(fd) };
        let write_result = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);

            let result = unsafe {
                libc::renameat(
                    self.parent.as_raw_fd(),
                    temp.as_ptr(),
                    self.parent.as_raw_fd(),
                    target.as_ptr(),
                )
            };
            if result < 0 {
                return Err(io::Error::last_os_error());
            }

            let directory = unsafe { File::from_raw_fd(duplicate_fd(self.parent.as_raw_fd())?) };
            directory.sync_all()
        })();

        if write_result.is_err() {
            // unlinkat is anchored to the already-open parent directory and
            // cannot follow a substituted path component.
            unsafe {
                libc::unlinkat(self.parent.as_raw_fd(), temp.as_ptr(), 0);
            }
        }
        write_result
    }
}

fn acquire_snapshot_lock(parent_fd: i32, snapshot_name: &OsStr) -> io::Result<File> {
    let mut lock_bytes = b".".to_vec();
    lock_bytes.extend_from_slice(snapshot_name.as_bytes());
    lock_bytes.extend_from_slice(b".lock");
    let lock_name = CString::new(lock_bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid lock file name"))?;
    let fd = unsafe {
        libc::openat(
            parent_fd,
            lock_name.as_ptr(),
            libc::O_RDWR | libc::O_CREAT | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
            0o600,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let file = unsafe { File::from_raw_fd(fd) };
    let metadata = file.metadata()?;
    if !metadata.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "storage lock path is not a regular file",
        ));
    }
    use std::os::unix::fs::MetadataExt;
    if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "storage lock file must be owned by the current user and have no group/other permissions"));
    }
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result < 0 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::WouldBlock {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "snapshot is already open by another storage writer",
            ));
        }
        return Err(error);
    }
    Ok(file)
}

fn duplicate_fd(fd: i32) -> io::Result<i32> {
    let duplicated = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    if duplicated < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(duplicated)
    }
}

fn open_start_directory(absolute: bool) -> io::Result<OwnedFd> {
    let path = if absolute {
        b"/\0".as_slice()
    } else {
        b".\0".as_slice()
    };
    let fd = unsafe {
        libc::open(
            path.as_ptr().cast(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

fn c_string(value: &OsStr) -> io::Result<CString> {
    CString::new(value.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL byte"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::symlink;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_dir(label: &str) -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("kyrax_secure_{label}_{nonce}"))
    }

    #[test]
    fn exclusive_lock_rejects_second_open_and_releases_on_drop() {
        let root = unique_dir("exclusive_lock");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("node.stg");
        let first = SecureSnapshotPath::open(&path).unwrap();
        let error = SecureSnapshotPath::open(&path).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        first.replace_snapshot(b"locked-state").unwrap();
        drop(first);
        let second = SecureSnapshotPath::open(&path).unwrap();
        let mut bytes = Vec::new();
        second
            .open_snapshot()
            .unwrap()
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes, b"locked-state");
        drop(second);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_symlinked_lock_file() {
        let root = unique_dir("lock_symlink");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("node.stg");
        let target = root.join("target");
        fs::write(&target, b"unchanged").unwrap();
        symlink(&target, root.join(".node.stg.lock")).unwrap();
        assert!(SecureSnapshotPath::open(&path).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"unchanged");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_fifo_lock_without_blocking() {
        let root = unique_dir("lock_fifo");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("node.stg");
        let lock_path = root.join(".node.stg.lock");
        let lock_c = CString::new(lock_path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(lock_c.as_ptr(), 0o600) }, 0);
        assert!(SecureSnapshotPath::open(&path).is_err());
        fs::remove_dir_all(&root).unwrap();
    }


    #[cfg(target_os = "linux")]
    #[test]
    fn rejects_character_device_lock_path_when_device_nodes_are_available() {
        let root = unique_dir("lock_device");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("node.stg");
        let lock_path = root.join(".node.stg.lock");
        let lock_c = CString::new(lock_path.as_os_str().as_bytes()).unwrap();
        let device = unsafe { libc::makedev(1, 3) };
        let result = unsafe {
            libc::mknod(
                lock_c.as_ptr(),
                libc::S_IFCHR | 0o600,
                device,
            )
        };

        if result < 0 {
            let error = io::Error::last_os_error();
            if matches!(
                error.raw_os_error(),
                Some(libc::EPERM) | Some(libc::EACCES) | Some(libc::ENOSYS)
            ) {
                fs::remove_dir_all(&root).unwrap();
                return;
            }
            panic!("mknod failed unexpectedly: {error}");
        }

        let error = SecureSnapshotPath::open(&path).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_directory_lock_path() {
        let root = unique_dir("lock_directory");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("node.stg");
        fs::create_dir(root.join(".node.stg.lock")).unwrap();
        assert!(SecureSnapshotPath::open(&path).is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn lock_contention_does_not_change_snapshot_bytes() {
        let root = unique_dir("lock_no_mutation");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("node.stg");
        let first = SecureSnapshotPath::open(&path).unwrap();
        first
            .replace_snapshot(b"committed-before-contention")
            .unwrap();
        let before = fs::read(&path).unwrap();

        let error = SecureSnapshotPath::open(&path).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(fs::read(&path).unwrap(), before);

        drop(first);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn child_process_holds_lock() {
        let Ok(path) = std::env::var("KYRAX_LOCK_CHILD_PATH") else {
            return;
        };
        let path = Path::new(&path);
        let _lock = SecureSnapshotPath::open(path).unwrap();
        let ready = std::env::var("KYRAX_LOCK_CHILD_READY").unwrap();
        fs::write(ready, b"ready").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
    }

    #[test]
    fn separate_processes_contend_for_same_lock() {
        use std::process::Command;
        use std::thread;
        use std::time::{Duration, Instant};

        let root = unique_dir("process_lock");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("node.stg");
        let ready = root.join("child.ready");
        let executable = std::env::current_exe().unwrap();
        let mut child = Command::new(executable)
            .arg("--exact")
            .arg("secure_fs::tests::child_process_holds_lock")
            .arg("--nocapture")
            .env("KYRAX_LOCK_CHILD_PATH", &path)
            .env("KYRAX_LOCK_CHILD_READY", &ready)
            .spawn()
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready.exists() && Instant::now() < deadline {
            if let Some(status) = child.try_wait().unwrap() {
                panic!("lock child exited before acquiring lock: {status}");
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(ready.exists(), "child process did not acquire lock in time");
        let error = SecureSnapshotPath::open(&path).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        let status = child.wait().unwrap();
        assert!(status.success());
        let reopened = SecureSnapshotPath::open(&path).unwrap();
        drop(reopened);
        fs::remove_dir_all(&root).unwrap();
    }


    #[test]
    fn forced_child_termination_releases_lock() {
        use std::process::Command;
        use std::thread;
        use std::time::{Duration, Instant};

        let root = unique_dir("forced_child_termination");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("node.stg");
        let ready = root.join("child.ready");
        let executable = std::env::current_exe().unwrap();
        let mut child = Command::new(executable)
            .arg("--exact")
            .arg("secure_fs::tests::child_process_holds_lock")
            .arg("--nocapture")
            .env("KYRAX_LOCK_CHILD_PATH", &path)
            .env("KYRAX_LOCK_CHILD_READY", &ready)
            .spawn()
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready.exists() && Instant::now() < deadline {
            if let Some(status) = child.try_wait().unwrap() {
                panic!("lock child exited before acquiring lock: {status}");
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(ready.exists(), "child process did not acquire lock in time");

        let kill_result = unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGKILL) };
        assert_eq!(kill_result, 0, "failed to send SIGKILL to lock child");
        let status = child.wait().unwrap();
        assert!(!status.success(), "SIGKILLed child unexpectedly succeeded");

        let reopened = SecureSnapshotPath::open(&path)
            .expect("OS must release flock after forced process termination");
        drop(reopened);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn different_snapshot_paths_have_independent_locks() {
        let root = unique_dir("independent_locks");
        fs::create_dir_all(&root).unwrap();
        let first = SecureSnapshotPath::open(&root.join("first.stg")).unwrap();
        let second = SecureSnapshotPath::open(&root.join("second.stg")).unwrap();
        assert!(first.open_snapshot().unwrap().is_none());
        assert!(second.open_snapshot().unwrap().is_none());
        drop((first, second));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_symlinked_parent_directory() {
        let root = unique_dir("parent_link");
        let real = root.join("real");
        let link = root.join("link");
        fs::create_dir_all(&real).unwrap();
        symlink(&real, &link).unwrap();

        let result = SecureSnapshotPath::open(&link.join("snapshot.stg"));
        assert!(result.is_err());

        fs::remove_file(&link).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn creates_nested_directories_without_following_symlinks() {
        let root = unique_dir("nested");
        let snapshot = root.join("one").join("two").join("node.stg");
        let secure = SecureSnapshotPath::open(&snapshot).unwrap();
        assert!(secure.open_snapshot().unwrap().is_none());
        secure.replace_snapshot(b"KYRAX-test").unwrap();
        assert_eq!(fs::read(&snapshot).unwrap(), b"KYRAX-test");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn operations_remain_anchored_after_parent_path_is_replaced() {
        let root = unique_dir("parent_swap");
        let parent = root.join("parent");
        let moved = root.join("moved");
        let outside = root.join("outside");
        fs::create_dir_all(&parent).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let secure = SecureSnapshotPath::open(&parent.join("node.stg")).unwrap();
        fs::rename(&parent, &moved).unwrap();
        symlink(&outside, &parent).unwrap();

        secure.replace_snapshot(b"anchored").unwrap();

        assert_eq!(fs::read(moved.join("node.stg")).unwrap(), b"anchored");
        assert!(moved.join(".node.stg.lock").is_file());
        assert!(!outside.join("node.stg").exists());
        assert!(!outside.join(".node.stg.lock").exists());

        fs::remove_file(&parent).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_parent_directory_components() {
        let result = SecureSnapshotPath::open(Path::new("safe/../snapshot.stg"));
        assert!(result.is_err());
    }
}
