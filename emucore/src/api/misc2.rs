
use crate::gfx;
use crate::machine::{Emu, Mach};

fn s16(v: u32) -> i32 {
    let v = v & 0xFFFF;
    if v & 0x8000 != 0 {
        v as i32 - 0x10000
    } else {
        v as i32
    }
}

pub fn swap_short(uc: &mut Emu) {
    let (a, b) = (uc.arg(0), uc.arg(1));
    let (x, y) = (uc.r16(a), uc.r16(b));
    uc.w16(a, y);
    uc.w16(b, x);
    uc.ret(a);
}

pub fn get_tick(uc: &mut Emu) {
    let n = uc.get_data().same_trap;
    {
        let d = uc.get_data_mut();
        if n > 64 {
            d.rt.tick += 16;
        } else if n > 8 {
            d.rt.tick += 1;
        }
    }
    let t = uc.get_data().rt.tick as u32;
    uc.ret(t);
}

pub fn current_time(uc: &mut Emu) {
    let p = uc.arg(0);
    if p != 0 {
        let real = if uc.get_data().rt.wall { crate::clock::local() } else { None };
        for (i, v) in real.unwrap_or([2013, 1, 1, 0, 0, 0]).into_iter().enumerate() {
            uc.w32(p + 4 * i as u32, v);
        }
    }
    uc.ret(0);
}

pub fn invalidate(uc: &mut Emu) {
    uc.get_data_mut().rt.gfx.frames += 1;
    uc.ret(0);
}

pub fn image_width(uc: &mut Emu) {
    let p = uc.arg(0);
    uc.ret(if p != 0 { crate::gfx::img_wh(uc, p).0 & 0xFFFF } else { 0 });
}

pub fn image_height(uc: &mut Emu) {
    let p = uc.arg(0);
    uc.ret(if p != 0 { crate::gfx::img_wh(uc, p).1 & 0xFFFF } else { 0 });
}

pub fn draw_rect_ex(uc: &mut Emu) {
    let (x, y, w, h) = (
        uc.arg(0) as i32,
        uc.arg(1) as i32,
        uc.arg(2) as i32,
        uc.arg(3) as i32,
    );
    let c = uc.arg(4) as u16;
    gfx::fill_rect(uc, x, y, w, 1, c);
    gfx::fill_rect(uc, x, y + h - 1, w, 1, c);
    gfx::fill_rect(uc, x, y, 1, h, c);
    gfx::fill_rect(uc, x + w - 1, y, 1, h, c);
    uc.ret(1);
}

pub fn draw_line_ex(uc: &mut Emu) {

    let p = [0, 1, 2, 3].map(|i| (uc.arg(i) as i32).clamp(-0x8000, 0x7FFF));
    let c = uc.arg(4) as u16;
    line(uc, p, c);
    uc.ret(1);
}

pub fn draw_line(uc: &mut Emu) {
    let (a, b, c) = (uc.arg(0), uc.arg(1), uc.arg(2) as u16);
    line(uc, [a as i16, (a >> 16) as i16, b as i16, (b >> 16) as i16].map(i32::from), c);
    uc.ret(1);
}

fn line(uc: &mut Emu, [x1, y1, x2, y2]: [i32; 4], c: u16) {
    if y1 == y2 {
        gfx::fill_rect(uc, x1.min(x2), y1, (x2 - x1).abs() + 1, 1, c);
    } else if x1 == x2 {
        gfx::fill_rect(uc, x1, y1.min(y2), 1, (y2 - y1).abs() + 1, c);
    } else {
        let (dx, dy) = (x2 - x1, y2 - y1);
        let n = dx.abs().max(dy.abs()).max(1);
        for i in 0..=n {
            let at = |d: i32| (d as i64 * i as i64 / n as i64) as i32;
            let (px, py) = (x1 + at(dx), y1 + at(dy));
            gfx::fill_rect(uc, px, py, 1, 1, c);
        }
    }
}

pub fn fill_rect_with_image(uc: &mut Emu) {
    let screen = uc.get_data().rt.gfx.img;
    fill_with_image(uc, screen, 0);
}

pub fn fill_rect_with_image_ex(uc: &mut Emu) {
    let dst = match uc.arg(0) {
        0 => uc.get_data().rt.gfx.img,
        p => p,
    };
    fill_with_image(uc, dst, 1);
}

fn fill_with_image(uc: &mut Emu, dst: u32, k: u32) {
    let a = |i: u32| s16(uc.arg(k + i));
    let (x, y, w, h) = (a(0), a(1), a(2), a(3));
    let img = uc.arg(k + 4);
    if img != 0 && uc.r32(img) != 0 && w > 0 && h > 0 {
        gfx::tile(uc, img, dst, x, y, w, h);
    }
    uc.ret(1);
}

pub fn format_string(uc: &mut Emu) {
    const KEY: &str = "DreamFactoryCharBuffer";
    const ROOM: u32 = 1024;
    let fmt = uc.arg(0);
    let mut s = if fmt != 0 { crate::api::printf::vm_printf(uc, fmt, 1) } else { Vec::new() };
    s.truncate(0x3FD);
    s.resize(ROOM as usize, 0);
    let p = match uc.get_data().rt.host_bufs.get(KEY).copied() {
        Some(p) => p,
        None => {
            let p = uc.get_data_mut().heap.alloc(ROOM, KEY, false).unwrap_or(0);
            if p != 0 {
                uc.get_data_mut().rt.host_bufs.insert(KEY, p);
            }
            p
        }
    };
    if p != 0 {
        uc.write(p, &s);
    }
    uc.ret(p);
}

pub fn draw_rect(uc: &mut Emu) {
    let (r0, r1, color) = (super::gfx_api::pt_arg(uc, 0), super::gfx_api::pt_arg(uc, 1), uc.arg(2) as u16);
    let (l, t) = (s16(r0 & 0xFFFF), s16(r0 >> 16));
    let (rr, b) = (s16(r1 & 0xFFFF), s16(r1 >> 16));
    let (w, h) = (rr - l + 1, b - t + 1);
    gfx::fill_rect(uc, l, t, w, 1, color);
    gfx::fill_rect(uc, l, b, w, 1, color);
    gfx::fill_rect(uc, l, t, 1, h, color);
    gfx::fill_rect(uc, rr, t, 1, h, color);
    uc.ret(1);
}
