//! A channel whose wait ends on time.
//!
//! macOS puts off the timers of a process with a low priority to save power: a sleep and a wait
//! for a condition (`recv_timeout`) came back up to 150 ms late in an agent that somebody runs
//! in the background, a read from a socket a few milliseconds late. So the wait is a read: a
//! byte comes with every message, and the end of the stream with the end of the sender.

use std::io::{ErrorKind, Read as _, Result, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long this process has been running, up to `most`: a busy machine takes up to 80 ms to
/// bring a program to its first line, and the agent waits for that too. `None` where the system
/// does not say it.
pub fn age(most: Duration) -> Option<Duration> {
    Some(started()?.elapsed().ok()?.min(most))
}

#[cfg(target_os = "macos")]
fn started() -> Option<std::time::SystemTime> {
    let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let pid = std::process::id() as libc::c_int;
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    // SAFETY: the kernel writes at most `size` bytes into `info`, which has them; the struct is
    // plain numbers, for which zeros are values too.
    let info = unsafe {
        let n = libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), size);
        if n != size {
            return None;
        }
        info.assume_init()
    };
    let since = Duration::from_secs(info.pbi_start_tvsec) + Duration::from_micros(info.pbi_start_tvusec);
    Some(std::time::UNIX_EPOCH + since)
}

#[cfg(not(target_os = "macos"))]
fn started() -> Option<std::time::SystemTime> {
    None
}

// The fields are dropped in their order: when the bell is gone, the messages are complete.
pub struct Sender<T> {
    messages: mpsc::Sender<T>,
    bell: UnixStream,
}

pub struct Receiver<T> {
    messages: mpsc::Receiver<T>,
    bell: UnixStream,
}

pub fn channel<T>() -> Result<(Sender<T>, Receiver<T>)> {
    let (ring, hear) = UnixStream::pair()?;
    let (to, from) = mpsc::channel();
    Ok((
        Sender {
            messages: to,
            bell: ring,
        },
        Receiver {
            messages: from,
            bell: hear,
        },
    ))
}

impl<T> Sender<T> {
    /// Whether somebody can still hear it.
    pub fn send(&self, message: T) -> bool {
        self.messages.send(message).is_ok() && (&self.bell).write_all(&[1]).is_ok()
    }
}

impl<T> Receiver<T> {
    /// The next message, or `None` when none came until then or none can come any more.
    pub fn until(&self, end: Instant) -> Option<T> {
        loop {
            match self.messages.try_recv() {
                Ok(m) => return Some(m),
                Err(mpsc::TryRecvError::Disconnected) => return None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
            let left = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
            self.bell.set_read_timeout(Some(left)).ok()?;
            match (&self.bell).read(&mut [0]) {
                Ok(0) => return self.messages.try_recv().ok(),
                Ok(_) => {}
                Err(e) => match e.kind() {
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted => {}
                    _ => return None,
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_in_order_and_a_wait_ends() {
        let (tx, rx) = channel().unwrap();
        let far = Instant::now() + Duration::from_secs(60);
        assert!(tx.send(1) && tx.send(2));
        assert_eq!((rx.until(far), rx.until(far)), (Some(1), Some(2)));
        let begin = Instant::now();
        assert_eq!(rx.until(begin + Duration::from_millis(20)), None);
        assert!(begin.elapsed() >= Duration::from_millis(20));
        // A message that is there comes also when the time is over.
        assert!(tx.send(3));
        assert_eq!(rx.until(begin), Some(3));
        let late = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            tx.send(4)
        });
        assert_eq!(rx.until(far), Some(4));
        assert!(late.join().unwrap());
        // The sender is gone: nobody waits a minute.
        assert_eq!(rx.until(far), None);
        assert!(begin.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn the_age_of_a_process_has_a_limit() {
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(age(Duration::ZERO).is_some(), cfg!(target_os = "macos"));
        if let Some(a) = age(Duration::from_secs(3600)) {
            assert!(a >= Duration::from_millis(5) && a < Duration::from_secs(3600), "{a:?}");
            assert_eq!(age(Duration::from_millis(1)), Some(Duration::from_millis(1)));
        }
    }

    #[test]
    fn a_sender_knows_that_nobody_hears_it() {
        let (tx, rx) = channel().unwrap();
        drop(rx);
        assert!(!tx.send(1));
    }
}
