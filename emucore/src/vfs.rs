
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const OPEN_FAIL: u32 = 0xFFFF_FFFF;

pub const GLUE_PREFIXES: &[&str] = &[
    "dfwsms",
    "dfwmix",
    "cdlist",
    "cwstorecfg",
    "wstore_host",
    "coolbar_list",
    "downinfo3",
];

pub struct Vfs {
    pub root: PathBuf,
    pub base: Option<PathBuf>,
    pub handles: HashMap<u32, File>,

    pub self_path: Option<PathBuf>,
}

pub fn dfwsms3_blob() -> Vec<u8> {
    let mut body = vec![0u8; 0x80];
    let n = (body.len() - 4) as u16;
    body[2..4].copy_from_slice(&n.to_be_bytes());
    body[20] = 0x11;
    stored(&body)
}

fn stored(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in body.chunks(127) {
        out.push(0x80 | chunk.len() as u8);
        out.extend_from_slice(chunk);
    }
    out
}

pub fn downinfo_blob() -> Vec<u8> {
    let name = b"offline";
    let mut body = vec![0u8; 8];
    body.push(name.len() as u8);
    body.extend_from_slice(name);
    body.extend_from_slice(&[0, 0, 0, 0, 1, 1]);
    body.extend_from_slice(&[0u8; 12]);
    body.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0]);
    body.extend_from_slice(&[0u8; 11]);
    body.resize(0x80, 0);
    let n = (body.len() - 4) as u16;
    body[2..4].copy_from_slice(&n.to_be_bytes());
    stored(&body)
}

pub const SELF_PATH: &str = "C:\\.nieche\\self.cbe";
const SELF_NORM: &str = ".nieche/self.cbe";

impl Vfs {

    pub fn detached() -> Vfs {
        Vfs {
            root: PathBuf::from("."),
            base: None,
            handles: HashMap::new(),
            self_path: None,
        }
    }

    pub fn new(root: PathBuf, base: Option<PathBuf>) -> Vfs {
        let _ = std::fs::create_dir_all(&root);
        let base = base.filter(|b| b.is_dir());

        if base.is_none() {
            let _ = std::fs::create_dir_all(root.join(crate::api::fileio::COOLBAR_DIR));
        }
        Vfs {
            root,
            base,
            handles: HashMap::new(),
            self_path: None,
        }
    }

    fn norm(path: &str) -> String {
        let p = path.replace('\\', "/");
        let p = p.trim_start_matches('/');

        let b = p.as_bytes();
        let p = if b.len() > 1 && b[1] == b':' {
            p[2..].trim_start_matches('/')
        } else {
            p
        };
        let mut out: Vec<&str> = Vec::new();
        for comp in p.split('/') {
            match comp {
                "" | "." => {}
                ".." => {
                    out.pop();
                }
                c => out.push(c),
            }
        }
        let rel = out.join("/");
        if cfg!(windows) { win_safe(&rel) } else { rel }
    }

    pub fn host_path(&self, path: &str) -> PathBuf {
        ci_join(&self.root, &self.place(Self::norm(path)))
    }

    fn place(&self, rel: String) -> String {
        use crate::api::fileio::{COOLBAR_DIR, COOLBAR_DIR_QVGA};
        let (head, rest) = rel.split_once('/').unwrap_or((&rel, ""));
        if !head.eq_ignore_ascii_case(COOLBAR_DIR_QVGA) {
            return rel;
        }
        let to = format!("{COOLBAR_DIR}/{rest}");
        if ci_join(&self.root, &rel).is_file() && !ci_join(&self.root, &to).exists() {
            return rel;
        }
        to
    }

    pub fn resolve(&self, path: &str) -> PathBuf {
        let rel = Self::norm(path);
        if rel.eq_ignore_ascii_case(SELF_NORM) {
            if let Some(p) = &self.self_path {
                return p.clone();
            }
        }
        let rel = self.place(rel);
        let over = ci_join(&self.root, &rel);
        if over.exists() {
            return over;
        }
        if let Some(b) = &self.base {
            let p = ci_join(b, &rel);
            if p.exists() {
                return p;
            }
        }
        over
    }

    pub fn is_glue_file(path: &str) -> bool {
        let n = Self::norm(path);
        let base = n.rsplit('/').next().unwrap_or("").to_lowercase();
        GLUE_PREFIXES.iter().any(|p| base.starts_with(p))
    }

