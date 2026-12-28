#[cfg(unix)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use kyrax_storage::{AtomicFileStorage, BatchOp, StorageBackend, StorageNamespace};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "kyrax_fork_process_{}_{}",
        std::process::id(),
        nonce
    ));
    fs::create_dir(&dir)?;
    let path = dir.join("snapshot.stg");

    let mut store = AtomicFileStorage::open(&path)?;
    store.apply_batch(vec![BatchOp::Put {
        namespace: StorageNamespace::Metadata,
        key: b"before".to_vec(),
        value: b"committed".to_vec(),
    }])?;
    let before = fs::read(&path)?;

    // This harness-free target has one thread, so the child can exercise the
    // PID guard after fork and terminate directly with _exit.
    let child = unsafe { libc::fork() };
    if child < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    if child == 0 {
        let get_rejected = store
            .get(StorageNamespace::Metadata, b"before")
            .is_err();
        let write_rejected = store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::Metadata,
                key: b"after".to_vec(),
                value: b"must-not-commit".to_vec(),
            }])
            .is_err();
        unsafe { libc::_exit(if get_rejected && write_rejected { 0 } else { 1 }) };
    }

    let mut status: libc::c_int = 0;
    let waited = unsafe { libc::waitpid(child, &mut status, 0) };
    if waited != child {
        return Err(std::io::Error::last_os_error().into());
    }
    let exited_successfully = status & 0x7f == 0 && (status >> 8) & 0xff == 0;
    assert!(
        exited_successfully,
        "forked child did not reject inherited storage operations"
    );

    assert_eq!(fs::read(&path)?, before, "child modified snapshot bytes");
    assert_eq!(
        store.get(StorageNamespace::Metadata, b"before")?,
        Some(b"committed".to_vec()),
        "parent storage handle must remain usable"
    );

    drop(store);
    fs::remove_dir_all(&dir)?;
    Ok(())
}

#[cfg(not(unix))]
fn main() {}
