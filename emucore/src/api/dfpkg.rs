
use crate::machine::{Emu, Mach};
use crate::mem::layout::{STACK_BASE, STACK_SIZE};
use crate::runtime;

pub mod off {
    pub const IS_LOADED: u32 = 0x00;
    pub const PACKAGE_NAME: u32 = 0x04;
    pub const FILE_NUM: u32 = 0x08;
    pub const SUB_PACKAGE_NUM: u32 = 0x0a;
    pub const FILE_NAME_TABLE: u32 = 0x0c;
    pub const FILE_OFFSET_TABLE: u32 = 0x10;
    pub const FILE_DATA: u32 = 0x18;
    pub const SUB_DATA_PACKAGE: u32 = 0x1c;
    pub const IS_MOMENT_READ: u32 = 0x54;
    pub const FILE: u32 = 0x5c;
    pub const DATA_SIZE: u32 = 0x60;
    pub const TXT_FILE_DATA: u32 = 0x64;
}

pub fn latin1(raw: &[u8]) -> String {
    raw.iter().map(|&c| c as char).collect()
}

pub fn latin1_bytes(s: &str) -> Vec<u8> {
    s.chars().map(|c| c as u32 as u8).collect()
}

const METHODS: &[(u32, &str, crate::machine::ApiFn)] = &[
    (0x20, "DP_LoadPackage", dp_load),
    (0x24, "DP_ReleasePackage", dp_release),
    (0x28, "DP_LoadFromTResource", dp_load_tres),
    (0x2c, "DP_LoadFormTCard", dp_load),
    (0x30, "DP_DoLoading", dp_noop),
    (0x34, "DP_LocateDataPackage", dp_locate),
    (0x38, "DP_GetFile", dp_get_file),
    (0x3c, "DP_GetFileByID", dp_get_by_id),
    (0x40, "DP_GetFileNameByID", dp_name_by_id),
    (0x44, "DP_GetFileID", dp_file_id),
    (0x48, "DP_ShowFileList", dp_noop),
    (0x4c, "DP_LoadFormTCardEx", dp_load),
    (0x50, "DF_DataPackage_InitTxt", dp_noop),
];

pub const DP_SIZE_OLD: u32 = 0x4c;
pub const DP_SIZE_STACK: u32 = 0x50;

fn dp_size(uc: &Emu, pkg: u32) -> u32 {
    let rt = &uc.get_data().rt;
    if rt.gamelib_v3 {
        DP_SIZE_OLD
    } else {
        rt.dp_sizes.get(&pkg).copied().unwrap_or(0x6c)
    }
}

fn dp_size_for(uc: &Emu, pkg: u32) -> u32 {
    let rt = &uc.get_data().rt;
    if rt.gamelib_v3 {
        return DP_SIZE_OLD;
    }

    if (STACK_BASE..STACK_BASE + STACK_SIZE).contains(&pkg) {
        return DP_SIZE_STACK;
    }
    let lo = pkg.wrapping_add(DP_SIZE_OLD);
    let w = &rt.ro_words;
    let i = w.partition_point(|&x| x < lo);
    if i < w.len() && w[i] < pkg.wrapping_add(0x6c) {
        DP_SIZE_OLD
    } else {
        0x6c
    }
}

pub fn init_df_datapackage(uc: &mut Emu) {
    let pkg = uc.arg(0);
    let nsub = (uc.arg(1) & 0xFFFF) as u32;
    if pkg == 0 {
        uc.ret(0);
        return;
    }
    let size = dp_size_for(uc, pkg);
    uc.get_data_mut().rt.dp_sizes.insert(pkg, size);
    for o in [0x04u32, 0x0c, 0x10, 0x18, 0x1c, 0x64] {
        if o < size {
            uc.w32(pkg + o, 0);
        }
    }
    uc.w32(pkg + off::FILE_NUM, 0);
    uc.write(pkg + off::IS_LOADED, &[1]);
    if off::FILE < size {
        uc.write(pkg + off::IS_MOMENT_READ, &[0]);
        uc.w32(pkg + off::FILE, 0xFFFF_FFFF);
    }
    let n = nsub.max(1) * 4;
    let subs = uc
        .get_data_mut()
        .heap
        .alloc(n, "subDataPackage", false)
        .unwrap_or(0);
    if subs != 0 {
        crate::api::fill(uc, subs, 0, n);
    }
    uc.w32(pkg + off::SUB_DATA_PACKAGE, subs);
    {
        let w = &mut uc.get_data_mut().rt.pkg_wanted;
        match w.iter_mut().find(|(k, _)| *k == pkg) {
            Some(e) => e.1.clear(),
            None => w.push((pkg, Vec::new())),
        }
    }

    uc.w16(pkg + off::SUB_PACKAGE_NUM, 0);
    uc.get_data_mut().rt.dp_caps.insert(pkg, nsub);
    for &(o, name, f) in METHODS {
        if o < size {
            if o == 0x44 && (uc.get_data().rt.gamelib_v3 || size == DP_SIZE_STACK) {
                reserve_full_path(uc, pkg + o);
            }
            runtime::install(uc, pkg + o, name, f);
        }
    }
    uc.ret(pkg);
}

