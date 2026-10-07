//! Launch notices: a small shared-memory ring the shim fills from the CUPTI
//! launch callback and chronon's sampling thread drains through a futex.
//!
//! Layout (little endian, `NOTICE_FILE_LEN` bytes, mapped MAP_SHARED by both
//! sides): a 64 byte header then `NOTICE_CAPACITY` 16 byte entries.
//!
//! ```text
//! header:  u64 magic | u32 write | u32 read | u32 futex | pad
//! entry:   u32 tid | u32 correlation | u64 launch_ts_ns
//! ```
//!
//! `write` only moves on the shim side, `read` only on chronon's side; both
//! are monotonically increasing counters masked by the capacity. `futex` is
//! bumped by the shim after each write and waited on by chronon.

use std::fs::OpenOptions;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

const NOTICE_MAGIC: u64 = 0x4348_524e_4f54_4331; // "CHRNOTC1"
const NOTICE_CAPACITY: usize = 4096;
const HEADER_LEN: usize = 64;
const ENTRY_LEN: usize = 16;
const NOTICE_FILE_LEN: usize = HEADER_LEN + NOTICE_CAPACITY * ENTRY_LEN;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notice {
    pub thread: u32,
    pub correlation: u32,
    pub launch_ts_ns: u64,
}

#[repr(C)]
struct Header {
    magic: AtomicU64,
    write: AtomicU32,
    read: AtomicU32,
    futex: AtomicU32,
    _pad: [u32; 11],
}

#[repr(C)]
struct Entry {
    tid: AtomicU32,
    correlation: AtomicU32,
    launch_ts_ns: AtomicU64,
}

const _: () = assert!(std::mem::size_of::<Header>() == HEADER_LEN);
const _: () = assert!(std::mem::size_of::<Entry>() == ENTRY_LEN);

pub struct NoticeRing {
    base: *mut u8,
}

// SAFETY: the mapping is shared memory accessed only through atomics.
unsafe impl Send for NoticeRing {}
unsafe impl Sync for NoticeRing {}

impl NoticeRing {
    /// Maps a ring the shim created. `Ok(None)` until the file exists with
    /// the right size and magic.
    ///
    /// # Errors
    /// Returns an I/O error if the file exists but cannot be mapped.
    pub fn open(path: &Path) -> io::Result<Option<Self>> {
        let file = match OpenOptions::new().read(true).write(true).open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if file.metadata()?.len() < NOTICE_FILE_LEN as u64 {
            return Ok(None);
        }
        let ring = Self::map(&file)?;
        if ring.header().magic.load(Ordering::Acquire) != NOTICE_MAGIC {
            return Ok(None);
        }
        Ok(Some(ring))
    }

    fn map(file: &std::fs::File) -> io::Result<Self> {
        use std::os::fd::AsRawFd;
        // SAFETY: plain shared mapping of a regular file of the checked size.
        let base = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                NOTICE_FILE_LEN,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if base == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { base: base.cast() })
    }

    fn header(&self) -> &Header {
        // SAFETY: the mapping is at least HEADER_LEN bytes and aligned.
        unsafe { &*self.base.cast::<Header>() }
    }

    fn entry(&self, index: u32) -> &Entry {
        let slot = index as usize % NOTICE_CAPACITY;
        // SAFETY: slot is within the mapped entries.
        unsafe { &*self.base.add(HEADER_LEN + slot * ENTRY_LEN).cast::<Entry>() }
    }

    /// Next unread notice, if any.
    pub fn pop(&self) -> Option<Notice> {
        let header = self.header();
        let read = header.read.load(Ordering::Relaxed);
        let write = header.write.load(Ordering::Acquire);
        if read == write {
            return None;
        }
        let entry = self.entry(read);
        let notice = Notice {
            thread: entry.tid.load(Ordering::Relaxed),
            correlation: entry.correlation.load(Ordering::Relaxed),
            launch_ts_ns: entry.launch_ts_ns.load(Ordering::Relaxed),
        };
        header.read.store(read.wrapping_add(1), Ordering::Release);
        Some(notice)
    }

    /// Waits until a notice is available or `deadline` passes.
    pub fn wait_until(&self, deadline: Instant) -> Option<Notice> {
        loop {
            if let Some(notice) = self.pop() {
                return Some(notice);
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let seen = self.header().futex.load(Ordering::Acquire);
            // Re-check after reading the futex word so a wake between the
            // pop and the wait is not lost.
            let header = self.header();
            if header.read.load(Ordering::Relaxed) != header.write.load(Ordering::Acquire) {
                continue;
            }
            futex_wait(&header.futex, seen, deadline - now);
        }
    }

    /// Test helper: creates a ring the way the shim does.
    #[cfg(test)]
    fn create(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        file.set_len(NOTICE_FILE_LEN as u64)?;
        let ring = Self::map(&file)?;
        ring.header().magic.store(NOTICE_MAGIC, Ordering::Release);
        Ok(ring)
    }

    /// Test helper: appends a notice the way the shim does.
    #[cfg(test)]
    fn push(&self, thread: u32, correlation: u32, launch_ts_ns: u64) -> bool {
        let header = self.header();
        let write = header.write.load(Ordering::Relaxed);
        let read = header.read.load(Ordering::Acquire);
        if write.wrapping_sub(read) as usize >= NOTICE_CAPACITY {
            return false;
        }
        let entry = self.entry(write);
        entry.tid.store(thread, Ordering::Relaxed);
        entry.correlation.store(correlation, Ordering::Relaxed);
        entry.launch_ts_ns.store(launch_ts_ns, Ordering::Relaxed);
        header.write.store(write.wrapping_add(1), Ordering::Release);
        header.futex.fetch_add(1, Ordering::Release);
        futex_wake(&header.futex);
        true
    }
}

