
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

#[cfg(unix)]
pub fn local() -> Option<[u32; 6]> {
    let t = now().as_secs() as libc::time_t;

    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return None;
    }
    Some([tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec].map(|v| v as u32))
}

#[cfg(windows)]
pub fn local() -> Option<[u32; 6]> {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(t: *mut SystemTime);
    }
    let mut t = SystemTime::default();

    unsafe { GetLocalTime(&mut t) };
    Some([t.year, t.month, t.day, t.hour, t.minute, t.second].map(u32::from))
}

#[cfg(not(any(unix, windows)))]
pub fn local() -> Option<[u32; 6]> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_is_plausible() {
        let [y, m, d, h, min, s] = local().unwrap();
        assert!((2024..2100).contains(&y));
        assert!((1..=12).contains(&m) && (1..=31).contains(&d));
        assert!(h < 24 && min < 60 && s <= 60);

        let days = now().as_secs() / 86400;
        let about = (y as u64 - 1970) * 365 + (y as u64 - 1969) / 4 + (m as u64 - 1) * 30 + d as u64;
        assert!(days.abs_diff(about) < 12, "{days} {about}");
    }
}