    pub fn synth_content(path: &str) -> Option<Vec<u8>> {
        let n = Self::norm(path);
        let base = n.rsplit('/').next().unwrap_or("").to_lowercase();
        if base == "downinfo.dat" || (base.starts_with("downinfo2") && base.ends_with(".dat")) {
            Some(downinfo_blob())
        } else if base == "dfwsmsv3.dat" {
            Some(dfwsms3_blob())
        } else {
            None
        }
    }

    fn free_handle(&self) -> u32 {
        (1..).find(|h| !self.handles.contains_key(h)).unwrap_or(1)
    }

    pub fn open(&mut self, path: &str, mode: &str) -> u32 {
        let m = mode.to_lowercase();
        let m = if m.chars().any(|c| "rwa+".contains(c)) {
            m
        } else {

            "r".to_string()
        };
        let writing = m.contains('w') || m.contains('a') || m.contains('+');
        if Self::norm(path).eq_ignore_ascii_case(SELF_NORM) {

            let Some(p) = self.self_path.clone().filter(|_| !writing) else {
                return OPEN_FAIL;
            };
            let Ok(f) = File::open(p) else { return OPEN_FAIL };
            let h = self.free_handle();
            self.handles.insert(h, f);
            return h;
        }
        let hp = if writing {
            self.host_path(path)
        } else {
            self.resolve(path)
        };

        if path.is_empty() || path.ends_with('\\') || path.ends_with('/') || hp.is_dir() {
            return OPEN_FAIL;
        }

        if writing && !m.contains('w') && !hp.exists() {
            let src = self.resolve(path);
            if src.is_file() {
                mkparent(&hp);
                let _ = std::fs::copy(src, &hp);
            }
        }
        let create = m.contains('w') || m.contains('a');

        let blank = !writing && std::fs::metadata(&hp).is_ok_and(|m| m.len() == 0);
        if !hp.exists() || (blank && Self::synth_content(path).is_some()) {
            let synth = if create { None } else { Self::synth_content(path) };
            if let Some(data) = synth {
                mkparent(&hp);
                let _ = std::fs::write(&hp, data);
            } else if !create && Self::is_glue_file(path) {
                mkparent(&hp);
                let _ = File::create(&hp);
            } else if !create {
                return OPEN_FAIL;
            } else {
                mkparent(&hp);
                let _ = File::create(&hp);
            }
        }
        let mut o = OpenOptions::new();
        let r = if m.contains('w') {

            o.read(true).write(true).truncate(true).create(true).open(&hp)
        } else if m.contains('a') {
            o.read(true).append(true).create(true).open(&hp)
        } else if m.contains('+') {
            o.read(true).write(true).open(&hp)
        } else {
            o.read(true).open(&hp)
        };
        let Ok(f) = r else { return OPEN_FAIL };
        let h = self.free_handle();
        self.handles.insert(h, f);
        h
    }

    pub fn close(&mut self, h: u32) {
        self.handles.remove(&h);
    }

    pub fn exists(&self, path: &str) -> bool {
        self.resolve(path).exists()
    }

    pub fn size(&mut self, h: u32) -> u32 {
        let Some(f) = self.handles.get_mut(&h) else {
            return 0;
        };
        let cur = f.stream_position().unwrap_or(0);
        let n = f.seek(SeekFrom::End(0)).unwrap_or(0);
        let _ = f.seek(SeekFrom::Start(cur));
        n as u32
    }

    pub fn read(&mut self, h: u32, n: usize) -> Vec<u8> {
        let Some(f) = self.handles.get_mut(&h) else {
            return Vec::new();
        };

        let left = f.metadata().map(|m| m.len()).unwrap_or(0).saturating_sub(f.stream_position().unwrap_or(0));
        let mut v = vec![0u8; n.min(left as usize)];
        match f.read(&mut v) {
            Ok(k) => {
                v.truncate(k);
                v
            }
            Err(_) => Vec::new(),
        }
    }

    pub fn write(&mut self, h: u32, data: &[u8]) -> u32 {
        let Some(f) = self.handles.get_mut(&h) else {
            return 0;
        };
        match f.write(data) {
            Ok(k) => k as u32,
            Err(_) => 0,
        }
    }

    pub fn seek(&mut self, h: u32, off: i64, whence: u32) -> u32 {
        let Some(f) = self.handles.get_mut(&h) else {
            return OPEN_FAIL;
        };

        let pos = match whence {
            0 => SeekFrom::Start(off.max(0) as u64),
            1 => SeekFrom::Current(off),
            2 => SeekFrom::End(off),
            _ => return OPEN_FAIL,
        };
        match f.seek(pos) {
            Ok(p) => p as u32,
            Err(_) => OPEN_FAIL,
        }
    }