impl Drop for NoticeRing {
    fn drop(&mut self) {
        // SAFETY: base came from mmap with this length.
        unsafe {
            libc::munmap(self.base.cast(), NOTICE_FILE_LEN);
        }
    }
}

#[cfg(target_os = "linux")]
fn futex_wait(word: &AtomicU32, expected: u32, timeout: Duration) {
    let ts = libc::timespec {
        tv_sec: timeout.as_secs() as libc::time_t,
        tv_nsec: libc::c_long::from(timeout.subsec_nanos()),
    };
    // SAFETY: shared-memory futex (no PRIVATE flag), valid pointers.
    unsafe {
        libc::syscall(
            libc::SYS_futex,
            word.as_ptr(),
            libc::FUTEX_WAIT,
            expected,
            &ts as *const libc::timespec,
            std::ptr::null::<u32>(),
            0u32,
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn futex_wait(_word: &AtomicU32, _expected: u32, timeout: Duration) {
    std::thread::sleep(timeout.min(Duration::from_millis(1)));
}

#[cfg(all(test, target_os = "linux"))]
fn futex_wake(word: &AtomicU32) {
    // SAFETY: shared-memory futex, valid pointer.
    unsafe {
        libc::syscall(
            libc::SYS_futex,
            word.as_ptr(),
            libc::FUTEX_WAKE,
            i32::MAX,
            std::ptr::null::<libc::timespec>(),
            std::ptr::null::<u32>(),
            0u32,
        );
    }
}

#[cfg(all(test, not(target_os = "linux")))]
fn futex_wake(_word: &AtomicU32) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring() -> (tempfile::TempDir, NoticeRing) {
        let dir = tempfile::tempdir().unwrap();
        let ring = NoticeRing::create(&dir.path().join("notice.ring")).unwrap();
        (dir, ring)
    }

    #[test]
    fn ring_wraps_and_preserves_order() {
        let (_dir, ring) = ring();
        for round in 0..3u32 {
            for i in 0..NOTICE_CAPACITY as u32 {
                assert!(ring.push(7, round * 10_000 + i, u64::from(i)));
            }
            assert!(!ring.push(7, 0, 0), "full ring must refuse");
            for i in 0..NOTICE_CAPACITY as u32 {
                let n = ring.pop().unwrap();
                assert_eq!(n.correlation, round * 10_000 + i);
                assert_eq!(n.thread, 7);
            }
            assert!(ring.pop().is_none());
        }
    }

    #[test]
    fn wait_returns_on_deadline_and_on_notice() {
        let (dir, ring) = ring();
        let t = Instant::now();
        assert!(ring.wait_until(t + Duration::from_millis(5)).is_none());
        assert!(t.elapsed() >= Duration::from_millis(4));
        ring.push(3, 9, 123);
        let n = ring
            .wait_until(Instant::now() + Duration::from_secs(1))
            .unwrap();
        assert_eq!((n.thread, n.correlation, n.launch_ts_ns), (3, 9, 123));
        // The same file opens as a reader.
        let reader = NoticeRing::open(&dir.path().join("notice.ring")).unwrap();
        assert!(reader.is_some());
        assert!(NoticeRing::open(&dir.path().join("missing"))
            .unwrap()
            .is_none());
    }
}
