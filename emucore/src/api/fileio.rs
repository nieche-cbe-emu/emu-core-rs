
use crate::machine::{Emu, Mach};
use crate::vfs::OPEN_FAIL;

pub const COOLBAR_DIR: &str = ".system/MB_MSTAR_WQVGA";

pub const COOLBAR_DIR_QVGA: &str = "CoolBar_H_QVGA";

pub fn coolbar_dir_of(uc: &Emu) -> &'static str {
    if uc.get_data().fixed_base { COOLBAR_DIR_QVGA } else { COOLBAR_DIR }
}

pub const WSTR_MAX: usize = 0x10000;

pub fn wstr(uc: &Emu, addr: u32, maxlen: usize) -> String {
    if addr == 0 {
        return String::new();
    }
    let mut out = String::new();
    for i in 0..maxlen {
        let c = uc.r16(addr + (i as u32) * 2);
        if c == 0 {
            break;
        }
        out.push(char::from_u32(c as u32).unwrap_or('?'));
    }
    out
}

pub fn wwrite(uc: &mut Emu, addr: u32, s: &str) -> u32 {
    let le = uc.le();
    let mut b = Vec::new();
    let mut n = 0u32;
    for ch in s.chars() {
        let v = ch as u32 as u16;
        b.extend_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        n += 1;
    }
    b.extend_from_slice(&[0, 0]);
    uc.write(addr, &b);
    n
}

fn open_mode(uc: &Emu, p: u32) -> String {
    if p == 0 {
        return "r".into();
    }
    let raw = uc.cstr(p, 8).unwrap_or_default();
    let m: String = raw.iter().map(|&c| c as char).collect();
    if m.chars().any(|c| "rwa".contains(c)) {
        return m;
    }

    let w = wstr(uc, p, 8);
    if w.chars().any(|c| "rwa".contains(c)) {
        w
    } else {
        "r".into()
    }
}

pub fn file_open(uc: &mut Emu) {
    let path = wstr(uc, uc.arg(1), 260);
    let mode = open_mode(uc, uc.arg(2));
    let h = uc.get_data_mut().rt.vfs.open(&path, &mode);
    uc.ret(h);
}

pub fn file_close(uc: &mut Emu) {
    let h = uc.arg(0);
    uc.get_data_mut().rt.vfs.close(h);
    uc.ret(0);
}

pub fn file_exist(uc: &mut Emu) {
    let path = wstr(uc, uc.arg(1), 260);
    let ok = uc.get_data().rt.vfs.exists(&path);
    uc.ret(u32::from(ok));
}

pub fn file_size(uc: &mut Emu) {
    let h = uc.arg(0);
    let n = uc.get_data_mut().rt.vfs.size(h);
    uc.ret(n);
}

pub fn file_read(uc: &mut Emu) {
    let (buf, size, h) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let d = uc.get_data_mut().rt.vfs.read(h, size as usize);
    if buf != 0 && !d.is_empty() {
        uc.write(buf, &d);
    }
    uc.ret(d.len() as u32);
}

pub fn file_write(uc: &mut Emu) {
    let (buf, n, h) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let Ok(data) = uc.read_guest(buf, n as usize) else {
        uc.ret(0);
        return;
    };
    let k = uc.get_data_mut().rt.vfs.write(h, &data);
    uc.ret(k);
}

pub fn file_seek(uc: &mut Emu) {
    let (h, off, whence) = (uc.arg(0), uc.arg(1) as i32 as i64, uc.arg(2));
    let ok = uc.get_data_mut().rt.vfs.seek(h, off, whence) != OPEN_FAIL;
    uc.ret(if ok { 1 } else { OPEN_FAIL });
}

pub fn file_truncate(uc: &mut Emu) {
    let h = uc.arg(0);
    let ok = uc.get_data_mut().rt.vfs.truncate(h);
    uc.ret(if ok { 1 } else { OPEN_FAIL });
}

pub fn file_tell(uc: &mut Emu) {
    let h = uc.arg(0);
    let r = uc.get_data_mut().rt.vfs.tell(h);
    uc.ret(r);
}

fn status(uc: &mut Emu, ok: bool, err: i32) {
    uc.ret(if ok { 0 } else { err as u32 });
}

pub fn file_mkdir(uc: &mut Emu) {
    let path = wstr(uc, uc.arg(1), 260);
    let vfs = &uc.get_data().rt.vfs;
    let ok = !vfs.exists(&path) && vfs.mkdir(&path);
    status(uc, ok, -4);
}

pub fn file_rmdir(uc: &mut Emu) {
    let path = wstr(uc, uc.arg(1), 260);
    let ok = uc.get_data().rt.vfs.rmdir(&path);
    status(uc, ok, -2);
}

