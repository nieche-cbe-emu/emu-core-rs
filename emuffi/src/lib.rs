
use std::ffi::{c_char, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};

use emucore::session::{Session as Inner, Touch};

pub struct Session {
    inner: Inner,

    reply: String,
}

impl Session {

    pub fn set_clock(&mut self, secs: u64, up_ms: u64, seed: u32) {
        self.inner.set_clock(secs, up_ms, seed);
    }
}

fn to_str<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

unsafe fn emit(b: &[u8], out: *mut u8, cap: usize) -> usize {
    if out.is_null() || cap < b.len() {
        return b.len();
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
    b.len()
}

#[no_mangle]
pub unsafe extern "C" fn nieche_open(path: *const c_char) -> *mut Session {
    let r = catch_unwind(AssertUnwindSafe(|| {
        let p = to_str(path)?;
        let mut inner = Inner::open(p).ok()?;
        inner.use_wall_clock();
        Some(Box::into_raw(Box::new(Session { inner, reply: String::new() })))
    }));
    match r {
        Ok(Some(p)) => p,
        _ => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn nieche_close(s: *mut Session) {
    if s.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let mut b = Box::from_raw(s);
        b.inner.stop();
        drop(b);
    }));
}

unsafe fn with<R>(s: *mut Session, f: impl FnOnce(&mut Inner) -> R, dflt: R) -> R {
    if s.is_null() {
        return dflt;
    }
    match catch_unwind(AssertUnwindSafe(|| f(&mut (*s).inner))) {
        Ok(v) => v,
        Err(_) => dflt,
    }
}