const FULL_PATH_GAP: u32 = 0x34;

fn reserve_full_path(uc: &mut Emu, field: u32) {
    if uc.get_data().rt.installed.contains_key(&(field, "DP_GetFileID")) {
        return;
    }
    crate::machine::new_trap(uc, "dfDataPackageGetFullPath", Some(dp_full_path));
    for _ in 0..FULL_PATH_GAP / 4 - 1 {
        crate::machine::new_trap(uc, "dp_pad", None);
    }
}

fn dp_full_path(uc: &mut Emu) {
    let mut buf = uc.get_data().rt.dp_full_path;
    if buf == 0 {
        buf = uc
            .get_data_mut()
            .heap
            .alloc(0x204, "dfDataPackageGetFullPath", false)
            .unwrap_or(0);
        if buf != 0 {
            crate::api::fill(uc, buf, 0, 0x200);
            let le = uc.get_data().le;
            for (i, ch) in crate::vfs::SELF_PATH.encode_utf16().enumerate() {
                let b = if le { ch.to_le_bytes() } else { ch.to_be_bytes() };
                uc.write(buf + 2 * i as u32, &b);
            }
            let ro = uc.get_data().rt.res_off;
            uc.w32(buf + 0x200, ro);
            uc.get_data_mut().rt.dp_full_path = buf;
        }
    }
    uc.ret(buf);
}

fn pick_entries(uc: &Emu, names: &[String]) -> (String, Vec<(String, Vec<u8>)>) {
    let rt = &uc.get_data().rt;
    let root = rt.packages.iter().find(|(k, _)| k.is_empty());
    let mut subs: Vec<&(String, cbelib::ResArchive)> = Vec::new();
    for name in names {
        if name.is_empty() || rt.packages.is_empty() {
            continue;
        }
        let mut hit = rt.packages.iter().find(|(k, _)| k == name);
        if hit.is_none() {
            let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
            hit = rt
                .packages
                .iter()
                .find(|(k, _)| !k.is_empty() && (k == base || k.eq_ignore_ascii_case(base)));
        }
        if let Some(h) = hit {
            if !h.0.is_empty() && !subs.iter().any(|s| s.0 == h.0) {
                subs.push(h);
            }
        }
    }
    let flat = |a: &cbelib::ResArchive| -> Vec<(String, Vec<u8>)> {
        a.entries
            .iter()
            .map(|e| (e.name.clone(), e.data.clone()))
            .collect()
    };
    if subs.is_empty() {
        return match root {
            Some((_, r)) => ("<root>".to_string(), flat(r)),
            None => (
                "<res>".to_string(),
                rt.res
                    .as_ref()
                    .or(rt.icons.as_ref())
                    .map(flat)
                    .unwrap_or_default(),
            ),
        };
    }
    if root.is_none() && subs.len() == 1 {
        return (format!("<sub>{}", subs[0].0), flat(&subs[0].1));
    }
    let mut ents: Vec<(String, Vec<u8>)> = Vec::new();
    let mut pos: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let parts = root.into_iter().chain(subs.iter().copied());
    for (_, a) in parts {
        for e in &a.entries {
            match pos.get(&e.name) {
                Some(&i) => ents[i] = (e.name.clone(), e.data.clone()),
                None => {
                    pos.insert(e.name.clone(), ents.len());
                    ents.push((e.name.clone(), e.data.clone()));
                }
            }
        }
    }
    let key: Vec<&str> = subs.iter().map(|s| s.0.as_str()).collect();
    (format!("<comb>{}", key.join("|")), ents)
}

