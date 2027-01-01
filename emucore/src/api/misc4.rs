
use crate::machine::{Emu, Mach};

use super::fileio::{coolbar_dir_of, wstr};

fn s32(v: u32) -> i32 {
    v as i32
}

pub fn cd_rect_point(uc: &mut Emu) {
    let (x1, y1, x2, y2) = (s32(uc.arg(0)), s32(uc.arg(1)), s32(uc.arg(2)), s32(uc.arg(3)));
    let (px, py) = (s32(uc.arg(4)), s32(uc.arg(5)));
    uc.ret(u32::from(x1 <= px && px <= x2 && y1 <= py && py <= y2));
}

pub fn cd_rect(uc: &mut Emu) {
    let a: Vec<i32> = (0..4).map(|i| s32(uc.arg(i))).collect();
    let b: Vec<i32> = (4..8).map(|i| s32(uc.arg(i))).collect();
    let hit = a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3];
    uc.ret(u32::from(hit));
}

pub fn cd_rect_point2(uc: &mut Emu) {
    let (x, y, w, h) = (s32(uc.arg(0)), s32(uc.arg(1)), s32(uc.arg(2)), s32(uc.arg(3)));
    let (px, py) = (s32(uc.arg(4)), s32(uc.arg(5)));
    uc.ret(u32::from(x <= px && px <= x + w - 1 && y <= py && py <= y + h - 1));
}

pub fn cd_rect2(uc: &mut Emu) {
    let (ax, ay, aw, ah) = (s32(uc.arg(0)), s32(uc.arg(1)), s32(uc.arg(2)), s32(uc.arg(3)));
    let (bx, by, bw, bh) = (s32(uc.arg(4)), s32(uc.arg(5)), s32(uc.arg(6)), s32(uc.arg(7)));
    let hit = ax + aw - 1 >= bx && bx + bw - 1 >= ax && ay + ah - 1 >= by && by + bh - 1 >= ay;
    uc.ret(u32::from(hit));
}

pub fn df_degree(uc: &mut Emu) {
    let (dx, dy) = (s32(uc.arg(0)) as f64, s32(uc.arg(1)) as f64);
    let d = dy.atan2(dx).to_degrees().round() as i64;
    uc.ret(d.rem_euclid(360) as u32);
}

pub fn get_lcd_buffer(uc: &mut Emu) {
    let v = uc.get_data().rt.gfx.buf;
    uc.ret(v);
}

pub fn df_string_equal(uc: &mut Emu) {
    let a = uc.cstr(uc.arg(0), 4096).unwrap_or_default();
    let b = uc.cstr(uc.arg(1), 4096).unwrap_or_default();
    uc.ret(u32::from(a == b));
}

pub fn coolbar_full_path(uc: &mut Emu) {
    let (out, name) = (uc.arg(0), uc.arg(1));
    let s = format!("{}{}", coolbar_dir_of(uc), wstr(uc, name, 4096));
    super::fileio::wwrite(uc, out, &s);
    uc.ret(out);
}

pub fn audio_pause(uc: &mut Emu) {
    let now = uc.get_data().rt.tick;
    uc.get_data_mut().rt.audio.pause(now);
    uc.ret(1);
}

pub fn audio_resume(uc: &mut Emu) {
    let now = uc.get_data().rt.tick;
    uc.get_data_mut().rt.audio.resume(now);
    uc.ret(1);
}

pub fn audio_play_by_data(uc: &mut Emu) {
    let p = uc.arg(0);
    if p == 0 {
        uc.ret(0);
        return;
    }
    let looping = uc.arg(1) != 0;
    let hdr = uc.mem_read_as_vec(p as u64, 5).unwrap_or_default();
    if hdr.len() < 5 {
        uc.ret(0);
        return;
    }
    let mut n = u32::from_be_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
    if n == 0 || n > (4 << 20) {
        n = 4096;
    }
    let data = uc.read_upto(p.wrapping_add(5), n);
    let now = uc.get_data().rt.tick;
    let name = format!("data{p:x}");
    let r = uc
        .get_data_mut()
        .rt
        .audio
        .play_data(&data, looping, now, &name);
    uc.ret(r);
}

pub fn zero(uc: &mut Emu) {
    uc.ret(0);
}

pub fn df_get_data_package(uc: &mut Emu) {
    let mut pkg = uc.get_data().rt.datapackage;
    if pkg == 0 {
        pkg = crate::machine::new_table(uc, "DF_DataPackage(auto)", 96);
        uc.get_data_mut().rt.datapackage = pkg;
    }
    uc.ret(pkg);
}
