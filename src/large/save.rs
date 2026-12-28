//! The replacement lives beside the source. Check that volume on the worker.
//! Quotas can change underneath us, so the checked temporary write remains
//! authoritative even after a successful estimate.
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    time::{Duration, Instant},
};

#[cfg(unix)]
fn available(folder: &Path) -> Option<u64> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};
    let path = CString::new(folder.as_os_str().as_bytes()).ok()?;
    let mut stats = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: The path is NUL-terminated and statvfs initializes the structure on success.
    let stats = unsafe {
        if libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) != 0 {
            return None;
        }
        stats.assume_init()
    };
    #[allow(clippy::unnecessary_cast)]
    let bytes = (stats.f_bavail as u64).checked_mul(stats.f_frsize as u64);
    bytes.filter(|_| stats.f_frsize != 0)
}

#[cfg(windows)]
fn available(folder: &Path) -> Option<u64> {
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            free: *mut u64,
            total: *mut u64,
            unused: *mut u64,
        ) -> i32;
    }
    let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: The UTF-16 string lives through this call. Both optional outputs may be null.
    let ok = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, null_mut(), null_mut()) };
    (ok != 0).then_some(free)
}

pub(super) fn check_space(path: &Path, needed: u64) -> io::Result<()> {
    check_available(path.parent().and_then(available), needed)
}

fn check_available(free: Option<u64>, needed: u64) -> io::Result<()> {
    if let Some(free) = free
        && free < needed
    {
        return Err(io::Error::new(
            io::ErrorKind::StorageFull,
            format!(
                "This edit needs {needed} bytes for a new copy. Only {free} bytes are available. Free space or save the page separately."
            ),
        ));
    }
    Ok(())
}

pub(super) struct Progress<F> {
    total: u64,
    done: u64,
    start: Instant,
    last: Duration,
    percent: u8,
    send: F,
}

impl<F: FnMut(u8, u64)> Progress<F> {
    pub(super) fn new(total: u64, send: F) -> Self {
        Self {
            total,
            done: 0,
            start: Instant::now(),
            last: Duration::ZERO,
            percent: 0,
            send,
        }
    }

    pub(super) fn advance(&mut self, bytes: u64) {
        self.done += bytes;
        let elapsed = self.start.elapsed();
        let percent = (u128::from(self.done) * 100 / u128::from(self.total.max(1))) as u8;
        if percent <= self.percent
            || (percent < 100 && elapsed - self.last < Duration::from_millis(250))
        {
            return;
        }
        self.last = elapsed;
        self.percent = percent;
        let remaining = elapsed.as_secs_f64() * (self.total - self.done) as f64 / self.done as f64;
        (self.send)(percent, remaining.ceil() as u64);
    }

    pub(super) fn copy(
        &mut self,
        input: &mut File,
        output: &mut File,
        mut left: u64,
    ) -> io::Result<()> {
        while left > 0 {
            let chunk = left.min(4 << 20);
            if io::copy(&mut Read::by_ref(input).take(chunk), output)? != chunk {
                return Err(super::changed());
            }
            left -= chunk;
            self.advance(chunk);
        }
        Ok(())
    }
}

#[test]
fn capacity_is_advisory_when_unavailable_and_exact_when_known() {
    assert!(check_available(None, 20).is_ok());
    assert!(check_available(Some(20), 20).is_ok());
    assert_eq!(
        check_available(Some(19), 20).unwrap_err().kind(),
        io::ErrorKind::StorageFull
    );
}

#[test]
fn small_copy_reports_final_sync_once() {
    let mut values = vec![];
    let mut job = Progress::new(10, |pct, eta| values.push((pct, eta)));
    job.advance(10);
    job.advance(0);
    assert_eq!(values, [(100, 0)]);
}