fn materialize(uc: &mut Emu, pkg: u32, key: &str, ents: &[(String, Vec<u8>)]) -> u32 {
    let n = ents.len() as u32;
    let cached = uc.get_data().rt.dp_cache.get(key).copied();
    let (names_tbl, offs_tbl, data_p, total) = match cached {
        Some(v) => v,
        None => {
            let blob: Vec<u8> = ents.iter().flat_map(|(_, d)| d.iter().copied()).collect();
            let data_p = uc
                .get_data_mut()
                .heap
                .alloc(blob.len().max(1) as u32, "dp_fileData", false)
                .unwrap_or(0);
            if data_p != 0 && !blob.is_empty() {
                uc.write(data_p, &blob);
            }
            let names_tbl = uc
                .get_data_mut()
                .heap
                .alloc((n.max(1)) * 4, "dp_names", false)
                .unwrap_or(0);
            let offs_tbl = uc
                .get_data_mut()
                .heap
                .alloc((n + 1) * 4, "dp_offsets", false)
                .unwrap_or(0);
            let mut cur = 0u32;
            for (i, (nm, d)) in ents.iter().enumerate() {
                let bytes = latin1_bytes(nm);
                let p = uc
                    .get_data_mut()
                    .heap
                    .alloc(bytes.len() as u32 + 1, "dp_name", false)
                    .unwrap_or(0);
                if p != 0 {
                    let mut v = bytes.to_vec();
                    v.push(0);
                    uc.write(p, &v);
                }
                uc.w32(names_tbl + i as u32 * 4, p);
                uc.w32(offs_tbl + i as u32 * 4, cur);
                cur += d.len() as u32;
            }
            uc.w32(offs_tbl + n * 4, cur);
            let v = (names_tbl, offs_tbl, data_p, cur);
            if std::env::var("DPDBG").is_ok() {
                eprintln!("MAT\t{key}\t{n}\t{data_p:#x}");
            }
            uc.get_data_mut().rt.dp_cache.insert(key.to_string(), v);
            v
        }
    };
    uc.w16(pkg + off::FILE_NUM, n as u16);
    uc.w32(pkg + off::FILE_NAME_TABLE, names_tbl);
    uc.w32(pkg + off::FILE_OFFSET_TABLE, offs_tbl);
    uc.w32(pkg + off::FILE_DATA, data_p);
    if off::DATA_SIZE < dp_size(uc, pkg) {
        uc.w32(pkg + off::DATA_SIZE, total);
    }
    uc.write(pkg + off::IS_LOADED, &[1]);
    n
}