pub fn file_rename(uc: &mut Emu) {
    let (path, name) = (wstr(uc, uc.arg(1), 260), wstr(uc, uc.arg(2), 260));
    let ok = uc.get_data().rt.vfs.rename(&path, &name);
    status(uc, ok, -3);
}

pub fn filename_from_path(uc: &mut Emu) {
    let path = wstr(uc, uc.arg(0), 260);
    let (keep, max, out) = (uc.arg(1) & 0xFF != 0, uc.arg(2) as u16 as usize, uc.arg(3));
    let name = path.rsplit(['\\', '/']).next().unwrap_or("");
    let name = match name.rsplit_once('.') {
        Some((stem, _)) if !keep => stem,
        _ => name,
    };
    let s: String = name.chars().take(max).collect();
    if out != 0 {
        wwrite(uc, out, &s);
    }
    uc.ret(0);
}

pub fn coolbar_dir(uc: &mut Emu) {
    let out = uc.arg(0);
    let dir = coolbar_dir_of(uc);
    let n = wwrite(uc, out, dir);
    uc.ret(n * 2);
}

pub fn sdcard(uc: &mut Emu) {
    uc.ret(1);
}

pub fn cdown_str(uc: &mut Emu) {
    let p = uc.arg(0);
    if p != 0 {
        uc.write(p, &[0]);
    }
    uc.ret(0);
}

pub fn ucs2_strlen(uc: &mut Emu) {
    let n = wstr(uc, uc.arg(0), WSTR_MAX).chars().count() as u32;
    uc.ret(n);
}

pub fn ucs2_strcpy(uc: &mut Emu) {
    let s = wstr(uc, uc.arg(1), WSTR_MAX);
    let d = uc.arg(0);
    wwrite(uc, d, &s);
    uc.ret(d);
}

pub fn ucs2_strcat(uc: &mut Emu) {
    let d = uc.arg(0);
    let cur = wstr(uc, d, WSTR_MAX);
    let s = wstr(uc, uc.arg(1), WSTR_MAX);
    let at = d.wrapping_add(cur.chars().count() as u32 * 2);
    wwrite(uc, at, &s);
    uc.ret(d);
}

fn ucs2_cmp(uc: &mut Emu, n: u32, fold: bool) {
    let (a, b) = (uc.arg(0), uc.arg(1));
    let low = |c: u16| if fold && (0x41..=0x5A).contains(&c) { c + 32 } else { c };
    let mut d = 0;
    for i in 0..n.min(WSTR_MAX as u32) {
        let (x, y) = (low(uc.r16(a + 2 * i)), low(uc.r16(b + 2 * i)));
        d = i32::from(x) - i32::from(y);
        if d != 0 || x == 0 {
            break;
        }
    }
    uc.ret(d as u32);
}

pub fn ucs2_strncmp(uc: &mut Emu) {
    let n = uc.arg(2);
    ucs2_cmp(uc, n, false);
}

pub fn ucs2_strcmp(uc: &mut Emu) {
    ucs2_cmp(uc, u32::MAX, false);
}

pub fn ucs2_stricmp(uc: &mut Emu) {
    ucs2_cmp(uc, u32::MAX, true);
}

pub fn expand_strncpy(uc: &mut Emu) {
    let (d, n) = (uc.arg(0), (uc.arg(2) as usize).min(WSTR_MAX));
    let mut raw = uc.cstr(uc.arg(1), n).unwrap_or_default();
    raw.resize(n, 0);
    for (i, c) in raw.into_iter().enumerate() {
        uc.w16(d + 2 * i as u32, u16::from(c));
    }
    uc.ret(d);
}

pub fn expand_strcpy(uc: &mut Emu) {
    let raw = uc.cstr(uc.arg(1), WSTR_MAX).unwrap_or_default();
    let s: String = raw.iter().map(|&c| c as char).collect();
    let d = uc.arg(0);
    wwrite(uc, d, &s);
    uc.ret(d);
}

pub fn gb2ucs2(uc: &mut Emu) {
    let raw = uc.cstr(uc.arg(0), WSTR_MAX).unwrap_or_default();
    let s = crate::api::text::gb18030_decode(&raw);
    let n = uc.arg(2) as usize;
    let n = if n == 0 { s.chars().count() + 1 } else { n };
    let s: String = s.chars().take(n.saturating_sub(1)).collect();
    let out = uc.arg(1);
    let k = wwrite(uc, out, &s);
    uc.ret(k);
}

