
use crate::api::fill;
use crate::machine::{Emu, Mach};

const STR_MAX: usize = 0x10000;

pub fn memcpy(uc: &mut Emu) {
    let (d, s, n) = (uc.arg(0), uc.arg(1), uc.arg(2));
    if n != 0 {
        if let Ok(b) = uc.read_guest(s, n as usize) {
            uc.write(d, &b);
        }
    }
    uc.ret(d);
}

pub fn memset(uc: &mut Emu) {
    let (d, c, n) = (uc.arg(0), (uc.arg(1) & 0xFF) as u8, uc.arg(2));
    if n != 0 {
        fill(uc, d, c, n);
    }
    if c == 0 {
        uc.get_data_mut().rt.last_memset = (d, n);
    }
    uc.ret(d);
}

pub fn strlen(uc: &mut Emu) {
    let n = uc.cstr(uc.arg(0), STR_MAX).map(|v| v.len()).unwrap_or(0);
    uc.ret(n as u32);
}

pub fn strcpy(uc: &mut Emu) {
    let d = uc.arg(0);
    let mut s = uc.cstr(uc.arg(1), STR_MAX).unwrap_or_default();
    s.push(0);
    uc.write(d, &s);
    uc.ret(d);
}

pub fn strncpy(uc: &mut Emu) {
    let (d, n) = (uc.arg(0), uc.arg(2) as usize);
    let mut s = uc.cstr(uc.arg(1), STR_MAX).unwrap_or_default();
    s.resize(n.min(STR_MAX), 0);
    uc.write(d, &s);
    uc.ret(d);
}

fn compare(uc: &mut Emu, n: u32, fold: bool) {
    let n = (n as usize).min(STR_MAX);
    let (Some(a), Some(b)) = (uc.cstr(uc.arg(0), n), uc.cstr(uc.arg(1), n)) else {

        uc.ret(u32::MAX);
        return;
    };
    let at = |s: &[u8], i: usize| {
        let c = s.get(i).copied().unwrap_or(0);
        i32::from(if fold { c.to_ascii_lowercase() } else { c })
    };
    let d = (0..a.len().max(b.len())).map(|i| at(&a, i) - at(&b, i)).find(|d| *d != 0);
    uc.ret(d.unwrap_or(0) as u32);
}

pub fn strcmp(uc: &mut Emu) {
    compare(uc, u32::MAX, false);
}

pub fn strncmp(uc: &mut Emu) {
    let n = uc.arg(2);
    compare(uc, n, false);
}

pub fn stricmp(uc: &mut Emu) {
    compare(uc, u32::MAX, true);
}

pub fn strnicmp(uc: &mut Emu) {
    let n = uc.arg(2);
    compare(uc, n, true);
}

pub fn strcat(uc: &mut Emu) {
    let d = uc.arg(0);
    let cur = uc.cstr(d, STR_MAX).unwrap_or_default();
    let mut s = uc.cstr(uc.arg(1), STR_MAX).unwrap_or_default();
    s.push(0);
    uc.write(d.wrapping_add(cur.len() as u32), &s);
    uc.ret(d);
}

pub fn atoi(uc: &mut Emu) {
    let raw = uc.cstr(uc.arg(0), 512).unwrap_or_default();
    let s: Vec<u8> = raw
        .iter()
        .copied()
        .skip_while(|c| c.is_ascii_whitespace())
        .collect();
    let mut m: Vec<u8> = Vec::new();
    for &c in &s {

        let sign_ok = (c == b'+' || c == b'-') && m.is_empty();
        if sign_ok || c.is_ascii_digit() {
            m.push(c);
        } else {
            break;
        }
    }
    let v = String::from_utf8_lossy(&m).parse::<i64>().unwrap_or(0);
    uc.ret(v as u32);
}

pub fn atof(uc: &mut Emu) {
    let b = super::xs::atof(&uc.cstr(uc.arg(0), 512).unwrap_or_default()).to_bits();
    let (lo, hi) = (b as u32, (b >> 32) as u32);
    let (r0, r1) = if uc.le() { (lo, hi) } else { (hi, lo) };
    uc.setreg(1, r1);
    uc.ret(r0);
}

pub fn rand(uc: &mut Emu) {
    let st = uc.get_data().rt.rand_state;
    let st = (1103515245u64.wrapping_mul(st as u64).wrapping_add(12345) & 0x7FFF_FFFF) as u32;
    uc.get_data_mut().rt.rand_state = st;
    uc.ret(st);
}
