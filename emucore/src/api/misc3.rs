
use crate::machine::{self, Emu, Mach};
use crate::runtime;

pub const IMEI: &str = "356938035643809";
pub const APPID: u32 = 1002;

pub fn start_timer(uc: &mut Emu) {
    let (ms, cb, param) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let tid = runtime::start_timer(uc, ms as u64, cb, param);
    uc.ret(tid);
}

pub fn stop_timer(uc: &mut Emu) {
    runtime::stop_timer(uc, uc.arg(0));
    uc.ret(0);
}

const WPAY_APP: u32 = 9990;

pub fn is_inner_app(uc: &mut Emu) {
    uc.ret(u32::from(uc.arg(0) & 0xFFFF == WPAY_APP));
}

pub fn inner_app_ver(uc: &mut Emu) {
    uc.ret(if uc.arg(0) & 0xFFFF == WPAY_APP { 0xFF } else { 0 });
}

pub fn get_imei(uc: &mut Emu) {
    let (buf, n) = (uc.arg(0), uc.arg(1));
    let n = if n == 0 { 26 } else { n } as usize;
    let s = &IMEI.as_bytes()[..IMEI.len().min(n.saturating_sub(1))];
    let mut v = s.to_vec();
    v.push(0);
    uc.write(buf, &v);
    uc.ret(s.len() as u32);
}

pub fn cur_appid(uc: &mut Emu) {
    uc.ret(APPID);
}

pub fn prj_version(uc: &mut Emu) {
    let p = uc.arg(0);
    if p != 0 {
        uc.write(p, b"V017\0");
    }
    uc.ret(17);
}

pub fn set_fps(uc: &mut Emu) {
    let fps = uc.arg(0);
    let fps = if fps == 0 { 25 } else { fps };
    uc.get_data_mut().rt.frame_ms = (1000 / fps.min(100)).max(1) as u64;
    uc.ret(0);
}

const SYS_TXT: [&str; 22] = [
    "确定", "返回", "取消", "帮助", "选项", "设置", "添加", "开启", "关闭", "更新", "删除",
    "下一页", "操作成功", "操作失败", "更新失败", "连接失败", "未找到相关资源", "下载乐园",
    "预览", "下载", "请稍候...", "下载中",
];

const TXT: u8 = 5;

fn keep_txt(uc: &mut Emu, id: u32, s: Option<Vec<u8>>) -> u32 {
    let (id, mut s) = s.map_or((u32::MAX, Vec::new()), |s| (id, s));
    if let Some(&p) = uc.get_data().rt.txts.get(&id) {
        return p;
    }
    s.push(0);
    let p = uc.get_data_mut().heap.alloc(s.len() as u32, "txt", false).unwrap_or(0);
    if p != 0 {
        uc.write(p, &s);
        uc.get_data_mut().rt.txts.insert(id, p);
    }
    p
}

pub fn res_def_txt(uc: &mut Emu) {
    let id = uc.arg(0);
    let p = match uc.get_data().rt.txts.get(&id) {
        Some(&p) => p,
        None => {
            let s = if id >= 0xFFF {
                let s = SYS_TXT.get((id - 0xFFF).wrapping_sub(28) as usize);
                s.map(|s| crate::api::text::gb18030_encode(s))
            } else {
                let rt = &uc.get_data().rt;
                let a = rt.res.as_ref().or(rt.icons.as_ref());
                let d = a.and_then(|a| a.entries.get(id as usize)).map(|e| &e.data[..]);
                d.filter(|d| d.first() == Some(&TXT))
                    .and_then(|d| d[1..].split(|&c| c == 0).next())
                    .map(|t| t.to_vec())
            };
            keep_txt(uc, id, s)
        }
    };
    uc.ret(p);
}

fn with_package(uc: &mut Emu, pkg: u32, f: impl FnOnce(&mut Emu)) {
    let cur = uc.get_data().rt.datapackage;
    if pkg != 0 {
        uc.get_data_mut().rt.datapackage = pkg;
    }
    f(uc);
    uc.get_data_mut().rt.datapackage = cur;
}

pub fn res_game_txt(uc: &mut Emu) {
    crate::api::dfpkg::df_res_by_id(uc);
    let q = uc.reg(0);
    let p = if q != 0 && uc.r8(q) == TXT { q + 1 } else { keep_txt(uc, 0, None) };
    uc.ret(p);
}

pub fn res_package_txt(uc: &mut Emu) {
    let pkg = uc.arg(1);
    with_package(uc, pkg, res_game_txt);
}

pub fn get_data_package(uc: &mut Emu) {
    let cur = uc.get_data().rt.datapackage;
    if cur != 0 {
        uc.ret(cur);
        return;
    }

    let t = machine::new_table(uc, "DF_DataPackage(auto)", 96);
    uc.get_data_mut().rt.datapackage = t;
    uc.ret(t);
}