fn registered(uc: &Emu, pkg: u32) -> Vec<String> {
    uc.get_data()
        .rt
        .pkg_wanted
        .iter()
        .find(|(k, _)| *k == pkg)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

fn mount(uc: &mut Emu, pkg: u32, names: &[String]) {
    let (key, ents) = pick_entries(uc, names);
    materialize(uc, pkg, &key, &ents);
    set_pkg_entries(uc, pkg, &ents);
}

pub fn dp_load(uc: &mut Emu) {
    let pkg = uc.arg(0);
    let nameptr = uc.arg(1);
    let raw = uc.cstr(nameptr, 256).unwrap_or_default();
    let name = latin1(&raw);
    if !name.is_empty() {
        let w = &mut uc.get_data_mut().rt.pkg_wanted;
        match w.iter_mut().find(|(k, _)| *k == pkg) {
            Some(e) => {
                if !e.1.contains(&name) {
                    e.1.push(name.clone());
                }
            }
            None => w.push((pkg, vec![name.clone()])),
        }
    }
    let names = if name.is_empty() { Vec::new() } else { registered(uc, pkg) };
    mount(uc, pkg, &names);
    uc.w32(pkg + off::PACKAGE_NAME, nameptr);
    if !name.is_empty() {
        attach_sub(uc, pkg, &name);
    }
    uc.ret(0);
}

const SUB_SIZE: u32 = 0x6c;
const SUB_FILE_ID_TABLE: u32 = 0x14;

fn sub_name(uc: &Emu, sub: u32) -> String {
    let raw = uc.cstr(uc.r32(sub + off::PACKAGE_NAME), 256).unwrap_or_default();
    latin1(&raw)
}

fn sub_archive(uc: &Emu, name: &str) -> Option<(String, Vec<(String, Vec<u8>)>)> {
    let rt = &uc.get_data().rt;
    let mut hit = rt.packages.iter().find(|(k, _)| k == name);
    if hit.is_none() {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        hit = rt
            .packages
            .iter()
            .find(|(k, _)| !k.is_empty() && (k == base || k.eq_ignore_ascii_case(base)));
    }
    let (k, a) = hit.filter(|(k, _)| !k.is_empty())?;
    let ents = a.entries.iter().map(|e| (e.name.clone(), e.data.clone())).collect();
    Some((k.clone(), ents))
}

fn attach_sub(uc: &mut Emu, pkg: u32, name: &str) {
    let Some(&cap) = uc.get_data().rt.dp_caps.get(&pkg) else { return };
    let arr = uc.r32(pkg + off::SUB_DATA_PACKAGE);
    if arr == 0 || cap == 0 {
        return;
    }
    let n = (uc.r16(pkg + off::SUB_PACKAGE_NUM) as u32).min(cap);

    if (0..n).any(|i| {
        let q = uc.r32(arr + 4 * i);
        q != 0 && sub_name(uc, q) == name
    }) {
        return;
    }
    let Some(i) = (0..n).find(|&i| uc.r32(arr + 4 * i) == 0).or((n < cap).then_some(n)) else {
        return;
    };

    let used: Vec<u8> = (0..n)
        .map(|k| uc.r32(arr + 4 * k))
        .filter(|&q| q != 0)
        .map(|q| uc.r8(q + 1))
        .collect();
    let index = (2u8..=255).find(|v| !used.contains(v)).unwrap_or(0);
    let Ok(sub) = uc.get_data_mut().heap.alloc(SUB_SIZE, "subDataPackageObj", false) else {
        return;
    };
    if sub == 0 {
        return;
    }
    crate::api::fill(uc, sub, 0, SUB_SIZE);
    let np = uc
        .get_data_mut()
        .heap
        .alloc(name.chars().count() as u32 + 1, "subPackageName", false)
        .unwrap_or(0);
    if np != 0 {
        let mut v = latin1_bytes(name);
        v.push(0);
        uc.write(np, &v);
    }
    uc.w32(sub + off::PACKAGE_NAME, np);
    uc.write(sub + 1, &[index]);
    uc.w32(arr + 4 * i, sub);
    if i == n {
        uc.w16(pkg + off::SUB_PACKAGE_NUM, (n + 1) as u16);
    }
    let Some((k, ents)) = sub_archive(uc, name) else { return };
    let nf = materialize(uc, sub, &format!("<sub>{k}"), &ents);
    let ids = uc
        .get_data_mut()
        .heap
        .alloc(nf.max(1) * 2, "subFileIds", false)
        .unwrap_or(0);
    for j in 0..nf {
        let id = ((index as u32) << 8) + j;
        uc.w16(ids + 2 * j, id as u16);
    }
    uc.w32(sub + SUB_FILE_ID_TABLE, ids);
    set_pkg_entries(uc, sub, &ents);
}

fn detach_subs(uc: &mut Emu, pkg: u32, name: Option<&str>) {
    let arr = uc.r32(pkg + off::SUB_DATA_PACKAGE);
    let Some(&cap) = uc.get_data().rt.dp_caps.get(&pkg) else { return };
    if arr == 0 {
        return;
    }
    let n = (uc.r16(pkg + off::SUB_PACKAGE_NUM) as u32).min(cap);
    for i in 0..n {
        let q = uc.r32(arr + 4 * i);
        if q == 0 || name.is_some_and(|nm| sub_name(uc, q) != nm) {
            continue;
        }
        let np = uc.r32(q + off::PACKAGE_NAME);
        let ids = uc.r32(q + SUB_FILE_ID_TABLE);
        let h = &mut uc.get_data_mut().heap;
        for p in [np, ids, q] {
            if p != 0 {
                h.free(p);
            }
        }
        uc.get_data_mut().rt.pkg_entries.retain(|(k, _)| *k != q);
        uc.w32(arr + 4 * i, 0);
    }
}

fn set_pkg_entries(uc: &mut Emu, pkg: u32, ents: &[(String, Vec<u8>)]) {
    let names: Vec<(String, u32)> = ents
        .iter()
        .map(|(n, d)| (n.clone(), d.len() as u32))
        .collect();
    let v = &mut uc.get_data_mut().rt.pkg_entries;
    match v.iter_mut().find(|(k, _)| *k == pkg) {
        Some(e) => e.1 = names,
        None => v.push((pkg, names)),
    }
}

fn stream_packages(uc: &Emu, ptr: u32) -> Option<Vec<(String, cbelib::ResArchive)>> {
    let head = uc.read_upto(ptr, 12);
    if head.len() < 12 {
        return None;
    }
    let rd = |b: &[u8], o: usize| -> Option<usize> {
        Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize)
    };
    let hlen = rd(&head, 0)?;
    let count = rd(&head, 8)?;
    if !(1..512).contains(&count) || !(8..0x4000).contains(&hlen) {
        return None;
    }
    let hdr = uc.read_upto(ptr, hlen + 4 + 8);
    if hdr.len() < hlen + 4 {
        return None;
    }
    let mut offs = vec![hlen + 4];
    let mut o = 12;
    while o < hlen + 4 {
        let ln = *hdr.get(o)? as usize;
        offs.push(rd(&hdr, o + 1 + ln)?);
        o += 1 + ln + 4;
    }
    let last = *offs.iter().max()?;
    let tail = uc.read_upto(ptr + last as u32, 8);
    let total = last + 4 + rd(&tail, 0)? + rd(&tail, 4)?;
    let buf = uc.read_upto(ptr, total);
    if buf.len() != total {
        return None;
    }
    cbelib::container::parse_multi(&buf, 0, total)
}

