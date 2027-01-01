
use crate::font;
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

fn gbk_cells(b: &[u8]) -> u32 {
    let (mut cells, mut i) = (0u32, 0usize);
    while i < b.len() {
        if b[i] >= 0x80 && i + 1 < b.len() {
            cells += 2;
            i += 2;
        } else {
            cells += 1;
            i += 1;
        }
    }
    cells
}

pub fn text_width(uc: &mut Emu, s: &[u8]) -> u32 {
    match uc.get_data_mut().rt.font_data.as_mut() {
        Some(f) => f.measure(s),
        None => gbk_cells(s) * 8,
    }
}

pub fn string_width(uc: &mut Emu) {
    let s = uc.cstr(uc.arg(0), 512).unwrap_or_default();
    let w = text_width(uc, &s);
    uc.ret(w);
}

pub fn string_height(uc: &mut Emu) {
    let h = uc.get_data().rt.font.hh;
    uc.ret(h);
}

pub fn char_width(uc: &mut Emu) {
    let c = uc.arg(0);
    let f = uc.get_data().rt.font;
    uc.ret(if c >= 0x80 { f.hw } else { f.aw });
}

fn target(uc: &Emu, img: u32) -> (u32, u32, u32, u32) {
    if let Some(t) = gfx::pixels(uc, img) {
        return t;
    }
    let g = &uc.get_data().rt.gfx;
    (g.buf, g.w, g.w, g.h)
}

pub fn gb18030_decode(b: &[u8]) -> String {
    encoding_rs::GB18030.decode(b).0.into_owned()
}

pub fn gb18030_encode(s: &str) -> Vec<u8> {
    encoding_rs::GB18030.encode(s).0.into_owned()
}

pub fn draw_bytes(uc: &mut Emu, s: &[u8], x: i32, y: i32, color: u16, img: u32) {
    draw_text(uc, s, x, y, color, img);
}

fn draw_text(uc: &mut Emu, s: &[u8], x: i32, y: i32, color: u16, img: u32) {
    if uc.get_data().rt.font_data.is_none() {
        for i in 0..gbk_cells(s) as i32 {
            gfx::fill_rect(uc, x + i * 8 + 1, y + 1, 6, 9, color);
        }
        return;
    }
    let (buf, stride, w, h) = target(uc, img);
    font::draw(uc, buf, stride, w, h, s, x, y, color);
}

pub fn draw_string(uc: &mut Emu) {
    let s = uc.cstr(uc.arg(0), 512).unwrap_or_default();
    let (x, y, c) = (s16(uc.arg(1)), s16(uc.arg(2)), uc.arg(3) as u16);
    draw_text(uc, &s, x, y, c, 0);
    uc.ret(0);
}

pub fn init_page_txt(uc: &mut Emu) {
    if uc.arg(0) >= 0x10000 {
        draw_string(uc);
    } else {
        uc.ret(0);
    }
}

pub fn draw_string_ex(uc: &mut Emu) {
    let img = uc.arg(0);
    let s = uc.cstr(uc.arg(1), 512).unwrap_or_default();
    let (x, y, c) = (s16(uc.arg(2)), s16(uc.arg(3)), uc.arg(4) as u16);
    draw_text(uc, &s, x, y, c, img);
    uc.ret(0);
}

fn clip_align(uc: &mut Emu, s: Vec<u8>, align: u32, color: u16) {
    if uc.arg(0) == 0 {
        uc.ret(0);
        return;
    }
    let (x, y, w) = (s16(uc.arg(1)), s16(uc.arg(2)), (uc.arg(3) & 0xFFFF) as i32);
    draw_clip(uc, s, x, y, w, align, color);
    uc.ret(1);
}