pub fn create_image(uc: &mut Emu) {
    let rid = (uc.arg(0) & 0xFFFF) as usize;
    let out = uc.arg(1);
    let data = {
        let rt = &uc.get_data().rt;

        rt.res
            .as_ref()
            .or(rt.icons.as_ref())
            .and_then(|a| a.entries.get(rid))
            .map(|e| e.data.clone())
    };
    let Some(d) = data else {
        uc.ret(0);
        return;
    };
    let Some(im) = cbelib::decode_image(&d) else {
        uc.ret(0);
        return;
    };
    let vt = crate::gfx::upload(uc, &im, out);
    uc.ret(vt);
}

pub const PRJ: &str = "7835";

pub const SMSC: &str = "13800100500";

pub fn free_space(uc: &mut Emu) {
    uc.ret(64 * 1024 * 1024);
}

pub fn get_prj(uc: &mut Emu) {
    let p = uc.arg(0);
    if p != 0 {
        let mut v = PRJ.as_bytes()[..4].to_vec();
        v.push(0);
        uc.write(p, &v);
    }
    uc.ret(4);
}

pub fn get_smsc(uc: &mut Emu) {
    let p = uc.arg(0);
    if p != 0 {
        let mut v = SMSC.as_bytes().to_vec();
        v.push(0);
        v.truncate((uc.arg(1) as usize).max(1));
        uc.write(p, &v);
    }
    uc.ret(1);
}

pub fn get_prj_custom(uc: &mut Emu) {
    let p = uc.arg(0);
    if p != 0 {
        uc.write(p, b"NIECHE00");
    }
    uc.ret(0);
}

pub fn key_num(uc: &mut Emu) {
    uc.ret(3);
}

pub fn platform_type(uc: &mut Emu) {
    uc.ret(14);
}

pub fn set_font_type(uc: &mut Emu) {
    let t = uc.arg(0) & 0xFF;
    uc.get_data_mut().rt.font_type = t;
    uc.ret(0);
}

pub fn get_font_type(uc: &mut Emu) {
    let t = uc.get_data().rt.font_type;
    uc.ret(t);
}

pub fn write_empty(uc: &mut Emu) {
    let p = uc.arg(0);
    if p != 0 {
        uc.write(p, &[0]);
    }
    uc.ret(0);
}

pub fn company_ex(uc: &mut Emu) {
    let (p, n) = (uc.arg(1), uc.arg(2) & 0xFFFF);
    if p != 0 && n != 0 {
        uc.write(p, &[0]);
    }
    uc.ret(0);
}

pub fn audio_supported(uc: &mut Emu) {
    uc.ret(1);
}

fn res_audio(uc: &Emu, rid: u32) -> Vec<u8> {
    let ents = crate::api::dfpkg::entry_data(uc, rid as usize);
    let Some(d) = ents else { return Vec::new() };
    if d.is_empty() {
        return Vec::new();
    }
    match d[0] {
        10 if d.len() >= 5 => {
            let n = u32::from_be_bytes([d[1], d[2], d[3], d[4]]) as usize;
            d.get(5..n.saturating_add(5).min(d.len())).unwrap_or(&[]).to_vec()
        }
        2 => cbelib::unpack_entry(&d).unwrap_or_default(),
        _ => d.get(5..).unwrap_or(&[]).to_vec(),
    }
}

pub fn audio_play_package(uc: &mut Emu) {
    let pkg = uc.arg(2);
    with_package(uc, pkg, audio_play);
}

pub fn audio_play(uc: &mut Emu) {
    crate::api::dfpkg::sync_foreign(uc);
    let (rid, looping) = (uc.arg(0), uc.arg(1) != 0);
    let data = res_audio(uc, rid);
    let now = uc.get_data().rt.tick;
    let name = format!("res{rid:x}");
    let r = uc
        .get_data_mut()
        .rt
        .audio
        .play_data(&data, looping, now, &name);
    uc.ret(r);
}

pub fn audio_state(uc: &mut Emu) {
    let s = uc.get_data().rt.audio.state;
    uc.ret(s);
}

pub fn audio_stop(uc: &mut Emu) {
    let a = &mut uc.get_data_mut().rt.audio;
    if a.state != crate::audio::STOPPED {
        a.events.push("{\"op\":\"stop\"}".to_string());
    }
    a.state = crate::audio::STOPPED;

    uc.ret(1);
}

pub fn audio_volume(uc: &mut Emu) {
    let v = uc.arg(0);
    uc.get_data_mut().rt.audio.volume = v;
    uc.ret(0);
}