pub fn dp_load_tres(uc: &mut Emu) {
    let pkg = uc.arg(0);
    let ptr = uc.arg(1);
    let packs = if ptr != 0 { stream_packages(uc, ptr) } else { None };
    let Some(packs) = packs else {
        dp_load(uc);
        return;
    };
    let wanted: Vec<String> = uc
        .get_data()
        .rt
        .pkg_wanted
        .iter()
        .find(|(k, _)| *k == pkg)
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let mut ents: Vec<(String, Vec<u8>)> = Vec::new();
    let mut pos: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut add = |a: &cbelib::ResArchive| {
        for e in &a.entries {
            match pos.get(&e.name) {
                Some(&i) => ents[i] = (e.name.clone(), e.data.clone()),
                None => {
                    pos.insert(e.name.clone(), ents.len());
                    ents.push((e.name.clone(), e.data.clone()));
                }
            }
        }
    };
    let mut any = false;
    if let Some((_, r)) = packs.iter().find(|(k, _)| k.is_empty()) {
        add(r);
        any = true;
    }
    for nm in &wanted {
        if let Some((_, a)) = packs.iter().find(|(k, _)| k == nm) {
            add(a);
            any = true;
        }
    }
    if !any {
        add(&packs[0].1);
    }
    let key = format!("<tres>{ptr:#x}:{}", wanted.join("|"));
    materialize(uc, pkg, &key, &ents);
    set_pkg_entries(uc, pkg, &ents);
    uc.ret(0);
}

pub fn dp_release(uc: &mut Emu) {
    let p = uc.arg(0);
    let np = uc.arg(1);
    let name = if np != 0 {
        latin1(&uc.cstr(np, 256).unwrap_or_default())
    } else {
        String::new()
    };
    if name.is_empty() {
        if let Some(e) = uc.get_data_mut().rt.pkg_wanted.iter_mut().find(|(k, _)| *k == p) {
            e.1.clear();
        }
        detach_subs(uc, p, None);
        uc.write(p + off::IS_LOADED, &[0]);
    } else {
        detach_subs(uc, p, Some(&name));
        let removed = match uc.get_data_mut().rt.pkg_wanted.iter_mut().find(|(k, _)| *k == p) {
            Some(e) => match e.1.iter().position(|n| *n == name) {
                Some(i) => {
                    e.1.remove(i);
                    true
                }
                None => false,
            },
            None => false,
        };
        if removed {
            let names = registered(uc, p);
            mount(uc, p, &names);
        }
    }
    uc.ret(0);
}

pub fn dp_noop(uc: &mut Emu) {
    uc.ret(0);
}

pub fn dp_locate(uc: &mut Emu) {
    let v = uc.arg(0);
    uc.ret(v);
}

