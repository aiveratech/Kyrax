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

        Ok(Self {
            parent: current,
            file_name,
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
        assert!(!outside.join("node.stg").exists());

        fs::remove_file(&parent).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_parent_directory_components() {
        let result = SecureSnapshotPath::open(Path::new("safe/../snapshot.stg"));
        assert!(result.is_err());
    }
}