#[no_mangle]
pub unsafe extern "C" fn nieche_boot(s: *mut Session) -> i32 {
    with(s, |ss| i32::from(ss.boot()), 0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_stop(s: *mut Session) {
    with(s, |ss| ss.stop(), ())
}

#[no_mangle]
pub unsafe extern "C" fn nieche_size(s: *mut Session, w: *mut u32, h: *mut u32) {
    with(
        s,
        |ss| {
            let (gw, gh) = ss.size();
            if !w.is_null() {
                *w = gw;
            }
            if !h.is_null() {
                *h = gh;
            }
        },
        (),
    )
}

#[no_mangle]
pub unsafe extern "C" fn nieche_step(s: *mut Session, out: *mut u8, cap: usize) -> usize {
    with(s, |ss| emit(&ss.step(), out, cap), 0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_step_at(
    s: *mut Session,
    now: f64,
    out: *mut u8,
    cap: usize,
) -> usize {
    with(s, |ss| emit(&ss.step_at(now), out, cap), 0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_frame_no(s: *mut Session) -> u64 {
    with(s, |ss| ss.frame_no, 0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_set_keys(s: *mut Session, mask: u32) {
    with(s, |ss| ss.set_keys(mask), ())
}

#[no_mangle]
pub unsafe extern "C" fn nieche_set_touch(s: *mut Session, x: i32, y: i32, state: i32) {
    with(s, |ss| ss.set_touch(x, y, Touch::from_i32(state)), ())
}

#[no_mangle]
pub unsafe extern "C" fn nieche_soft_key(s: *mut Session, side: i32) {
    with(
        s,
        |ss| ss.soft_key(if side == 0 { "left" } else { "right" }, true),
        (),
    )
}

#[no_mangle]
pub unsafe extern "C" fn nieche_input_reply(s: *mut Session, text: *const c_char) -> i32 {
    with(s, |ss| i32::from(ss.input_reply(to_str(text))), 0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_nonblank(s: *mut Session) -> u32 {
    with(s, |ss| ss.nonblank(), 0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_screens(s: *mut Session) -> u32 {
    with(s, |ss| ss.screens(), 0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_name(s: *mut Session, out: *mut u8, cap: usize) -> usize {
    with(s, |ss| emit(ss.name().as_bytes(), out, cap), 0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_take_events(s: *mut Session, out: *mut u8, cap: usize) -> usize {
    with(
        s,
        |ss| {

            let evs = ss.take_events();
            let joined = evs
                .iter()
                .map(|e| e.to_json())
                .collect::<Vec<_>>()
                .join("\n");
            let b = joined.as_bytes();
            if out.is_null() || cap < b.len() {
                ss.put_back_events(evs);
                return b.len();
            }
            std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
            b.len()
        },
        0,
    )
}

#[no_mangle]
pub unsafe extern "C" fn nieche_take_logs(s: *mut Session, out: *mut u8, cap: usize) -> usize {
    with(
        s,
        |ss| {

            let joined = ss.peek_logs();
            let b = joined.as_bytes();
            if out.is_null() || cap < b.len() {
                return b.len();
            }
            std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
            ss.take_logs();
            b.len()
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nieche_selftest() -> i32 {
    match catch_unwind(AssertUnwindSafe(emucore::machine::selftest)) {
        Ok(true) => 1,
        _ => 0,
    }
}

#[no_mangle]
pub extern "C" fn nieche_abi_version() -> u32 {
    2
}

#[no_mangle]
pub unsafe extern "C" fn nieche_cheat_cmd(s: *mut Session, cmd: *const c_char, out: *mut u8, cap: usize) -> usize {
    if s.is_null() {
        return 0;
    }
    let s = &mut *s;
    if let Some(c) = to_str(cmd) {
        s.reply = catch_unwind(AssertUnwindSafe(|| s.inner.cheat_cmd(c))).unwrap_or_default();
    }
    emit(s.reply.as_bytes(), out, cap)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_cheat_search(s: *mut Session, width: u32, value: i64) -> u32 {
    if s.is_null() {
        return 0;
    }
    let s = &mut *s;
    catch_unwind(AssertUnwindSafe(|| s.inner.cheat_search(width, value))).unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_cheat_reset(s: *mut Session) {
    if !s.is_null() {
        (*s).inner.cheat_reset();
    }
}

#[no_mangle]
pub unsafe extern "C" fn nieche_cheat_results(s: *mut Session, out: *mut u32, cap: usize) -> usize {
    if s.is_null() || out.is_null() {
        return 0;
    }
    let s = &mut *s;
    let rows = catch_unwind(AssertUnwindSafe(|| s.inner.cheat_results(cap))).unwrap_or_default();
    for (i, (a, v)) in rows.iter().enumerate() {
        *out.add(2 * i) = *a;
        *out.add(2 * i + 1) = *v;
    }
    rows.len()
}

#[no_mangle]
pub unsafe extern "C" fn nieche_cheat_write(s: *mut Session, addr: u32, width: u32, value: i64) -> i32 {
    if s.is_null() {
        return 0;
    }
    let s = &mut *s;
    catch_unwind(AssertUnwindSafe(|| s.inner.cheat_write(addr, width, value) as i32)).unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_cheat_lock(s: *mut Session, addr: u32, width: u32, value: i64, on: i32) {
    if !s.is_null() {
        (*s).inner.cheat_lock(addr, width, value, on != 0);
    }
}

#[no_mangle]
pub unsafe extern "C" fn nieche_mem_read(s: *mut Session, addr: u32, out: *mut u8, len: usize) -> usize {
    if s.is_null() || out.is_null() {
        return 0;
    }
    let s = &*s;
    catch_unwind(AssertUnwindSafe(|| match s.inner.mem_read(addr, len) {
        Some(v) => {
            std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len());
            v.len()
        }
        None => 0,
    }))
    .unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn nieche_mem_write(s: *mut Session, addr: u32, data: *const u8, len: usize) -> i32 {
    if s.is_null() || data.is_null() {
        return 0;
    }
    let s = &mut *s;
    let buf = std::slice::from_raw_parts(data, len).to_vec();
    catch_unwind(AssertUnwindSafe(|| s.inner.mem_write(addr, &buf) as i32)).unwrap_or(0)
}