pub fn entries_opt(uc: &Emu, pkg: Option<u32>) -> Vec<(String, u32)> {
    let rt = &uc.get_data().rt;
    if let Some(p) = pkg.or(Some(rt.datapackage).filter(|&d| d != 0)) {
        if let Some((_, v)) = rt.pkg_entries.iter().find(|(k, _)| *k == p) {
            return v.clone();
        }
        if let Some(sh) = foreign_now(uc, p) {
            return sh.2.clone();
        }
        if let Some(v) = live_entries(uc, p) {
            return v;
        }
    }
    if let Some((_, v)) = rt.pkg_entries.first() {
        return v.clone();
    }
    let a = rt.res.as_ref().or(rt.icons.as_ref());
    a.map(|a| {
        a.entries
            .iter()
            .map(|e| (e.name.clone(), e.size as u32))
            .collect()
    })
    .unwrap_or_default()
}

fn live_entries(uc: &Emu, pkg: u32) -> Option<Vec<(String, u32)>> {
    if uc.r8(pkg + off::IS_LOADED) != 1 || uc.r16(pkg + off::SUB_PACKAGE_NUM) != 0 {
        return None;
    }
    let n = uc.r16(pkg + off::FILE_NUM) as i16;
    let names = uc.r32(pkg + off::FILE_NAME_TABLE);
    let offs = uc.r32(pkg + off::FILE_OFFSET_TABLE);
    if !(1..=4096).contains(&n) || names == 0 || offs == 0 || uc.r32(pkg + off::FILE_DATA) == 0 {
        return None;
    }
    let n = n as u32;
    let total = uc.r32(pkg + off::DATA_SIZE);
    let mut v = Vec::with_capacity(n as usize);
    for i in 0..n {
        let raw = uc.cstr(uc.r32(names + 4 * i), 256).unwrap_or_default();
        let o = uc.r32(offs + 4 * i);
        let end = if i + 1 < n { uc.r32(offs + 4 * (i + 1)) } else { total };
        v.push((latin1(&raw), end.saturating_sub(o)));
    }
    Some(v)
}

fn live_ids(uc: &Emu, pkg: u32) -> Option<Vec<i16>> {
    if pkg == 0 || uc.get_data().rt.pkg_entries.iter().any(|(k, _)| *k == pkg) || foreign_now(uc, pkg).is_some() {
        return None;
    }
    let n = live_entries(uc, pkg)?.len() as u32;
    let ids = uc.r32(pkg + SUB_FILE_ID_TABLE);
    if ids == 0 {
        return None;
    }
    Some((0..n).map(|i| uc.r16(ids + 2 * i) as i16).collect())
}

fn id_of(uc: &Emu, pkg: u32, idx: usize) -> u32 {
    match live_ids(uc, pkg) {
        Some(ids) => ids[idx] as i32 as u32,
        None => idx as u32,
    }
}

fn idx_of(uc: &Emu, pkg: u32, id: u32) -> u32 {
    match live_ids(uc, pkg) {
        Some(ids) => ids.iter().position(|&v| v == id as i16).map(|i| i as u32).unwrap_or(u32::MAX),
        None => id,
    }
}

pub fn entries_for(uc: &Emu, pkg: u32) -> Vec<(String, u32)> {
    entries_opt(uc, Some(pkg))
}

pub fn dp_file_id(uc: &mut Emu) {
    let raw = uc.cstr(uc.arg(1), 256).unwrap_or_default();
    let name = latin1(&raw);
    let pkg = uc.arg(0);
    let ents = entries_for(uc, pkg);
    match ents.iter().position(|(n, _)| *n == name) {
        Some(i) => uc.ret(id_of(uc, pkg, i) & 0xFFFF),

        None => uc.ret(0xFFFF),
    }
}

pub fn dp_name_by_id(uc: &mut Emu) {
    let pkg = uc.arg(0);
    let i = idx_of(uc, pkg, uc.arg(1) & 0xFFFF);
    let tbl = uc.r32(pkg + off::FILE_NAME_TABLE);
    let n = entries_for(uc, pkg).len() as u32;
    if tbl != 0 && i < n {
        let v = uc.r32(tbl + i * 4);
        uc.ret(v);
    } else {
        uc.ret(0);
    }
}

pub fn dp_get_by_id(uc: &mut Emu) {
    let pkg = uc.arg(0);
    let i = idx_of(uc, pkg, uc.arg(1) & 0xFFFF);
    let data = uc.r32(pkg + off::FILE_DATA);
    let offs = uc.r32(pkg + off::FILE_OFFSET_TABLE);
    let n = entries_for(uc, pkg).len() as u32;
    if data == 0 || offs == 0 || i >= n {
        uc.ret(0);
        return;
    }
    let o = uc.r32(offs + i * 4);
    uc.ret(data + o);
}

