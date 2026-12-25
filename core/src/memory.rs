//! How much memory the computer has, by which the caches are sized.

use std::sync::OnceLock;

/// In bytes; 8 GB if the system does not say.
pub(crate) fn total() -> usize {
    static TOTAL: OnceLock<usize> = OnceLock::new();
    *TOTAL.get_or_init(|| ask().filter(|&n| n > 0).unwrap_or(8 << 30))
}

#[cfg(target_os = "linux")]
fn ask() -> Option<usize> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kilobytes: usize = line.split_whitespace().nth(1)?.parse().ok()?;
    kilobytes.checked_mul(1024)
}

#[cfg(target_os = "macos")]
fn ask() -> Option<usize> {
    use std::ffi::{c_char, c_int, c_void};
    extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            old_size: *mut usize,
            new: *mut c_void,
            new_size: usize,
        ) -> c_int;
    }
    let mut bytes = 0u64;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: the name ends in a zero, and `size` is that of `bytes`.
    let failed = unsafe {
        sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&mut bytes as *mut u64).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (failed == 0).then_some(bytes as usize)
}

#[cfg(windows)]
fn ask() -> Option<usize> {
    /// Windows' MEMORYSTATUSEX.
    #[repr(C)]
    struct Status {
        length: u32,
        load: u32,
        total: u64,
        others: [u64; 6],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(status: *mut Status) -> i32;
    }
    let mut status = Status {
        length: std::mem::size_of::<Status>() as u32,
        load: 0,
        total: 0,
        others: [0; 6],
    };
    // SAFETY: `length` tells Windows how large the structure is.
    let done = unsafe { GlobalMemoryStatusEx(&mut status) };
    (done != 0).then_some(status.total as usize)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn ask() -> Option<usize> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_computer_has_a_likely_amount() {
        let gigabytes = super::total() >> 30;
        assert!((1..100_000).contains(&gigabytes), "{gigabytes}");
        assert!(super::ask().is_some());
    }
}