pub fn draw_clip(uc: &mut Emu, mut s: Vec<u8>, mut x: i32, y: i32, w: i32, align: u32, color: u16) {
    s.truncate(128);
    let mut sw = text_width(uc, &s) as i32;
    if sw < w {
        x += match align {
            1 => (w - sw) / 2,
            2 => w - sw,
            _ => 0,
        };
    }
    while sw > w && !s.is_empty() {
        let n = if s[s.len() - 1] >= 0x80 { 2 } else { 1 };
        s.truncate(s.len().saturating_sub(n));
        sw = text_width(uc, &s) as i32;
    }
    draw_text(uc, &s, x, y, color, 0);
}

pub fn draw_string_clip(uc: &mut Emu) {
    let s = uc.cstr(uc.arg(0), 512).unwrap_or_default();
    let c = uc.arg(4) as u16;
    clip_align(uc, s, 0, c);
}

pub fn draw_string_clip_align(uc: &mut Emu) {
    let s = uc.cstr(uc.arg(0), 512).unwrap_or_default();
    let (a, c) = (uc.arg(4) & 0xFF, uc.arg(5) as u16);
    clip_align(uc, s, a, c);
}

fn ucs2_arg(uc: &mut Emu, i: u32) -> Vec<u8> {
    let p = uc.arg(i);
    if p == 0 { Vec::new() } else { super::fileio::ucs2_bytes(uc, p) }
}

pub fn draw_ucs2_string_clip(uc: &mut Emu) {
    let s = ucs2_arg(uc, 0);
    let c = uc.arg(4) as u16;
    clip_align(uc, s, 0, c);
}

pub fn draw_ucs2_string_clip_align(uc: &mut Emu) {
    let s = ucs2_arg(uc, 0);
    let (a, c) = (uc.arg(4) & 0xFF, uc.arg(5) as u16);
    clip_align(uc, s, a, c);
}

pub fn draw_ucs2_string_ex(uc: &mut Emu) {
    let img = uc.arg(0);
    let s = ucs2_arg(uc, 1);
    let (x, y, c) = (s16(uc.arg(2)), s16(uc.arg(3)), uc.arg(4) as u16);
    draw_text(uc, &s, x, y, c, img);
    uc.ret(0);
}

pub fn draw_string_rect(uc: &mut Emu) {
    let s = uc.cstr(uc.arg(0), 0x800).unwrap_or_default();
    string_rect(uc, &s, false);
}

pub fn draw_ucs2_string_rect(uc: &mut Emu) {
    let s = ucs2_arg(uc, 0);
    string_rect(uc, &s, true);
}

fn string_rect(uc: &mut Emu, s: &[u8], wide: bool) {
    let (x, y) = (s16(uc.arg(1)), s16(uc.arg(2)));
    let (w, h) = ((uc.arg(3) & 0xFFFF) as i32, (uc.arg(4) & 0xFFFF) as i32);
    let color = uc.arg(5) as u16;
    let fh = uc.get_data().rt.font.hh as i32;
    let (mut used, mut top, mut cw) = (0u32, 0i32, 0i32);
    let mut line: Vec<u8> = Vec::new();
    let mut i = 0usize;
    while i < s.len() {
        let n = if s[i] >= 0x80 && i + 1 < s.len() { 2 } else { 1 };
        let step = if wide { 1 } else { n as u32 };
        let brk = matches!(s[i], 13 | 10) || (!wide && s[i] == 9);
        if !brk {
            let pw = text_width(uc, &s[i..i + n]) as i32;

            if cw + pw < w || line.is_empty() {
                line.extend_from_slice(&s[i..i + n]);
                cw += pw;
                i += n;
                used += step;
                continue;
            }
        } else {
            i += n;
            used += step;
        }
        if !line.is_empty() {
            draw_text(uc, &line, x, y + top, color, 0);
            line.clear();
            cw = 0;
            top += fh + 4;
            if fh + top > h {
                uc.ret(used);
                return;
            }
        }
    }
    if !line.is_empty() && fh + top <= h {
        draw_text(uc, &line, x, y + top, color, 0);
    }
    uc.ret(used);
}