pub fn dp_get_file(uc: &mut Emu) {
    let pkg = uc.arg(0);
    let raw = uc.cstr(uc.arg(1), 256).unwrap_or_default();
    let name = latin1(&raw);
    let ents = entries_for(uc, pkg);
    let Some(i) = ents.iter().position(|(n, _)| *n == name) else {
        uc.ret(0);
        return;
    };
    let data = uc.r32(pkg + off::FILE_DATA);
    let offs = uc.r32(pkg + off::FILE_OFFSET_TABLE);
    if data == 0 || offs == 0 {
        uc.ret(0);
        return;
    }
    let o = uc.r32(offs + i as u32 * 4);
    uc.ret(data + o);
}

fn foreign_now<'a, 'b>(uc: &'a Emu<'b>, pkg: u32) -> Option<&'a (u32, Vec<u32>, Vec<(String, u32)>)> {
    let rt = &uc.get_data().rt;
    if pkg != rt.datapackage {
        return None;
    }
    let (p, key) = rt.foreign_cur.as_ref()?;
    if *p != pkg {
        return None;
    }
    rt.foreign_shadow.get(key)
}

pub fn sync_foreign(uc: &mut Emu) {
    let pkg = uc.get_data().rt.datapackage;
    uc.get_data_mut().rt.foreign_cur = None;
    let names = {
        let rt = &uc.get_data().rt;
        if pkg == 0 || rt.pkg_entries.iter().any(|(k, _)| *k == pkg) {
            return;
        }
        if uc.r8(pkg + off::IS_LOADED) != 1 {
            return;
        }
        let n = uc.r16(pkg + off::SUB_PACKAGE_NUM) as i16 as i32;
        let subs = uc.r32(pkg + off::SUB_DATA_PACKAGE);
        let mut names: Vec<String> = Vec::new();
        if n == 0 {

            let root = rt
                .packages
                .iter()
                .find(|(k, _)| k.is_empty())
                .map(|(_, a)| a)
                .or(rt.res.as_ref())
                .map(|a| a.entries.len())
                .unwrap_or(0);
            let nfile = uc.r16(pkg + off::FILE_NUM) as usize;
            if nfile == 0
                || nfile != root
                || uc.r32(pkg + off::FILE_DATA) != 0
                || uc.r32(pkg + off::FILE_NAME_TABLE) == 0
            {
                return;
            }
        } else {
            if rt.packages.is_empty() || !(1..=64).contains(&n) || subs == 0 {
                return;
            }
            for i in 0..n as u32 {
                let q = uc.r32(subs + 4 * i);
                if q == 0 {
                    continue;
                }
                let np = uc.r32(q + off::PACKAGE_NAME);
                let raw = uc.cstr(np, 256).unwrap_or_default();
                let nm = latin1(&raw);
                if !nm.is_empty() && !names.contains(&nm) {
                    names.push(nm);
                }
            }
            if names.is_empty() {
                return;
            }
        }
        names
    };
    let (key, ents) = pick_entries(uc, &names);
    if !uc.get_data().rt.foreign_shadow.contains_key(&key) {
        let blob: Vec<u8> = ents.iter().flat_map(|(_, d)| d.iter().copied()).collect();
        let data_p = uc
            .get_data_mut()
            .heap
            .alloc(blob.len().max(1) as u32, "dp_shadow", false)
            .unwrap_or(0);
        if data_p != 0 && !blob.is_empty() {
            uc.write(data_p, &blob);
        }
        let mut offs = Vec::with_capacity(ents.len());
        let mut cur = 0u32;
        for (_, d) in &ents {
            offs.push(cur);
            cur += d.len() as u32;
        }
        let meta: Vec<(String, u32)> = ents.iter().map(|(n, d)| (n.clone(), d.len() as u32)).collect();
        uc.get_data_mut().rt.foreign_shadow.insert(key.clone(), (data_p, offs, meta));
    }
    uc.get_data_mut().rt.foreign_cur = Some((pkg, key));
}

pub fn entry_bytes_by_name(uc: &Emu, name: &str) -> Option<Vec<u8>> {
    let ents = entries_opt(uc, None);
    let i = ents.iter().position(|(n, _)| n == name)?;
    let size = ents[i].1 as usize;
    let p = res_ptr(uc, i);
    if p != 0 {
        return uc.mem_read_as_vec(p as u64, size).ok();
    }
    let rt = &uc.get_data().rt;
    rt.res
        .as_ref()
        .or(rt.icons.as_ref())
        .and_then(|a| a.entries.iter().find(|e| e.name == name))
        .map(|e| e.data.clone())
}

