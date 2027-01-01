
use crate::api::text;
use crate::gfx;
use crate::machine::{Emu, Mach};

fn label(uc: &mut Emu, p: u32, wide: bool) -> Vec<u8> {
    if p == 0 {
        Vec::new()
    } else if wide {
        super::fileio::ucs2_bytes(uc, p)
    } else {
        uc.cstr(p, 512).unwrap_or_default()
    }
}

fn screen_wh(uc: &Emu) -> (i32, i32) {
    let g = &uc.get_data().rt.gfx;
    (g.w as i32, g.h as i32)
}

fn draw_img(uc: &mut Emu, img: u32, x: i32, y: i32) {
    let screen = uc.get_data().rt.gfx.img;
    gfx::blit(uc, img, screen, x, y, None, None, 0, 0, false);
}

fn img_h(uc: &mut Emu, img: u32, default: i32) -> i32 {
    if img == 0 || uc.r32(img) == 0 {
        default
    } else {
        gfx::img_wh(uc, img).1 as i32
    }
}

pub fn softkeys(uc: &mut Emu, wide: bool, img: u32, names: [u32; 3], color: u16) {
    let (w, h) = screen_wh(uc);
    let bar = img_h(uc, img, 27) & 0xFF;
    if img != 0 {
        draw_img(uc, img, 0, h - bar);
    }
    let fh = uc.get_data().rt.font.hh as i32;
    let y = (bar - fh) / 2 + h - 1 - bar;
    for (i, p) in names.into_iter().enumerate() {
        let s = label(uc, p, wide);
        if s.is_empty() {
            continue;
        }
        let sw = text::text_width(uc, &s) as i32;
        let x = match i {
            0 => 10,
            1 => (w - sw) / 2,
            _ => w - 11 - sw,
        };
        text::draw_bytes(uc, &s, x, y, color, 0);
    }
}

fn bar_api(uc: &mut Emu, wide: bool, color: u16) {
    let names = [uc.arg(1), uc.arg(2), uc.arg(3)];
    softkeys(uc, wide, uc.arg(0), names, color);
    uc.ret(0);
}

pub fn softkey_bar(uc: &mut Emu) {
    bar_api(uc, false, 0);
}

pub fn softkey_bar_ex(uc: &mut Emu) {
    let c = uc.arg(4) as u16;
    bar_api(uc, false, c);
}

pub fn softkey_bar_ucs2(uc: &mut Emu) {
    bar_api(uc, true, 0);
}

pub fn softkey_bar_ucs2_ex(uc: &mut Emu) {
    let c = uc.arg(4) as u16;
    bar_api(uc, true, c);
}

pub fn softkey_hit(uc: &mut Emu, wide: bool, img: u32, s: u32, px: i32, py: i32, side: u32) -> bool {
    if s == 0 {
        return false;
    }
    let (w, h) = screen_wh(uc);
    let bar = img_h(uc, img, 27) & 0xFF;
    let s = label(uc, s, wide);
    let sw = text::text_width(uc, &s) as i32;
    let (x0, x1) = match side {
        0 => (0, sw + 10),
        1 => ((w - 10 - sw) / 2, (w - 10 - sw) / 2 + sw + 10),
        _ => (w - 11 - sw, w - 1),
    };
    px >= x0 && px <= x1 && py >= h - 1 - bar && py <= h - 1
}

fn tp_press(uc: &mut Emu, wide: bool) {
    let (px, py) = (uc.arg(2) as i16 as i32, uc.arg(3) as i16 as i32);
    let hit = softkey_hit(uc, wide, uc.arg(0), uc.arg(1), px, py, uc.arg(4) & 0xFF);
    uc.ret(u32::from(hit));
}

pub fn tp_press_softkey(uc: &mut Emu) {
    tp_press(uc, false);
}

pub fn tp_press_softkey_ucs2(uc: &mut Emu) {
    tp_press(uc, true);
}

pub fn title(uc: &mut Emu, wide: bool, img: u32, s: u32, color: u16) {
    let (w, _) = screen_wh(uc);
    let s = label(uc, s, wide);
    let bar = img_h(uc, img, 30);
    if img != 0 {
        draw_img(uc, img, 0, 0);
    }
    if !s.is_empty() {
        let fh = uc.get_data().rt.font.hh as i32;
        let sw = text::text_width(uc, &s) as i32;
        let x = if sw >= w - 20 { 10 } else { (w - sw) / 2 };
        text::draw_bytes(uc, &s, x, (bar - fh) / 2, color, 0);
    }
}

fn title_api(uc: &mut Emu, wide: bool, color: u16) {
    title(uc, wide, uc.arg(0), uc.arg(1), color);
    uc.ret(0);
}

pub fn win_title(uc: &mut Emu) {
    title_api(uc, false, 0);
}

pub fn win_title_color(uc: &mut Emu) {
    let c = uc.arg(2) as u16;
    title_api(uc, false, c);
}

pub fn win_title_ucs2(uc: &mut Emu) {
    title_api(uc, true, 0);
}

pub fn win_title_ucs2_color(uc: &mut Emu) {
    let c = uc.arg(2) as u16;
    title_api(uc, true, c);
}

fn title_ex(uc: &mut Emu, wide: bool) {
    let (c, x, y) = (uc.arg(2) as u16, uc.arg(3) as i16 as i32, uc.arg(4) as i16 as i32);
    title_at(uc, wide, uc.arg(0), uc.arg(1), c, x, y);
    uc.ret(0);
}

pub fn title_at(uc: &mut Emu, wide: bool, img: u32, s: u32, c: u16, x: i32, y: i32) {
    let s = label(uc, s, wide);
    if img != 0 {
        draw_img(uc, img, 0, 0);
    }
    if !s.is_empty() {
        text::draw_bytes(uc, &s, x, y, c, 0);
    }
}

pub fn win_title_ex(uc: &mut Emu) {
    title_ex(uc, false);
}

pub fn win_title_ucs2_ex(uc: &mut Emu) {
    title_ex(uc, true);
}

fn const_dir(uc: &mut Emu, i: usize, name: &str) {
    let mut p = uc.get_data().rt.dir_names[i];
    if p == 0 {
        let n = 2 * (name.len() as u32 + 1);
        p = uc.get_data_mut().heap.alloc(n, "dir_name", false).unwrap_or(0);
        if p != 0 {
            super::fileio::wwrite(uc, p, name);
        }
        uc.get_data_mut().rt.dir_names[i] = p;
    }
    uc.ret(p);
}

pub fn mp3_dir(uc: &mut Emu) {
    const_dir(uc, 0, "Music");
}

pub fn mp4_dir(uc: &mut Emu) {
    const_dir(uc, 1, "Video");
}

pub fn pic_dir(uc: &mut Emu) {
    const_dir(uc, 2, "Pictures");
}

pub fn book_dir(uc: &mut Emu) {
    const_dir(uc, 3, "eBook");
}

pub fn ucs2_strncpy(uc: &mut Emu) {
    let (d, s, n) = (uc.arg(0), uc.arg(1), uc.arg(2).max(1));
    for i in 0..n {
        let b = uc.mem_read_as_vec((s + 2 * i) as u64, 2).unwrap_or_else(|_| vec![0; 2]);
        uc.write(d + 2 * i, &b);
        if b == [0, 0] {
            break;
        }
    }
    uc.ret(d);
}