    pub fn tell(&mut self, h: u32) -> u32 {
        self.handles
            .get_mut(&h)
            .and_then(|f| f.stream_position().ok())
            .unwrap_or(0) as u32
    }

    pub fn truncate(&mut self, h: u32) -> bool {
        let Some(f) = self.handles.get_mut(&h) else {
            return false;
        };
        f.stream_position().is_ok_and(|p| f.set_len(p).is_ok())
    }

    pub fn mkdir(&self, path: &str) -> bool {
        std::fs::create_dir_all(self.host_path(path)).is_ok()
    }

    fn disposable(&self, path: &str) -> Option<PathBuf> {
        let rel = self.place(Self::norm(path)).to_lowercase();
        let keep = format!("{}/", crate::api::fileio::COOLBAR_DIR.to_lowercase());
        let whole = rel.is_empty() || keep.starts_with(&format!("{}/", rel.trim_end_matches('/')));
        (!whole).then(|| self.host_path(path))
    }

    pub fn delete(&self, path: &str) -> bool {
        self.rmdir(path) || self.disposable(path).is_some_and(|p| std::fs::remove_file(p).is_ok())
    }

    pub fn rmdir(&self, path: &str) -> bool {
        self.disposable(path).is_some_and(|p| p.is_dir() && std::fs::remove_dir_all(p).is_ok())
    }

    pub fn rename(&self, path: &str, name: &str) -> bool {
        let old = Self::norm(path);
        let dir = old.rsplit_once('/').map_or("", |t| t.0);
        let new = Self::norm(&format!("{dir}/{name}"));
        let (Some(from), Some(to)) = (self.disposable(&old), self.disposable(&new)) else {
            return false;
        };
        (new.to_lowercase() == old.to_lowercase() || !to.exists()) && std::fs::rename(from, to).is_ok()
    }
}

fn ci_join(base: &Path, rel: &str) -> PathBuf {
    let mut cur = base.to_path_buf();
    let mut parts = rel.split('/').filter(|c| !c.is_empty()).peekable();
    while let Some(comp) = parts.next() {
        let exact = cur.join(comp);
        if exact.exists() {
            cur = exact;
            continue;
        }
        let want = comp.to_lowercase();
        let hit = std::fs::read_dir(&cur).ok().and_then(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name())
                .find(|n| n.to_string_lossy().to_lowercase() == want)
        });
        match hit {
            Some(n) => cur = cur.join(n),
            None => {

                cur = exact;
                for rest in parts {
                    cur = cur.join(rest);
                }
                break;
            }
        }
    }
    cur
}

fn win_safe(rel: &str) -> String {
    rel.chars().map(|c| if c.is_control() || ":*?\"<>|".contains(c) { '_' } else { c }).collect()
}

