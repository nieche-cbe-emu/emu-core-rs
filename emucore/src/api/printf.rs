
use crate::machine::{Emu, Mach};

struct Spec {
    minus: bool,
    plus: bool,
    space: bool,
    alt: bool,
    zero: bool,

    width: Option<Option<usize>>,
    prec: Option<Option<usize>>,
    longlong: bool,
    conv: u8,
}

fn match_spec(f: &[u8], at: usize) -> Option<(Spec, usize)> {
    if f.get(at) != Some(&b'%') {
        return None;
    }
    let mut i = at + 1;
    let mut sp = Spec { minus: false, plus: false, space: false, alt: false, zero: false, width: None, prec: None, longlong: false, conv: 0 };
    loop {
        match f.get(i) {
            Some(b'-') => sp.minus = true,
            Some(b'+') => sp.plus = true,
            Some(b' ') => sp.space = true,
            Some(b'#') => sp.alt = true,
            Some(b'0') => sp.zero = true,
            _ => break,
        }
        i += 1;
    }
    let num = |i: &mut usize| -> Option<Option<usize>> {
        if f.get(*i) == Some(&b'*') {
            *i += 1;
            return Some(None);
        }
        let s = *i;
        let mut v = 0usize;
        while let Some(c) = f.get(*i).filter(|c| c.is_ascii_digit()) {
            v = (v * 10 + (c - b'0') as usize).min(1024);
            *i += 1;
        }
        (*i > s).then_some(Some(v))
    };
    sp.width = num(&mut i);
    if f.get(i) == Some(&b'.') {
        i += 1;
        sp.prec = Some(num(&mut i).unwrap_or(Some(0)));
    }
    let mut ls = 0;
    while let Some(c) = f.get(i).filter(|c| matches!(c, b'h' | b'l' | b'L')) {
        ls += (*c == b'l') as i32;
        i += 1;
    }
    sp.longlong = ls >= 2;
    sp.conv = *f.get(i)?;
    b"diouxXeEfgGcsp%".contains(&sp.conv).then_some((sp, i + 1 - at))
}

fn pad(out: &mut Vec<u8>, sign: &[u8], body: &[u8], w: usize, minus: bool, zero: bool) {
    let fill = w.saturating_sub(sign.len() + body.len());
    if !minus && !zero {
        out.resize(out.len() + fill, b' ');
    }
    out.extend_from_slice(sign);
    if !minus && zero {
        out.resize(out.len() + fill, b'0');
    }
    out.extend_from_slice(body);
    if minus {
        out.resize(out.len() + fill, b' ');
    }
}