pub fn ucs2_bytes(uc: &Emu, addr: u32) -> Vec<u8> {
    crate::api::text::gb18030_encode(&wstr(uc, addr, 4096))
}

pub fn ucs2_width(uc: &mut Emu) {
    let b = ucs2_bytes(uc, uc.arg(0));
    let w = match uc.get_data_mut().rt.font_data.as_mut() {
        Some(f) => f.measure(&b),
        None => 8 * b.len() as u32,
    };
    uc.ret(w);
}

pub fn draw_ucs2(uc: &mut Emu) {
    let b = ucs2_bytes(uc, uc.arg(0));
    let (x, y, c) = (uc.arg(1) as i32, uc.arg(2) as i32, uc.arg(3) as u16);
    crate::api::text::draw_bytes(uc, &b, x, y, c, 0);
    uc.ret(0);
}

fn glob_match(pat: &str, name: &str) -> bool {
    let p: Vec<char> = pat.to_lowercase().chars().collect();
    let s: Vec<char> = name.to_lowercase().chars().collect();

    let (mut i, mut j, mut star) = (0usize, 0usize, None);
    while j < s.len() {
        match p.get(i) {
            Some('*') => {
                star = Some((i, j));
                i += 1;
            }
            Some(&c) if c == '?' || c == s[j] => {
                i += 1;
                j += 1;
            }
            _ => {
                let Some((a, b)) = star else { return false };
                star = Some((a, b + 1));
                i = a + 1;
                j = b + 1;
            }
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

fn find_matches(uc: &Emu, path: &str, pattern: &str) -> Vec<String> {
    let root = uc.get_data().rt.vfs.resolve(path);
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    let pat = if pattern.trim().is_empty() {
        "*"
    } else {
        pattern.trim()
    };
    names.into_iter().filter(|n| glob_match(pat, n)).collect()
}

pub fn find_first(uc: &mut Emu) {
    let path = wstr(uc, uc.arg(1), 260);
    let pattern = wstr(uc, uc.arg(2), 64);
    let out = uc.arg(3);
    let mut names = find_matches(uc, &path, &pattern);
    if names.is_empty() {
        uc.ret(OPEN_FAIL);
        return;
    }
    let first = names.remove(0);
    if out != 0 {
        wwrite(uc, out, &first);
    }
    let h = {
        let d = &mut uc.get_data_mut().rt;
        let h = d.next_find;
        d.next_find += 1;
        d.finds.insert(h, names);
        h
    };
    uc.ret(h);
}

pub fn find_next(uc: &mut Emu) {
    let h = uc.arg(1);
    let out = uc.arg(3);
    let next = {
        let d = &mut uc.get_data_mut().rt;
        match d.finds.get_mut(&h) {
            Some(v) if !v.is_empty() => Some(v.remove(0)),
            _ => None,
        }
    };
    match next {
        Some(n) => {
            if out != 0 {
                wwrite(uc, out, &n);
            }
            uc.ret(1);
        }
        None => uc.ret(OPEN_FAIL),
    }
}

pub fn find_close(uc: &mut Emu) {
    let h = uc.arg(0);
    uc.get_data_mut().rt.finds.remove(&h);
    uc.ret(0);
}

pub fn file_delete(uc: &mut Emu) {
    let path = wstr(uc, uc.arg(1), 260);
    let ok = uc.get_data().rt.vfs.delete(&path);
    status(uc, ok, -3);
}

pub fn sys_sleep(uc: &mut Emu) {
    let n = uc.arg(0) as u64;
    uc.get_data_mut().rt.tick += n;
    uc.ret(0);
}

pub fn ucs2gb(uc: &mut Emu) {
    let s = crate::api::text::gb18030_encode(&wstr(uc, uc.arg(0), WSTR_MAX));
    let n = uc.arg(2) as usize;
    let n = if n == 0 { s.len() + 1 } else { n };
    let s = &s[..s.len().min(n.saturating_sub(1))];
    let mut v = s.to_vec();
    v.push(0);
    uc.write(uc.arg(1), &v);
    uc.ret(s.len() as u32);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::tests::{blank_machine, words};
    use crate::vfs::Vfs;

    fn w(uc: &mut Emu, s: &str) -> u32 {
        let p = words(uc, &vec![0; s.len() / 2 + 1]);
        wwrite(uc, p, s);
        p
    }

    fn call(uc: &mut Emu, f: fn(&mut Emu), args: &[u32]) -> i32 {
        for (i, &v) in args.iter().enumerate() {
            uc.setreg(i as u32, v);
        }
        f(uc);
        uc.reg(0) as i32
    }

    #[test]
    fn results_follow_the_firmware() {
        let tmp = std::env::temp_dir().join(format!("nieche-fileio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut uc = blank_machine();
        uc.get_data_mut().rt.vfs = Vfs::new(tmp.clone(), None);
        let (dir, a, b, none) = (w(&mut uc, "d"), w(&mut uc, "d\\a.txt"), w(&mut uc, "d\\b.txt"), w(&mut uc, "d\\c.txt"));
        let (mode, name) = (words(&mut uc, &[0x2B77]), w(&mut uc, "c.txt"));

        assert_eq!(call(&mut uc, file_mkdir, &[2, dir]), 0);
        assert_eq!(call(&mut uc, file_mkdir, &[2, dir]), -4, "已经有了");
        for p in [a, b] {
            let h = call(&mut uc, file_open, &[2, p, mode]) as u32;
            let n = call(&mut uc, file_write, &[a, 8, h]);
            assert_eq!(n, 8);
            assert_eq!(call(&mut uc, file_seek, &[h, 0, 0]), 1, "回到开头也是 1，不是位置 0");
            assert_eq!(call(&mut uc, file_seek, &[h, 0, 9]), -1);
            assert_eq!(call(&mut uc, file_seek, &[h, 4, 0]), 1);
            assert_eq!(call(&mut uc, file_truncate, &[h]), 1);
            assert_eq!(call(&mut uc, file_size, &[h]), 4);
            call(&mut uc, file_close, &[h]);
            assert_eq!(call(&mut uc, file_truncate, &[h]), -1);
        }

        let (pat, out) = (w(&mut uc, "*.TXT"), words(&mut uc, &[0; 64]));
        let h = call(&mut uc, find_first, &[2, dir, pat, out]);
        assert!(h >= 0);
        assert_eq!(wstr(&uc, out, 64), "a.txt");
        assert_eq!(call(&mut uc, find_next, &[2, h as u32, pat, out]), 1);
        assert_eq!(wstr(&uc, out, 64), "b.txt");
        assert_eq!(call(&mut uc, find_next, &[2, h as u32, pat, out]), -1);

        assert_eq!(call(&mut uc, file_rename, &[2, a, name]), 0);
        assert_eq!(call(&mut uc, file_rename, &[2, a, name]), -3);
        assert_eq!((call(&mut uc, file_exist, &[2, a]), call(&mut uc, file_exist, &[2, none])), (0, 1));
        assert_eq!(call(&mut uc, file_delete, &[2, none]), 0);
        assert_eq!(call(&mut uc, file_delete, &[2, none]), -3);
        assert_eq!(call(&mut uc, file_rmdir, &[2, dir]), 0);
        assert_eq!(call(&mut uc, file_rmdir, &[2, dir]), -2);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn names_and_compares() {
        let mut uc = blank_machine();
        let (p, out) = (w(&mut uc, "eBook\\第一章.a.txt"), words(&mut uc, &[0; 16]));
        for (keep, max, want) in [(1, 64, "第一章.a.txt"), (0, 64, "第一章.a"), (0, 2, "第一")] {
            call(&mut uc, filename_from_path, &[p, keep, max, out]);
            assert_eq!(wstr(&uc, out, 64), want);
        }
        let (x, y) = (w(&mut uc, "abC"), w(&mut uc, "ABD"));
        assert_eq!(call(&mut uc, ucs2_strcmp, &[x, y]), 32);
        assert_eq!(call(&mut uc, ucs2_stricmp, &[x, y]), -1);
        assert_eq!(call(&mut uc, ucs2_strncmp, &[x, y, 0]), 0);
        let src = words(&mut uc, &[u32::from_le_bytes(*b"ab\0z")]);
        uc.write(out, &[0xFF; 12]);
        call(&mut uc, expand_strncpy, &[out, src, 4]);
        let v: Vec<u16> = (0..5).map(|i| uc.r16(out + 2 * i)).collect();
        assert_eq!(v, [0x61, 0x62, 0, 0, 0xFFFF], "正好写 4 个");
    }

    #[test]
    fn globs() {
        for (p, s, want) in [
            ("*", "", true),
            ("*.cbe", "A.CBE", true),
            ("*.cbe", "a.cbe.bak", false),
            ("a?c*", "abcdef", true),
            ("a*b*c", "a-b-b-c", true),
            ("a*b*c", "a-b-b", false),
            ("", "x", false),
        ] {
            assert_eq!(glob_match(p, s), want, "{p} {s}");
        }
        let t = std::time::Instant::now();
        assert!(!glob_match(&"*a".repeat(31), &"a".repeat(30)));
        assert!(t.elapsed().as_millis() < 50);
    }
}
