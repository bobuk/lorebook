//! One change of a memory at a time. A change writes the store and then the export files; a
//! store that is loaded from the files in between would lose what is not in them yet. The lock
//! is a file next to the store, so it also holds between processes and ends with them.

use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::store::Store;
use crate::{Error, Result};

/// How long a change waits for another one, as for the lock of SQLite.
const WAIT: Duration = Duration::from_secs(10);

/// A memory that only its holder changes, until this is dropped.
#[must_use = "the memory is free again when this is dropped"]
pub struct Held {
    /// Closing the file gives the lock back. A store in memory has none.
    _file: Option<File>,
}

/// Waits for the lock file at a path and takes it.
pub(crate) fn hold(path: Option<&Path>) -> Result<Held> {
    let Some(path) = path else {
        return Ok(Held { _file: None });
    };
    let file = File::options().create(true).append(true).open(path)?;
    let end = Instant::now() + WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Held { _file: Some(file) }),
            Err(TryLockError::Error(e)) => return Err(e.into()),
            Err(TryLockError::WouldBlock) if Instant::now() >= end => {
                return Err(Error::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!(
                        "another process has changed this memory for {} s and is not done: nothing is written, try again",
                        WAIT.as_secs()
                    ),
                )));
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

impl Store {
    /// Holds the memory of this store. Take it before a transaction, and in one order for
    /// several memories. A second lock on the same memory waits, also in one process.
    pub fn lock(&self) -> Result<Held> {
        hold(self.lock.as_deref())
    }

    /// Starts a change: holds the memory and brings the store up to its export. Keep the lock
    /// until [`Store::write_export`] has written the files of the change.
    pub fn begin(&mut self, cfg: &Config, root: &Path) -> Result<Held> {
        let held = self.lock()?;
        self.sync_with(cfg, root, None)?;
        Ok(held)
    }
}