fn float_body(v: f64, conv: u8, prec: usize, alt: bool) -> String {
    let exp = |v: f64, p: usize| {
        let s = format!("{v:.p$e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let n: i32 = e.parse().unwrap_or(0);
        format!("{m}e{}{:02}", if n < 0 { '-' } else { '+' }, n.abs())
    };
    let s = match conv.to_ascii_lowercase() {
        b'f' => format!("{v:.prec$}"),
        b'e' => exp(v, prec),
        _ => {
            let p = prec.max(1);
            let x = if v == 0.0 { 0 } else { format!("{:.*e}", p - 1, v).split_once('e').and_then(|t| t.1.parse().ok()).unwrap_or(0) };
            let trim = |s: String| if alt || !s.contains('.') { s } else { s.trim_end_matches('0').trim_end_matches('.').to_string() };
            if x < -4 || x >= p as i32 {
                let s = exp(v, p - 1);
                let (m, e) = s.split_once('e').unwrap_or((&s, "+00"));
                format!("{}e{e}", trim(m.to_string()))
            } else {
                trim(format!("{:.*}", (p as i32 - 1 - x).max(0) as usize, v))
            }
        }
    };
    if conv.is_ascii_uppercase() { s.to_uppercase() } else { s }
}

pub fn vm_printf(uc: &Emu, fmt_ptr: u32, argidx: u32) -> Vec<u8> {
    format_with(uc, fmt_ptr, argidx, &|i| uc.arg(i))
}

pub fn vm_vprintf(uc: &Emu, fmt_ptr: u32, ap: u32) -> Vec<u8> {
    let base = ap & !7;
    format_with(uc, fmt_ptr, (ap - base) / 4, &|i| uc.r32(base.wrapping_add(4 * i)))
}

fn format_with(uc: &Emu, fmt_ptr: u32, argidx: u32, arg: &dyn Fn(u32) -> u32) -> Vec<u8> {
    let Some(fmt) = uc.cstr(fmt_ptr, 4096) else {
        return b"<null>".to_vec();
    };
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0usize;
    let mut ai = argidx;
    while i < fmt.len() {
        let Some((sp, len)) = match_spec(&fmt, i) else {
            out.push(fmt[i]);
            i += 1;
            continue;
        };
        i += len;
        if sp.conv == b'%' {
            out.push(b'%');
            continue;
        }
        let mut next = || {
            let v = arg(ai);
            ai += 1;
            v
        };
        let mut minus = sp.minus;
        let w = match sp.width {
            None => 0,
            Some(Some(n)) => n,
            Some(None) => {
                let v = next() as i32;
                minus |= v < 0;
                (v.unsigned_abs() as usize).min(1024)
            }
        };
        let prec = match sp.prec {
            None => None,
            Some(Some(n)) => Some(n),
            Some(None) => usize::try_from(next() as i32).ok().map(|n| n.min(1024)),
        };

        let mut wide = || {
            if ai % 2 != 0 {
                ai += 1;
            }
            let (a, b) = (arg(ai) as u64, arg(ai + 1) as u64);
            ai += 2;
            if uc.le() { b << 32 | a } else { a << 32 | b }
        };
        match sp.conv {
            b's' => {
                let a = arg(ai);
                ai += 1;

                let s = uc.cstr(a, 4096).unwrap_or_else(|| b"<null>".to_vec());
                pad(&mut out, b"", &s[..s.len().min(prec.unwrap_or(usize::MAX))], w, minus, false);
            }
            b'c' => {
                let a = arg(ai);
                ai += 1;
                pad(&mut out, b"", &[a as u8], w, minus, false);
            }
            b'e' | b'E' | b'f' | b'g' | b'G' => {
                let v = f64::from_bits(wide());
                let sign: &[u8] = if v.is_sign_negative() { b"-" } else if sp.plus { b"+" } else if sp.space { b" " } else { b"" };
                let body = float_body(v.abs(), sp.conv, prec.unwrap_or(6), sp.alt);
                pad(&mut out, sign, body.as_bytes(), w, minus, sp.zero && v.is_finite());
            }
            c => {
                let signed = matches!(c, b'd' | b'i');
                let (neg, mag) = if sp.longlong {
                    let v = wide();
                    if signed { ((v as i64) < 0, (v as i64).unsigned_abs()) } else { (false, v) }
                } else {
                    let v = arg(ai);
                    ai += 1;
                    if signed { ((v as i32) < 0, (v as i32).unsigned_abs() as u64) } else { (false, v as u64) }
                };
                let mut body = match c {
                    b'x' => format!("{mag:x}"),
                    b'X' => format!("{mag:X}"),
                    b'o' => format!("{mag:o}"),
                    b'p' => format!("{mag:08x}"),
                    _ => mag.to_string(),
                };
                if let Some(p) = prec {
                    if p == 0 && mag == 0 {
                        body.clear();
                    }
                    body = "0".repeat(p.saturating_sub(body.len())) + &body;
                }
                let sign: &[u8] = match c {
                    b'd' | b'i' if neg => b"-",
                    b'd' | b'i' if sp.plus => b"+",
                    b'd' | b'i' if sp.space => b" ",
                    b'p' => b"0x",
                    b'x' if sp.alt && mag != 0 => b"0x",
                    b'X' if sp.alt && mag != 0 => b"0X",
                    b'o' if sp.alt => b"0",
                    _ => b"",
                };
                pad(&mut out, sign, body.as_bytes(), w, minus, sp.zero && prec.is_none());
            }
        }
    }
    out
}

pub fn sprintf(uc: &mut Emu) {
    let s = vm_printf(uc, uc.arg(1), 2);
    let dst = uc.arg(0);
    let mut v = s.clone();
    v.push(0);
    uc.write(dst, &v);
    uc.ret(s.len() as u32);
}

pub fn vsprintf(uc: &mut Emu) {
    let (dst, fmt, ap) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let mut v = vm_vprintf(uc, fmt, ap);
    let n = v.len() as u32;
    v.push(0);
    uc.write(dst, &v);
    uc.ret(n);
}

pub fn printf(uc: &mut Emu) {
    let s = vm_printf(uc, uc.arg(0), 1);
    let msg = String::from_utf8_lossy(&s).trim_end().to_string();
    uc.get_data_mut().rt.logs.push(msg);
    uc.ret(s.len() as u32);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(f: &str, v: i64) -> String {
        let (sp, n) = match_spec(f.as_bytes(), 0).unwrap();
        assert_eq!(n, f.len());
        let mut o = Vec::new();
        let w = sp.width.flatten().unwrap_or(0);
        pad(&mut o, if v < 0 { b"-" } else { b"" }, v.unsigned_abs().to_string().as_bytes(), w, sp.minus, sp.zero);
        String::from_utf8(o).unwrap()
    }

    #[test]
    fn widths() {
        assert_eq!(int("%02d", 1), "01");
        assert_eq!(int("%04d", -7), "-007");
        assert_eq!(int("%4d", 12), "  12");
        assert_eq!(int("%-4d", 12), "12  ");
        assert!(match_spec(b"%q", 0).is_none());
    }

    #[test]
    fn floats() {
        assert_eq!(float_body(3.14159, b'f', 2, false), "3.14");
        assert_eq!(float_body(1234.5, b'e', 2, false), "1.23e+03");
        assert_eq!(float_body(0.5, b'g', 6, false), "0.5");
        assert_eq!(float_body(1e10, b'g', 6, false), "1e+10");
    }
}