pub fn res_index(uc: &Emu, name: &str) -> Option<usize> {
    entries_opt(uc, None).iter().position(|(n, _)| n == name)
}

pub fn res_ptr(uc: &Emu, i: usize) -> u32 {
    let pkg = uc.get_data().rt.datapackage;
    if pkg == 0 {
        return 0;
    }
    if let Some(sh) = foreign_now(uc, pkg) {
        return sh.1.get(i).map(|&o| sh.0 + o).unwrap_or(0);
    }
    let data = uc.r32(pkg + off::FILE_DATA);
    let offs = uc.r32(pkg + off::FILE_OFFSET_TABLE);
    if data == 0 || offs == 0 {
        return 0;
    }
    data + uc.r32(offs + i as u32 * 4)
}

pub fn df_res_id_by_name(uc: &mut Emu) {
    sync_foreign(uc);
    let raw = uc.cstr(uc.arg(0), 256).unwrap_or_default();
    let name = latin1(&raw);
    match res_index(uc, &name) {
        Some(i) => uc.ret(id_of(uc, uc.get_data().rt.datapackage, i)),
        None => uc.ret(0xFFFF_FFFF),
    }
}

pub fn df_res_by_name(uc: &mut Emu) {
    sync_foreign(uc);
    let raw = uc.cstr(uc.arg(0), 256).unwrap_or_default();
    let name = latin1(&raw);
    let p = res_index(uc, &name).map(|i| res_ptr(uc, i)).unwrap_or(0);
    if std::env::var("RESDBG").is_ok() {
        let pkg = uc.get_data().rt.datapackage;
        let data = if pkg != 0 { uc.r32(pkg + off::FILE_DATA) } else { 0 };
        let offs = if pkg != 0 { uc.r32(pkg + off::FILE_OFFSET_TABLE) } else { 0 };
        let n = entries_opt(uc, None).len();
        eprintln!("RES\t{name}\tidx={:?}\tpkg={pkg:#x}\tdata={data:#x}\toffs={offs:#x}\tn={n}\t-> {p:#x}",
                  res_index(uc, &name));
    }
    uc.ret(p);
}

pub fn df_res_by_id(uc: &mut Emu) {
    sync_foreign(uc);
    let i = idx_of(uc, uc.get_data().rt.datapackage, uc.arg(0));
    let n = entries_opt(uc, None).len() as u32;
    let p = if i < n { res_ptr(uc, i as usize) } else { 0 };
    uc.ret(p);
}

pub fn res_id_of_name(uc: &mut Emu, name: &str) -> Option<u32> {
    sync_foreign(uc);
    let i = res_index(uc, name)?;
    Some(id_of(uc, uc.get_data().rt.datapackage, i))
}

pub fn entry_bytes_by_id(uc: &mut Emu, id: u32) -> Option<Vec<u8>> {
    sync_foreign(uc);
    let i = idx_of(uc, uc.get_data().rt.datapackage, id) as usize;
    let name = entries_opt(uc, None).get(i)?.0.clone();
    let data = entry_bytes_by_name(uc, &name)?;
    if data.first() == Some(&2) {
        return cbelib::lz::unpack_entry(&data);
    }
    Some(data)
}

pub fn res_ptr_by_name(uc: &Emu, name: &str) -> u32 {
    match res_index(uc, name) {
        Some(i) => res_ptr(uc, i),
        None => 0,
    }
}

pub fn df_res_name_by_id(uc: &mut Emu) {
    sync_foreign(uc);
    let pkg = uc.get_data().rt.datapackage;
    let i = idx_of(uc, pkg, uc.arg(0));
    let tbl = if pkg != 0 {
        uc.r32(pkg + off::FILE_NAME_TABLE)
    } else {
        0
    };
    let n = entries_for(uc, pkg).len() as u32;
    uc.ret(if tbl != 0 && i < n { uc.r32(tbl + i * 4) } else { 0 });
}

pub fn entry_data(uc: &Emu, i: usize) -> Option<Vec<u8>> {
    let ents = entries_opt(uc, None);
    let (_, size) = ents.get(i)?;
    let p = res_ptr(uc, i);
    if p == 0 {
        return None;
    }
    uc.mem_read_as_vec(p as u64, *size as usize).ok()
}