fn mkparent(p: &Path) {
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn downinfo_blob_matches_python() {
        let want = "ff0000007c00000000076f66666c696e650000000001010000000000000000000000000100000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000008100";
        let got: String = downinfo_blob().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(got, want);
    }

    use super::*;

    #[test]
    fn windows_names_cannot_switch_drives() {
        assert_eq!(win_safe("a/D:evil/b?.txt"), "a/D_evil/b_.txt");
    }

    #[test]
    fn qvga_dir_is_same_place() {
        let tmp = std::env::temp_dir().join(format!("nieche-qvga-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut v = Vfs::new(tmp.clone(), None);

        let h = v.open(".system/MB_MSTAR_WQVGA\\ldj\\a.dat", "w+");
        v.write(h, b"x");
        v.close(h);
        assert!(v.exists("CoolBar_H_QVGA\\ldj\\a.dat"));

        std::fs::create_dir_all(tmp.join("CoolBar_H_QVGA")).unwrap();
        std::fs::write(tmp.join("CoolBar_H_QVGA/old.dat"), b"y").unwrap();
        assert_eq!(v.host_path("CoolBar_H_QVGA\\old.dat"), tmp.join("CoolBar_H_QVGA/old.dat"));
        assert!(v.exists("coolbar_h_qvga\\old.dat"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn norm_clamps_parent_dir() {
        for (raw, want) in [
            ("a/b.dat", "a/b.dat"),
            ("..\\..\\escape.txt", "escape.txt"),
            ("C:\\x\\y", "x/y"),
            ("/abs/p", "abs/p"),
            ("a/./b", "a/b"),
            ("a/../b", "b"),
            ("a/b/../../../../c", "c"),
            ("", ""),
            ("..", ""),
            (".system/MB_MSTAR_WQVGA\\AppStore.CBE", ".system/MB_MSTAR_WQVGA/AppStore.CBE"),
        ] {
            assert_eq!(Vfs::norm(raw), want, "norm({raw:?})");
        }
    }

    #[test]
    fn rename_delete_and_truncate() {
        let tmp = std::env::temp_dir().join(format!("nieche-vfs-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut v = Vfs::new(tmp.clone(), None);
        let put = |v: &mut Vfs, p: &str, b: &[u8]| {
            let h = v.open(p, "w+");
            v.write(h, b);
            v.close(h);
        };
        put(&mut v, "CoolBar_H_QVGA\\a\\new.tmp", b"123456");
        put(&mut v, "CoolBar_H_QVGA\\a\\old.dat", b"old");

        assert!(!v.rename("CoolBar_H_QVGA\\a\\new.tmp", "OLD.dat"));
        assert!(v.delete("CoolBar_H_QVGA\\a\\OLD.DAT"));
        assert!(!v.delete("CoolBar_H_QVGA\\a\\old.dat"), "第二次就没得删了");
        assert!(v.rename("CoolBar_H_QVGA\\a\\new.tmp", "old.dat"));
        assert!(!v.rename("CoolBar_H_QVGA\\a\\new.tmp", "x"), "原来的名字已经没了");
        let h = v.open(".system/MB_MSTAR_WQVGA/a/old.dat", "r+");
        assert_eq!(v.read(h, 9), b"123456");
        v.seek(h, 2, 0);
        assert!(v.truncate(h));
        assert_eq!(v.size(h), 2);
        v.close(h);
        assert!(!v.truncate(h));

        put(&mut v, "down\\1\\x.cbe", b"x");
        for keep in ["", "..\\..", "C:\\", ".system", "CoolBar_H_QVGA\\", ".SYSTEM\\mb_mstar_wqvga"] {
            assert!(!v.rmdir(keep) && !v.delete(keep) && !v.rename(keep, "x"), "{keep:?} 不许动");
        }
        assert!(!v.rename("down\\1\\x.cbe", "..\\..") && !v.rename("down\\1\\x.cbe", ""));
        assert!(v.rename("down\\1\\x.cbe", "X.CBE") && v.exists("down\\1\\x.cbe"), "只换大小写不算撞名");
        assert!(!v.rmdir("down\\1\\x.cbe"), "文件不是目录");
        assert!(v.rmdir("down") && !v.exists("down"));
        assert!(v.exists("CoolBar_H_QVGA\\a\\old.dat"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn write_stays_inside_sandbox() {
        let tmp = std::env::temp_dir().join(format!("nieche-vfs-esc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("fs").join("mod");
        let mut v = Vfs::new(root.clone(), None);

        let h = v.open("..\\..\\escaped.txt", "w+");
        assert_ne!(h, OPEN_FAIL);
        v.write(h, b"x");
        v.close(h);
        assert!(root.join("escaped.txt").exists(), "应落在沙盒里");
        assert!(!tmp.join("escaped.txt").exists(), "不能落到沙盒外面");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn case_insensitive_like_fat() {
        let tmp = std::env::temp_dir().join(format!("nieche-vfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut v = Vfs::new(tmp.clone(), None);

        let h = v.open(".system/MB_MSTAR_WQVGA\\IsLet1.dat", "w+");
        assert_ne!(h, OPEN_FAIL);
        v.write(h, b"save");
        v.close(h);

        assert!(v.exists(".system/MB_MSTAR_WQVGA\\Islet1.dat"), "换大小写要找得到");
        assert!(v.exists(".SYSTEM/mb_mstar_wqvga\\ISLET1.DAT"), "目录层级也要不敏感");

        let h = v.open(".system/MB_MSTAR_WQVGA\\Islet1.dat", "r");
        assert_ne!(h, OPEN_FAIL);
        assert_eq!(v.read(h, 16), b"save");
        v.close(h);

        let h = v.open(".system/MB_MSTAR_WQVGA\\ISLET1.DAT", "w+");
        v.write(h, b"v2");
        v.close(h);
        let n = std::fs::read_dir(tmp.join(".system/MB_MSTAR_WQVGA")).unwrap().count();
        assert_eq!(n, 1, "只差大小写的写入必须落到同一个文件");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
