
use crate::api::fill;
use crate::gfx;
use crate::machine::{ApiFn, Emu, Mach};
use crate::runtime::{self, Co};

fn sw(uc: &Emu) -> i32 {
    uc.get_data().rt.gfx.w as i32
}

fn sh(uc: &Emu) -> i32 {
    uc.get_data().rt.gfx.h as i32
}

fn s16(v: i32) -> i32 {
    v as i16 as i32
}

fn a16(uc: &Emu, i: u32) -> i32 {
    s16(uc.arg(i) as i32)
}

fn w16(uc: &mut Emu, a: u32, v: i32) {
    let v = v as u16;
    let b = if uc.le() { v.to_le_bytes() } else { v.to_be_bytes() };
    uc.write(a, &b);
}

fn rs16(uc: &Emu, a: u32) -> i32 {
    uc.r16(a) as i16 as i32
}

fn alloc(uc: &mut Emu, size: u32, tag: &'static str) -> u32 {
    if size == 0 {
        return 0;
    }
    let p = uc.get_data_mut().heap.alloc(size, tag, false).unwrap_or(0);
    if p != 0 {
        fill(uc, p, 0, size);
    }
    p
}

fn pool(uc: &mut Emu, size: u32) -> u32 {
    crate::api::mem::gblock_alloc(uc, size)
}

pub fn set_clip(uc: &mut Emu) {
    let (x, y, w, h) = (a16(uc, 0), a16(uc, 1), a16(uc, 2), a16(uc, 3));
    if x <= 0 && y <= 0 && w > 0 && h > 0 {
        gfx::maybe_adopt(uc, w as u32, h as u32);
    }
    uc.get_data_mut().rt.oldlib_clip = [x, y, s16(x + w), s16(y + h)];
    uc.ret((y + h) as u32 & 0xFFFF);
}

pub fn get_clip(uc: &mut Emu) {
    let out = uc.arg(0);
    let [x0, y0, x1, y1] = uc.get_data().rt.oldlib_clip;
    let w = if x1 > x0 { x1 - x0 } else { 0 };
    let h = if y1 > y0 { y1 - y0 } else { 0 };
    if out != 0 {
        for (i, v) in [x0, y0, w, h].into_iter().enumerate() {
            w16(uc, out + 2 * i as u32, v);
        }
    }
    uc.ret(out);
}

fn check_clip_to(uc: &mut Emu, mw: i32, mh: i32) {
    let c = &mut uc.get_data_mut().rt.oldlib_clip;
    if c[2] >= 0 && c[0] <= mw && c[3] >= 0 && c[1] <= mh {
        if c[0] < 0 {
            c[0] = 0;
        }
        if c[2] > mw {
            c[2] = mw;
        }
        if c[3] > mh {
            c[3] = mh;
        }
    } else {
        *c = [0; 4];
    }
}

pub fn check_clip(uc: &mut Emu) {
    let (mw, mh) = (a16(uc, 0), a16(uc, 1));
    check_clip_to(uc, mw, mh);
    let v = uc.arg(0);
    uc.ret(v);
}

pub fn img_height(uc: &mut Emu) {
    let p = uc.arg(0);
    let v = if p != 0 { gfx::img_wh(uc, p).1 & 0xFFFF } else { 0 };
    uc.ret(v);
}

pub fn img_width(uc: &mut Emu) {
    let p = uc.arg(0);
    let v = if p != 0 { gfx::img_wh(uc, p).0 & 0xFFFF } else { 0 };
    uc.ret(v);
}

pub fn to_rgb(uc: &mut Emu) {
    let (r, g, b) = (uc.arg(0) & 0xFF, uc.arg(1) & 0xFF, uc.arg(2));
    uc.ret((((r & 0xF8) << 8) + 8 * (g & 0xFC) + (b >> 3)) & 0xFFFF);
}

#[allow(clippy::too_many_arguments)]
fn clipped_blit(
    uc: &mut Emu,
    dst: u32,
    src: u32,
    mut sx: i32,
    mut sy: i32,
    mut w: i32,
    mut h: i32,
    mut dx: i32,
    mut dy: i32,
    alpha: bool,
) {
    if src == 0 {
        return;
    }
    let [x0, y0, x1, y1] = uc.get_data().rt.oldlib_clip;
    if !(dx + w > x0 && dy + h > y0) {
        return;
    }
    if x0 > dx {
        w = s16(dx - x0 + w);
        sx = s16(sx - (dx - x0));
        dx = x0;
    }
    if y0 > dy {
        h = s16(dy - y0 + h);
        sy = s16(sy - (dy - y0));
        dy = y0;
    }
    if dx + w > x1 {
        w = s16(x1 - dx);
    }
    if w <= 0 {
        return;
    }
    if dy + h > y1 {
        h = s16(y1 - dy);
    }
    if h <= 0 {
        return;
    }
    let dst = if dst != 0 { dst } else { uc.get_data().rt.gfx.img };
    gfx::blit(uc, src, dst, dx, dy, Some(w), Some(h), sx, sy, alpha);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn blit_to_screen(uc: &mut Emu, src: u32, sx: i32, sy: i32, w: i32, h: i32, dx: i32, dy: i32, alpha: bool) {
    let screen = uc.get_data().rt.gfx.img;
    clipped_blit(uc, screen, src, sx, sy, w, h, dx, dy, alpha);
}

fn blit8(uc: &mut Emu, alpha: bool) {
    let (dst, src) = (uc.arg(0), uc.arg(1));
    let (sx, sy, w, h, dx, dy) = (a16(uc, 2), a16(uc, 3), a16(uc, 4), a16(uc, 5), a16(uc, 6), a16(uc, 7));
    clipped_blit(uc, dst, src, sx, sy, w, h, dx, dy, alpha);
    uc.ret(0);
}

pub fn draw_img_clip_ex(uc: &mut Emu) {
    blit8(uc, false);
}

pub fn draw_img_clip_alpha_ex(uc: &mut Emu) {
    blit8(uc, true);
}

fn blit7(uc: &mut Emu, alpha: bool) {
    let screen = uc.get_data().rt.gfx.img;
    let src = uc.arg(0);
    let (sx, sy, w, h, dx, dy) = (a16(uc, 1), a16(uc, 2), a16(uc, 3), a16(uc, 4), a16(uc, 5), a16(uc, 6));
    clipped_blit(uc, screen, src, sx, sy, w, h, dx, dy, alpha);
    uc.ret(0);
}

pub fn draw_img_clip(uc: &mut Emu) {
    blit7(uc, false);
}

pub fn draw_img_clip_alpha(uc: &mut Emu) {
    blit7(uc, true);
}

fn full_screen(uc: &mut Emu, img: u32) {
    let (w, h) = gfx::img_wh(uc, img);
    let (w, h) = (s16(w as i32), s16(h as i32));
    let (cw, ch) = (w.min(sw(uc)).max(0), h.min(sh(uc)).max(0));
    uc.get_data_mut().rt.oldlib_clip = [0, 0, cw, ch];
    let n = (2 * cw * ch) as usize;
    if n != 0 {
        let data = uc.r32(img);
        if let Ok(v) = uc.mem_read_as_vec(data as u64, n) {
            let buf = uc.get_data().rt.gfx.buf;
            uc.write(buf, &v);
        }
    }
}

pub fn draw_full_screen(uc: &mut Emu) {
    let img = uc.arg(0);
    full_screen(uc, img);
    uc.ret(0);
}

pub fn get_lcd_buffer(uc: &mut Emu) {
    let v = uc.get_data().rt.gfx.buf;
    uc.ret(v);
}

pub fn fill_rect(uc: &mut Emu) {
    let (x, y, w, h) = (a16(uc, 1), a16(uc, 2), a16(uc, 3), a16(uc, 4));
    let color = uc.arg(5) as u16;
    if x <= sw(uc) && y <= sh(uc) && x + w >= 0 && y + h >= 0 {
        let (r, b) = (s16(x + w - 1), s16(y + h - 1));
        if r > x && b > y {
            let (l, t) = (x & 0xFFFF, y & 0xFFFF);
            if l <= 0 && t <= 0 {
                gfx::maybe_adopt(uc, (r - x + 1).max(0) as u32, (b - y + 1).max(0) as u32);
            }
            gfx::fill_rect(uc, l, t, r - x + 1, b - y + 1, color);
        }
    }
    uc.ret(0);
}

#[allow(clippy::too_many_arguments)]
fn line_ex(uc: &mut Emu, img: u32, mut x1: i32, mut y1: i32, mut x2: i32, mut y2: i32, color: u32) {
    let (base, stride) = if img != 0 {
        (uc.r32(img), s16(gfx::img_wh(uc, img).0 as i32))
    } else {
        (uc.get_data().rt.gfx.buf, sw(uc))
    };
    let [x0c, y0c, x1c, y1c] = uc.get_data().rt.oldlib_clip;
    if x1 > x2 {
        std::mem::swap(&mut x1, &mut x2);
        std::mem::swap(&mut y1, &mut y2);
    }
    let dx = s16(x2 - x1);
    let mut dy = s16(y2 - y1);
    let mut step = 1;
    if dy < 0 {
        dy = -dy;
        step = -1;
    }
    let (two_dx, two_dy) = (2 * dx, 2 * dy);
    let c = color as u16;
    let pk = if uc.le() { c.to_le_bytes() } else { c.to_be_bytes() };
    let plot = |uc: &mut Emu, x: i32, y: i32| {
        if x0c <= x && x < x1c && y0c <= y && y < y1c {
            uc.write((base as i64 + 2 * y as i64 * stride as i64 + 2 * x as i64) as u32, &pk);
        }
    };
    let (mut x, mut y) = (x1, y1);
    if dx < dy {
        let mut e = s16(two_dx - dy);
        let mut n = dy;
        while n >= 0 {
            plot(uc, x, y);
            if e <= 0 {
                e = s16(e + two_dx);
            } else {
                x = s16(x + 1);
                e = s16(e + two_dx - two_dy);
            }
            n -= 1;
            y = s16(y + step);
        }
    } else {
        let mut e = s16(two_dy - dx);
        let mut n = dx;
        while n >= 0 {
            plot(uc, x, y);
            if e <= 0 {
                e = s16(e + two_dy);
            } else {
                y = s16(y + step);
                e = s16(e + two_dy - two_dx);
            }
            n -= 1;
            x = s16(x + 1);
        }
    }
}

pub fn draw_line_ex(uc: &mut Emu) {
    let img = uc.arg(0);
    let (x1, y1, x2, y2, c) = (a16(uc, 1), a16(uc, 2), a16(uc, 3), a16(uc, 4), uc.arg(5));
    line_ex(uc, img, x1, y1, x2, y2, c);
    uc.ret(0);
}

const PIC_METHODS: &[(u32, &str, ApiFn)] = &[
    (0x18, "DF_PictureLibrary+0x18", pic_create_blank),
    (0x1c, "DF_PictureLibrary+0x1c", pic_load),
    (0x20, "DF_PictureLibrary+0x20", pic_width),
    (0x24, "DF_PictureLibrary+0x24", pic_height),
    (0x28, "DF_PictureLibrary+0x28", pic_fill_rect),
    (0x2c, "DF_PictureLibrary+0x2c", pic_line),
    (0x30, "DF_PictureLibrary+0x30", pic_full_screen),
    (0x34, "DF_PictureLibrary+0x34", pic_draw),
    (0x38, "DF_PictureLibrary+0x38", pic_draw_alpha),
    (0x3c, "DF_PictureLibrary+0x3c", pic_region),
    (0x40, "DF_PictureLibrary+0x40", pic_region_alpha),
    (0x4c, "DF_PictureLibrary+0x4c", pic_set_target),
    (0x50, "DF_PictureLibrary+0x50", pic_release),
];

pub fn init_picture_library(uc: &mut Emu) {
    let (lib, n) = (uc.arg(0), a16(uc, 1));
    let ids = alloc(uc, (2 * n).max(0) as u32, "piclib_ids");
    uc.w32(lib + 12, ids);
    let imgs = alloc(uc, (4 * n).max(0) as u32, "piclib_imgs");
    uc.w32(lib + 16, imgs);
    w16(uc, lib + 20, 0);
    w16(uc, lib + 8, n);
    for &(off, name, f) in PIC_METHODS {
        let t = runtime::method(uc, name, f);
        uc.w32(lib + off, t);
    }
    let line = alloc(uc, 480, "piclib_line");
    uc.w32(lib, line);
    uc.write(lib + 22, &[1]);
    uc.ret(1);
}

fn pic_img(uc: &Emu, lib: u32, idx: i32) -> u32 {
    uc.r32((uc.r32(lib + 16) as i64 + 4 * idx as i64) as u32)
}

fn pic_width(uc: &mut Emu) {
    let (lib, idx) = (uc.arg(0), a16(uc, 1));
    let img = pic_img(uc, lib, idx);
    let v = gfx::img_wh(uc, img).0 & 0xFFFF;
    uc.ret(v);
}

fn pic_height(uc: &mut Emu) {
    let (lib, idx) = (uc.arg(0), a16(uc, 1));
    let img = pic_img(uc, lib, idx);
    let v = gfx::img_wh(uc, img).1 & 0xFFFF;
    uc.ret(v);
}

fn pic_fill_rect(uc: &mut Emu) {
    let lib = uc.arg(0);
    let (x, y, w, h) = (a16(uc, 1), a16(uc, 2), a16(uc, 3), a16(uc, 4));
    let color = uc.arg(5) as u16;
    let line = uc.r32(lib);
    if w > 0 && line != 0 {
        let pk = if uc.le() { color.to_le_bytes() } else { color.to_be_bytes() };
        let row: Vec<u8> = pk.iter().copied().cycle().take(2 * w as usize).collect();
        uc.write(line, &row);
    }
    if uc.get_data().rt.piclib_tmpimg == 0 {
        let n = gfx::header_size(uc);
        let t = alloc(uc, n, "piclib_tmpimg");
        uc.get_data_mut().rt.piclib_tmpimg = t;
    }
    let tmp = uc.get_data().rt.piclib_tmpimg;
    uc.w32(tmp, line);
    gfx::set_img_wh(uc, tmp, w as u32 & 0xFFFF, 1, 0);
    let target = uc.r32(lib + 4);
    let dst = if target != 0 { target } else { uc.get_data().rt.gfx.img };
    for i in 0..h.max(0) {
        clipped_blit(uc, dst, tmp, 0, 0, w, 1, x, s16(y + i), false);
    }
    uc.ret(0);
}

fn pic_line(uc: &mut Emu) {
    let lib = uc.arg(0);
    let img = uc.r32(lib + 4);
    let (x1, y1, x2, y2, c) = (a16(uc, 1), a16(uc, 2), a16(uc, 3), a16(uc, 4), uc.arg(5));
    line_ex(uc, img, x1, y1, x2, y2, c);
    uc.ret(0);
}

fn pic_full_screen(uc: &mut Emu) {
    let (lib, idx) = (uc.arg(0), a16(uc, 1));
    if uc.r32(lib + 4) == 0 {
        let img = pic_img(uc, lib, idx);
        full_screen(uc, img);
    }
    uc.ret(0);
}

fn pic_draw_impl(uc: &mut Emu, alpha: bool) {
    let (lib, idx, x, y) = (uc.arg(0), a16(uc, 1), a16(uc, 2), a16(uc, 3));
    let img = pic_img(uc, lib, idx);
    let (w, h) = gfx::img_wh(uc, img);
    let (w, h) = (w as i32, h as i32);
    let target = uc.r32(lib + 4);
    let dst = if target != 0 { target } else { uc.get_data().rt.gfx.img };
    clipped_blit(uc, dst, img, 0, 0, w, h, x, y, alpha);
    uc.ret(0);
}

fn pic_draw(uc: &mut Emu) {
    pic_draw_impl(uc, false);
}

fn pic_draw_alpha(uc: &mut Emu) {
    pic_draw_impl(uc, true);
}

fn pic_region_impl(uc: &mut Emu, alpha: bool) {
    let (lib, idx) = (uc.arg(0), a16(uc, 1));
    let (dx, dy, sx, sy, w, h) = (a16(uc, 2), a16(uc, 3), a16(uc, 4), a16(uc, 5), a16(uc, 6), a16(uc, 7));
    let target = uc.r32(lib + 4);
    let dst = if target != 0 { target } else { uc.get_data().rt.gfx.img };
    let img = pic_img(uc, lib, idx);
    clipped_blit(uc, dst, img, sx, sy, w, h, dx, dy, alpha);
    uc.ret(0);
}

fn pic_region(uc: &mut Emu) {
    pic_region_impl(uc, false);
}

fn pic_region_alpha(uc: &mut Emu) {
    pic_region_impl(uc, true);
}

fn pic_set_target(uc: &mut Emu) {
    let (lib, img) = (uc.arg(0), uc.arg(1));
    uc.w32(lib + 4, img);
    let (w, h) = if img != 0 {
        let (w, h) = gfx::img_wh(uc, img);
        (s16(w as i32), s16(h as i32))
    } else {
        (sw(uc), sh(uc))
    };
    check_clip_to(uc, s16(w), s16(h));
    uc.ret(w as u32 & 0xFFFF);
}

fn noop(_uc: &mut Emu) {}

pub fn init_repaint_panel(uc: &mut Emu) {
    let p = uc.arg(0);
    let (xy, wh, ud_logic, ud_paint, n) = (uc.arg(1), uc.arg(2), uc.arg(3), uc.arg(4), uc.arg(5));
    init_panel(uc, p, xy, wh, ud_logic, ud_paint, n);
    uc.ret(0);
}

fn panel_tail(uc: &Emu) -> u32 {
    if uc.get_data().rt.gamelib_v3 { 8 } else { 0 }
}

fn init_panel(uc: &mut Emu, p: u32, xy: u32, wh: u32, ud_logic: u32, ud_paint: u32, n: u32) {

    let n = if n > 0x4000 { 0 } else { n };
    let table = pool(uc, 4 * n);
    uc.w32(p + 12, table);
    let n = if table != 0 { n } else { 0 };
    for i in 0..n {
        let e = pool(uc, 8);
        uc.w32(table + 4 * i, e);
    }
    uc.w32(p + 4, 0);
    uc.w32(p + 8, n);
    uc.w32(p + 24, xy);
    uc.w32(p + 28, wh);
    uc.w32(p + 16, ud_logic);
    uc.w32(p + 20, ud_paint);
    let slots: [(u32, &'static str, ApiFn); 5] = [
        (40, "DF_Windows+0x28", panel_add_child),
        (44, "DF_Windows.nullLogic", noop),
        (48, "DF_Windows.nullPaint", noop),
        (56, "DF_Windows+0x38", panel_repaint),
        (52, "DF_Windows+0x34", panel_update),
    ];
    for (off, name, f) in slots {
        let t = runtime::method(uc, name, f);
        uc.w32(p + off, t);
    }
    uc.w32(p + 32, 0);
    let t = runtime::method(uc, "DF_Windows+0x3c", panel_invalidate);
    uc.w32(p + 60, t);
    uc.w32(p + 36, 0);
    invalidate(uc, p, 4, p + 24);
}

const PANEL_MAX: u32 = 512;

fn last_sibling(uc: &Emu, mut p: u32) -> u32 {

    for _ in 0..PANEL_MAX {
        let q = uc.r32(p + 32);
        if q == 0 {
            break;
        }
        p = q;
    }
    p
}

fn panel_add_child(uc: &mut Emu) {
    let (p, child, wh) = (uc.arg(0), uc.arg(1), uc.arg(2));
    if wh == 0 {
        let t = last_sibling(uc, p);
        uc.w32(t + 32, child);
    } else if wh == 1 {
        if uc.r32(p + 36) == 0 {
            uc.w32(p + 36, child);
        } else {
            let t = last_sibling(uc, uc.r32(p + 36));
            uc.w32(t + 32, child);
        }
    }
}

fn add_dirty(uc: &mut Emu, p: u32, rect: u32) {
    let (n, cap) = (uc.r32(p + 4), uc.r32(p + 8));
    if n < cap {
        let e = uc.r32(uc.r32(p + 12) + 4 * n);
        if let Ok(v) = uc.mem_read_as_vec(rect as u64, 8) {
            uc.write(e, &v);
        }
        uc.w32(p + 4, n + 1);
    }
}

fn invalidate(uc: &mut Emu, p: u32, kind: u32, rect: u32) {
    invalidate_in(uc, p, kind, rect, &mut PANEL_MAX.clone());
}

fn invalidate_in(uc: &mut Emu, mut p: u32, kind: u32, rect: u32, left: &mut u32) {
    loop {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let (mut x, mut y, mut w, mut h) = (rs16(uc, rect), rs16(uc, rect + 2), rs16(uc, rect + 4), rs16(uc, rect + 6));
        if x + w < 0 || x > sw(uc) || y + h < 0 || y > sh(uc) {
            x = 0;
            y = 0;
            w = 0;
            h = 0;
        }
        if x < 0 {
            w = s16(w + x);
            x = 0;
        }
        if x + w > sw(uc) {
            w = sw(uc) - x;
        }
        if y + h > sh(uc) {
            h = sh(uc) - y;
        }
        for (i, v) in [x, y, w, h].into_iter().enumerate() {
            w16(uc, rect + 2 * i as u32, v);
        }
        if kind != 2 {
            break;
        }
        add_dirty(uc, p, rect);
        let sib = uc.r32(p + 32);
        if sib != 0 {
            invalidate_in(uc, sib, 2, rect, left);
        }
        p = uc.r32(p + 36);
        if p == 0 {
            return;
        }
    }
    if kind == 4 {
        add_dirty(uc, p, rect);
    }
}

pub fn panel_invalidate(uc: &mut Emu) {
    let (p, kind, rect) = (uc.arg(0), a16(uc, 1), uc.arg(2));
    invalidate(uc, p, kind as u32, rect);
}

fn then_children(uc: &mut Emu, p: u32, method_off: u32, extra: Vec<u32>) -> Co {
    let child = uc.r32(p + 36);
    if child != 0 {
        let f = uc.r32(p + method_off);
        let mut args = vec![child];
        args.extend(extra.iter().copied());
        return Co::Call(f, args, Box::new(move |uc, _| then_sibling(uc, p, method_off, extra)));
    }
    then_sibling(uc, p, method_off, extra)
}

fn then_sibling(uc: &mut Emu, p: u32, method_off: u32, extra: Vec<u32>) -> Co {
    let sib = uc.r32(p + 32);
    if sib != 0 {
        let f = uc.r32(p + method_off);
        let mut args = vec![sib];
        args.extend(extra);
        return Co::Call(f, args, Box::new(|_, _| Co::Done(0)));
    }
    Co::Done(0)
}

fn panel_update(uc: &mut Emu) {
    let p = uc.arg(0);
    let (f, ud) = (uc.r32(p + 44), uc.r32(p + 16));
    let co = Co::Call(f, vec![ud], Box::new(move |uc, _| then_children(uc, p, 52, vec![])));
    runtime::cocall(uc, co);
}

fn repaint_from(uc: &mut Emu, p: u32, i: u32) -> Co {
    if uc.r32(p + 4) > i {
        let e = uc.r32(uc.r32(p + 12) + 4 * i);
        let (x, y, w, h) = (rs16(uc, e), rs16(uc, e + 2), rs16(uc, e + 4), rs16(uc, e + 6));
        uc.get_data_mut().rt.oldlib_clip = [x, y, s16(x + w), s16(y + h)];
        let (f, ud) = (uc.r32(p + 48), uc.r32(p + 20));
        return Co::Call(f, vec![ud], Box::new(move |uc, _| repaint_from(uc, p, i + 1)));
    }
    uc.w32(p + 4, 0);
    then_children(uc, p, 56, vec![])
}

fn panel_repaint(uc: &mut Emu) {
    let p = uc.arg(0);
    let co = repaint_from(uc, p, 0);
    runtime::cocall(uc, co);
}

fn cdiv(a: i32, b: i32) -> i32 {
    if b == 0 {
        0
    } else {
        a / b
    }
}

fn cmod(a: i32, b: i32) -> i32 {
    if b == 0 {
        0
    } else {
        a % b
    }
}

fn free_field(uc: &mut Emu, a: u32) {
    let p = uc.r32(a);
    if p != 0 {
        uc.get_data_mut().heap.free(p);
        uc.w32(a, 0);
    }
}

fn pic_create_blank(uc: &mut Emu) {
    let (lib, w, h) = (uc.arg(0), uc.arg(1) as i32, uc.arg(2) as i32);
    let r = 4 - cmod(w, 4);
    let pad = r - cdiv(r, 4) * 4;
    let (n, cap) = (rs16(uc, lib + 20), rs16(uc, lib + 8));
    if n >= cap {
        uc.ret(0xFFFF_FFFF);
        return;
    }
    let hn = gfx::header_size(uc);
    let img = alloc(uc, hn, "piclib_img");
    let slot = (uc.r32(lib + 16) as i64 + 4 * n as i64) as u32;
    uc.w32(slot, img);
    let size = (2 * (w + pad) * h) as u32;
    let data = if size != 0 {
        uc.get_data_mut().heap.alloc(size, "bigmem", false).unwrap_or(0)
    } else {
        0
    };
    if data != 0 {
        fill(uc, data, 0, size);
    }
    uc.w32(img, data);
    gfx::set_img_wh(uc, img, w as u32 & 0xFFFF, h as u32 & 0xFFFF, 1);
    let ids = uc.r32(lib + 12);
    w16(uc, (ids as i64 + 2 * n as i64) as u32, -1);
    w16(uc, lib + 20, n + 1);
    uc.ret(n as u32);
}

fn pic_load(uc: &mut Emu) {
    crate::api::dfpkg::sync_foreign(uc);
    let lib = uc.arg(0);
    let raw = uc.cstr(uc.arg(1), 256).unwrap_or_default();
    let name = crate::api::dfpkg::latin1(&raw);
    let n = pic_load_name(uc, lib, &name);
    uc.ret(n as u32);
}

fn pic_load_name(uc: &mut Emu, lib: u32, name: &str) -> i32 {
    let idx = crate::api::dfpkg::res_index(uc, name).unwrap_or(0);

    let rid = crate::api::dfpkg::res_id_of_name(uc, name).map(|i| s16(i as i32)).unwrap_or(-1);
    let (n, cap) = (rs16(uc, lib + 20), rs16(uc, lib + 8));
    if rid < 0 || n >= cap {
        return -1;
    }
    let ids = uc.r32(lib + 12);
    for i in 0..n.max(0) {
        if rs16(uc, ids + 2 * i as u32) == s16(rid) {
            return i;
        }
    }
    let hn = gfx::header_size(uc);
    let img = alloc(uc, hn, "piclib_img");
    let slot = (uc.r32(lib + 16) as i64 + 4 * n as i64) as u32;
    uc.w32(slot, img);
    let q = crate::api::dfpkg::res_ptr(uc, idx);
    uc.setreg(0, q);
    uc.setreg(1, img);
    crate::api::gfx_api::img_from_stream(uc);
    w16(uc, (ids as i64 + 2 * n as i64) as u32, rid);
    w16(uc, lib + 20, n + 1);
    n
}

fn pic_release(uc: &mut Emu) {
    let lib = uc.arg(0);
    let flag = uc.r8(lib + 22);
    if flag != 1 {
        uc.ret(flag as u32);
        return;
    }
    let imgs = uc.r32(lib + 16);
    for i in 0..rs16(uc, lib + 20).max(0) as u32 {
        let img = uc.r32(imgs + 4 * i);
        uc.setreg(0, img);
        crate::api::gfx_api::release_image(uc);
        free_field(uc, imgs + 4 * i);
    }
    free_field(uc, lib + 12);
    free_field(uc, lib + 16);
    free_field(uc, lib);
    uc.write(lib + 22, &[0]);
    uc.ret(0);
}

fn font_w(uc: &Emu, full: bool) -> i32 {
    let f = &uc.get_data().rt.font;
    (if full { f.hw } else { f.aw }) as i32
}

fn font_h(uc: &Emu) -> i32 {
    uc.get_data().rt.font.hh as i32
}

pub fn get_font_width(uc: &mut Emu) {
    let v = font_w(uc, true);
    uc.ret(v as u32);
}

pub fn get_font_width_char(uc: &mut Emu) {
    let v = font_w(uc, false);
    uc.ret(v as u32);
}

pub fn get_font_height(uc: &mut Emu) {
    let v = font_h(uc);
    uc.ret(v as u32);
}

fn str_width(uc: &mut Emu, s: &[u8]) -> i32 {
    (crate::api::text::text_width(uc, s) & 0xFFFF) as i32
}

fn bounded(uc: &Emu, p: u32, n: i32) -> Vec<u8> {
    let n = n.clamp(0, 199) as usize;
    if n == 0 || p == 0 {
        return Vec::new();
    }
    let raw = uc.read_guest(p, n).unwrap_or_default();
    match raw.iter().position(|&c| c == 0) {
        Some(z) => raw[..z].to_vec(),
        None => raw,
    }
}

fn rgb888_to_565(c: u32) -> u16 {
    ((((c >> 16) & 0xF8) << 8) + 8 * ((c >> 8) & 0xFC) + ((c & 0xFF) >> 3)) as u16
}

#[allow(clippy::too_many_arguments)]
fn draw_string_ex_impl(uc: &mut Emu, img: u32, s: u32, n: i32, x: u32, y: u32, rgb: u32) {
    let bytes = bounded(uc, s, n);
    crate::api::text::draw_bytes(uc, &bytes, s16((x & 0xFFFF) as i32), s16((y & 0xFFFF) as i32), rgb888_to_565(rgb), img);
}

pub fn draw_string_ex(uc: &mut Emu) {
    let (img, s, n, x, y, c) = (uc.arg(0), uc.arg(1), a16(uc, 2), uc.arg(3), uc.arg(4), uc.arg(5));
    draw_string_ex_impl(uc, img, s, n, x, y, c);
    uc.ret(0);
}

pub fn draw_string(uc: &mut Emu) {
    let screen = uc.get_data().rt.gfx.img;
    let (s, n, x, y, c) = (uc.arg(0), a16(uc, 1), uc.arg(2), uc.arg(3), uc.arg(4));
    draw_string_ex_impl(uc, screen, s, n, x, y, c);
    uc.ret(0);
}

fn rs8(uc: &Emu, a: u32) -> i32 {
    uc.r8(a) as i8 as i32
}

pub fn init_text_box(uc: &mut Emu) {
    let tb = uc.arg(0);
    for (i, off) in [20u32, 22, 24, 26].into_iter().enumerate() {
        let v = uc.arg(2 + i as u32) as i32;
        w16(uc, tb + off, v);
    }
    let t = runtime::method(uc, "TextBox+0x20", tb_set_line_height);
    uc.w32(tb + 32, t);
    uc.w32(tb, 0);
    let rest: [(u32, &'static str, ApiFn); 6] = [
        (36, "TextBox+0x24", tb_set_text),
        (40, "TextBox+0x28", tb_draw),
        (48, "TextBox+0x30", tb_release),
        (28, "TextBox+0x1c", tb_set_rect),
        (44, "TextBox+0x2c", tb_draw_ex),
        (52, "TextBox+0x34", tb_set_style),
    ];
    for (off, name, f) in rest {
        let t = runtime::method(uc, name, f);
        uc.w32(tb + off, t);
    }
    let v = font_h(uc) + 2;
    w16(uc, tb + 6, v);
    w16(uc, tb + 4, 0);
    uc.w32(tb + 12, 0);
    uc.w32(tb + 8, 0);
    uc.ret(v as u32);
}

fn tb_set_rect(uc: &mut Emu) {
    let tb = uc.arg(0);
    for (i, off) in [20u32, 22, 24, 26].into_iter().enumerate() {
        let v = uc.arg(1 + i as u32) as i32;
        w16(uc, tb + off, v);
    }
}

fn tb_set_line_height(uc: &mut Emu) {
    let (tb, v) = (uc.arg(0), uc.arg(1) as i32);
    w16(uc, tb + 6, v);
}

fn tb_set_style(uc: &mut Emu) {
    let (tb, v) = (uc.arg(0), uc.arg(1) as i32);
    w16(uc, tb + 4, v);
}

fn tb_release(uc: &mut Emu) {
    let tb = uc.arg(0);
    free_field(uc, tb + 12);
    free_field(uc, tb + 8);
}

fn tb_set_text(uc: &mut Emu) {
    let (tb, text) = (uc.arg(0), uc.arg(1));
    let (w, h) = (rs16(uc, tb + 24), rs16(uc, tb + 26));
    if !(font_w(uc, true) <= w && font_h(uc) <= h + 2 && text != 0) {
        uc.ret(0);
        return;
    }
    let mut raw = uc.read_upto(text, 0x10000);
    if let Some(z) = raw.iter().position(|&c| c == 0) {
        raw.truncate(z + 1);
    }
    let ch = |i: i32| -> u8 { *raw.get(i as usize).unwrap_or(&0) };
    let seg_width = |uc: &mut Emu, start: i32, stop: i32| -> i32 {
        let b = bounded(uc, text + start as u32, stop - start);
        s16(str_width(uc, &b))
    };
    uc.w32(tb, text);
    let (mut lines, mut last, mut i, mut start) = (0i32, 0i32, 0i32, 0i32);
    while ch(i) != 0 {
        if ch(i) == 10 {
            last = 0;
            while ch(i) == 10 {
                i += 1;
            }
            lines += 1;
            if ch(i) == 0 {
                lines += 1;
            }
            start = i;
        } else {
            let n = if ch(i) & 0x80 != 0 { 2 } else { 1 };
            last = seg_width(uc, start, i + n);
            if last > w {
                lines += 1;
                start = i;
            }
            i += n;
        }
    }
    if last > 0 {
        lines += 1;
    }
    let lines = s16(lines);
    uc.write(tb + 16, &[lines as u8]);
    let per = cdiv(h, rs16(uc, tb + 6)) as i8 as i32;
    uc.write(tb + 17, &[per as u8]);
    let pages = cdiv(per + lines - 1, per);
    uc.write(tb + 18, &[pages as u8, 0]);
    free_field(uc, tb + 12);
    free_field(uc, tb + 8);
    let lens = alloc(uc, lines.max(0) as u32, "textbox_lens");
    uc.w32(tb + 12, lens);
    let starts = alloc(uc, (2 * lines).max(0) as u32, "textbox_starts");
    uc.w32(tb + 8, starts);
    let set_start = |uc: &mut Emu, k: i32, v: i32| w16(uc, starts + 2 * k as u32, v);
    let set_len = |uc: &mut Emu, k: i32, v: i32| uc.write(lens + k as u32, &[v as u8]);
    set_start(uc, 0, 0);
    let (mut line, mut last, mut i, mut start) = (0i32, 0i32, 0i32, 0i32);
    while ch(i) != 0 {
        if ch(i) == 10 {
            last = 0;
            let st = uc.r16(starts + 2 * line as u32) as i32;
            set_len(uc, line, i - st);
            while ch(i) == 10 {
                i += 1;
            }
            line += 1;
            set_start(uc, line, i);
            start = i;
        } else {
            let n = if ch(i) & 0x80 != 0 { 2 } else { 1 };
            last = seg_width(uc, start, i + n);
            if last > w {
                start = i;
                let st = uc.r16(starts + 2 * line as u32) as i32;
                set_len(uc, line, i - st);
                line += 1;
                set_start(uc, line, i);
            }
            i += n;
        }
    }
    if last > 0 {
        let st = uc.r16(starts + 2 * line as u32) as i32;
        set_len(uc, line, i - st);
    }
    uc.ret(0);
}

fn tb_draw_impl(uc: &mut Emu, tb: u32, img: u32, rgb: u32) {
    let (x, mut y) = (rs16(uc, tb + 20), rs16(uc, tb + 22));
    let style = uc.r16(tb + 4);
    let (per, page, lines) = (rs8(uc, tb + 17), rs8(uc, tb + 19), rs8(uc, tb + 16));
    let first = page * per;
    let (mut xoff, mut yoff) = (0, 0);
    if style & 4 != 0 {
        let mut cnt = per;
        if per + first > lines {
            cnt = s16(lines - first);
        }
        yoff = s16(rs16(uc, tb + 26) - (font_h(uc) + 2) * cnt) >> 1;
    }
    let (text, starts, lens) = (uc.r32(tb), uc.r32(tb + 8), uc.r32(tb + 12));
    let mut i = first;
    while rs8(uc, tb + 17) + first > i {
        if rs8(uc, tb + 16) > i {
            let s = (text as i64 + rs16(uc, (starts as i64 + 2 * i as i64) as u32) as i64) as u32;
            let n = rs8(uc, (lens as i64 + i as i64) as u32);
            if style & 2 != 0 {
                let b = bounded(uc, s, n);
                let sw = str_width(uc, &b);
                let bw = rs16(uc, tb + 24);
                xoff = if sw >= bw { 0 } else { s16(cdiv(bw - sw, 2)) };
            }
            let dst = if img != 0 { img } else { uc.get_data().rt.gfx.img };
            draw_string_ex_impl(uc, dst, s, n, (x + xoff) as u32, (y + yoff) as u32, rgb);
            y = s16(uc.r16(tb + 6) as i32 + y);
        }
        i = s16(i + 1);
    }
}

fn tb_draw(uc: &mut Emu) {
    let (tb, c) = (uc.arg(0), uc.arg(1));
    tb_draw_impl(uc, tb, 0, c);
}

fn tb_draw_ex(uc: &mut Emu) {
    let (tb, img, c) = (uc.arg(0), uc.arg(1), uc.arg(2));
    tb_draw_impl(uc, tb, img, c);
}

fn and_clip(uc: &mut Emu, mut x: i32, mut y: i32, mut w: i32, mut h: i32) {
    let [x0, y0, x1, y1] = uc.get_data().rt.oldlib_clip;
    let c = if x + w >= x0 && y + h >= y0 && x1 >= x && y1 >= y {
        if x0 > x {
            w = s16(w - (x0 - x));
            x = x0;
        }
        if y0 > y {
            h = s16(h - (y0 - y));
            y = y0;
        }
        if x + w > x1 {
            w = s16(x1 - x);
        }
        if y + h > y1 {
            h = s16(y1 - y);
        }
        let (w, h) = (w.max(0), h.max(0));
        [x, y, s16(x + w), s16(y + h)]
    } else {
        [0; 4]
    };
    uc.get_data_mut().rt.oldlib_clip = c;
}

fn saved_clip(uc: &Emu) -> [i32; 4] {
    let [x0, y0, x1, y1] = uc.get_data().rt.oldlib_clip;
    [x0, y0, if x1 > x0 { x1 - x0 } else { 0 }, if y1 > y0 { y1 - y0 } else { 0 }]
}

fn restore_clip(uc: &mut Emu, s: [i32; 4]) {
    uc.get_data_mut().rt.oldlib_clip = [s[0], s[1], s16(s[0] + s[2]), s16(s[1] + s[3])];
}

#[allow(clippy::too_many_arguments)]
fn cell(uc: &mut Emu, img: u32, sx: i32, sy: i32, w: i32, h: i32, dx: i32, dy: i32) {
    let screen = uc.get_data().rt.gfx.img;
    clipped_blit(uc, screen, img, s16(sx), s16(sy), s16(w), s16(h), s16(dx), s16(dy), false);
}

fn tiles(start: i32, size: i32, end: i32, limit: i32) -> impl Iterator<Item = (i32, i32)> {
    let size = size.max(0);
    let k = if start < 0 && size > 0 { -start / size } else { 0 };
    let end = if size > 0 { end.min(limit) } else { i32::MIN };
    (k..).map(move |i| (i, start + i * size)).take_while(move |t| t.1 < end)
}

pub fn draw_ui(uc: &mut Emu) {
    let img = uc.arg(0);
    let (x, y, w, h, n) = (a16(uc, 1), a16(uc, 2), a16(uc, 3), a16(uc, 4), a16(uc, 5));
    let (iw, ih) = gfx::img_wh(uc, img);
    let (cw, ch) = (s16(cdiv((iw & 0xFFFF) as i32, n)), s16(cdiv((ih & 0xFFFF) as i32, n)));

    let (cols, rows) = (s16(cdiv(w + cw - 1, cw)).min(512), s16(cdiv(h + ch - 1, ch)).min(512));
    let saved = saved_clip(uc);
    and_clip(uc, x, y, w, h);
    let k = s16(n - 2);
    let (right, last) = (s16(x + w - cw), s16(cw * (k + 1)));
    let row = |uc: &mut Emu, sy: i32, dy: i32| {
        cell(uc, img, 0, sy, cw, ch, x, dy);
        for i in 1..cols {
            cell(uc, img, (cmod(i - 1, k) + 1) * cw, sy, cw, ch, i * cw + x, dy);
        }
        cell(uc, img, last, sy, cw, ch, right, dy);
    };
    row(uc, 0, y);
    for j in 1..rows {
        row(uc, (cmod(j - 1, k) + 1) * ch, j * ch + y);
    }
    row(uc, ch * (k + 1), y + h - ch);
    restore_clip(uc, saved);
    uc.ret(0);
}

pub fn draw_ui_horizontal(uc: &mut Emu) {
    let img = uc.arg(0);
    let (x, y, w) = (a16(uc, 1), a16(uc, 2), a16(uc, 3));
    let (iw, ih) = gfx::img_wh(uc, img);
    let (cw, ch) = (s16((iw & 0xFFFF) as i32 / 3), s16(ih as i32));
    let cols = s16(cdiv(w + cw - 1, cw));
    let saved = saved_clip(uc);
    and_clip(uc, x, y, w, ch);
    cell(uc, img, 0, 0, cw, ch, x, y);
    for i in 1..cols {
        cell(uc, img, cw, 0, cw, ch, i * cw + x, y);
    }
    cell(uc, img, 2 * cw, 0, cw, ch, x + w - cw, y);
    restore_clip(uc, saved);
    uc.ret(0);
}

pub fn draw_ui_single_repeat(uc: &mut Emu) {
    let img = uc.arg(0);
    let (x, y, w, h) = (a16(uc, 1), a16(uc, 2), a16(uc, 3), a16(uc, 4));
    let (iw, ih) = gfx::img_wh(uc, img);
    let (iw, ih) = (s16(iw as i32), s16(ih as i32));
    let saved = saved_clip(uc);
    and_clip(uc, x, y, w, h);
    let (right, bottom) = (x + w, y + h);
    for (_, yy) in tiles(y, ih, bottom + 1, sh(uc)) {
        for (_, xx) in tiles(x, iw, right + 1, sw(uc)) {
            cell(uc, img, 0, 0, iw, ih, xx, yy);
        }
    }
    restore_clip(uc, saved);
    uc.ret(0);
}

pub fn draw_ui_four_x_repeat(uc: &mut Emu) {
    let img = uc.arg(0);
    let (x, y, w, h) = (a16(uc, 1), a16(uc, 2), a16(uc, 3), a16(uc, 4));
    let (iw, ih) = gfx::img_wh(uc, img);
    let (cw, ch) = (((iw & 0xFFFF) >> 1) as i32, s16(ih as i32));
    let saved = saved_clip(uc);
    and_clip(uc, x, y, w, h);
    for (r, yy) in tiles(y, ch, h, sh(uc)) {
        for (c, xx) in tiles(x, cw, w, sw(uc)) {
            cell(uc, img, if (c + r) & 1 != 0 { cw } else { 0 }, 0, cw, ch, xx, yy);
        }
    }
    restore_clip(uc, saved);
    uc.ret(0);
}

#[allow(clippy::too_many_arguments)]
fn draw_number_impl(uc: &mut Emu, dst: u32, img: u32, num: u32, cw: i32, ch: i32, gap: i32, x: i32, y: i32, align: u32) {
    let num = num as i32 as i64;
    let mut v = num.abs();
    let (mut digits, mut q) = (1i32, v);
    while q / 10 != 0 {
        q /= 10;
        digits += 1;
    }
    if num < 0 {
        digits += 1;
    }
    let total = s16(digits * cw + (digits - 1) * gap);
    let mut pos = match align {
        0 => s16(x + total - cw),
        1 => s16((total >> 1) + x - cw),
        2 => s16(x - cw),
        _ => 0,
    };
    let dst = if dst != 0 { dst } else { uc.get_data().rt.gfx.img };
    if v == 0 {
        clipped_blit(uc, dst, img, 0, 0, cw, ch, pos, y, true);
        return;
    }
    loop {
        let (q, rem) = (v / 10, v % 10);
        clipped_blit(uc, dst, img, s16(rem as i32 * cw), 0, cw, ch, pos, y, true);
        pos = s16(pos - (cw + gap));
        v = q;
        if v == 0 {
            break;
        }
    }
    if num < 0 {
        clipped_blit(uc, dst, img, s16(10 * cw), 0, cw, ch, pos, y, true);
    }
}

pub fn draw_image_number_ex(uc: &mut Emu) {
    let (dst, img, num) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let (cw, ch, gap, x, y, align) = (a16(uc, 3), a16(uc, 4), a16(uc, 5), a16(uc, 6), a16(uc, 7), uc.arg(8));
    draw_number_impl(uc, dst, img, num, cw, ch, gap, x, y, align);
    uc.ret(0);
}

pub fn draw_number(uc: &mut Emu) {
    let screen = uc.get_data().rt.gfx.img;
    let (img, num) = (uc.arg(0), uc.arg(1));
    let (cw, ch, gap, x, y, align) = (a16(uc, 2), a16(uc, 3), a16(uc, 4), a16(uc, 5), a16(uc, 6), uc.arg(7));
    draw_number_impl(uc, screen, img, num, cw, ch, gap, x, y, align);
    uc.ret(0);
}

pub fn refres_screen(uc: &mut Emu) {
    let [x0, y0, x1, y1] = uc.get_data().rt.oldlib_clip;
    if x1 - 1 > x0 && y1 - 1 > y0 {
        uc.get_data_mut().rt.gfx.frames += 1;
    }
    uc.ret(0);
}

fn time_word(uc: &mut Emu, off: u32) {
    if uc.get_data().rt.host_bufs.get("oldlib_timebuf").is_none() {
        let b = alloc(uc, 24, "oldlib_time");
        uc.get_data_mut().rt.host_bufs.insert("oldlib_timebuf", b);
    }
    let buf = uc.get_data().rt.host_bufs["oldlib_timebuf"];
    uc.setreg(0, buf);
    crate::api::misc2::current_time(uc);
    let v = uc.r32(buf + off);
    uc.ret(v);
}

pub fn time_word8(uc: &mut Emu) {
    time_word(uc, 8);
}

pub fn time_word4(uc: &mut Emu) {
    time_word(uc, 4);
}

pub fn time_word0(uc: &mut Emu) {
    time_word(uc, 0);
}

pub fn lib_abs(uc: &mut Emu) {
    let v = uc.arg(0) as i32 as i64;
    uc.ret(s16(v.abs() as i32) as u32);
}

pub fn lib_max(uc: &mut Emu) {
    let (a, b) = (uc.arg(0) as i32, uc.arg(1) as i32);
    uc.ret(s16(if a <= b { b } else { a }) as u32);
}

pub fn lib_min(uc: &mut Emu) {
    let (a, b) = (uc.arg(0) as i32, uc.arg(1) as i32);
    uc.ret(s16(if a >= b { b } else { a }) as u32);
}

pub fn lib_random(uc: &mut Emu) {
    let (lo, hi) = (uc.arg(0) as i32, uc.arg(1) as i32);
    let st = uc.get_data().rt.rand_state;
    let st = (1103515245u64.wrapping_mul(st as u64).wrapping_add(12345) & 0x7FFF_FFFF) as u32;
    uc.get_data_mut().rt.rand_state = st;
    let rem = cmod(st as i32, hi.wrapping_sub(lo).wrapping_add(1));
    uc.ret(s16(s16(rem).abs() + lo) as u32);
}

pub fn init_df_actor(uc: &mut Emu) {
    let a = uc.arg(0);
    let (x, y) = (uc.arg(1) as i32, uc.arg(2) as i32);
    w16(uc, a, x);
    w16(uc, a + 2, y);
    let slots: [(u32, &'static str, ApiFn); 7] = [
        (16, "DF_Actor+0x10", actor_load),
        (20, "DF_Actor+0x14", actor_draw),
        (24, "DF_Actor+0x18", actor_draw_at),
        (28, "DF_Actor+0x1c", actor_next),
        (32, "DF_Actor+0x20", actor_set_action),
        (36, "DF_Actor+0x24", actor_last),
        (40, "DF_Actor+0x28", actor_collide),
    ];
    for (off, name, f) in slots {
        let t = runtime::method(uc, name, f);
        uc.w32(a + off, t);
    }
    for off in [6u32, 8, 10, 4] {
        w16(uc, a + off, 0);
    }
    uc.ret(a);
}

fn call_host(uc: &mut Emu, f: ApiFn, args: &[u32]) -> u32 {
    for (i, v) in args.iter().enumerate() {
        uc.setreg(i as u32, *v);
    }
    f(uc);
    uc.reg(0)
}

fn rint(uc: &Emu, buf: u32, pos: &mut u32) -> i32 {
    let b = uc.mem_read_as_vec((buf + *pos) as u64, 4).unwrap_or_else(|_| vec![0; 4]);
    *pos += 4;
    s16(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn rstr(uc: &mut Emu, buf: u32, pos: &mut u32) -> u32 {
    let p = uc.get_data_mut().heap.alloc(4, "df_pos", false).unwrap_or(0);
    uc.w32(p, *pos);
    let r = call_host(uc, crate::api::dfio::read_string, &[buf, p]);
    *pos = uc.r32(p);
    uc.get_data_mut().heap.free(p);
    r
}

fn actor_load(uc: &mut Emu) {
    let (a, lib, name) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let res = call_host(uc, crate::api::dfpkg::df_res_by_name, &[name]);
    let buf = call_host(uc, crate::api::dfio::get_stream_data, &[res]);
    let mut pos = 0u32;
    let head = pool(uc, 20);
    uc.w32(a + 12, head);
    let n = rint(uc, buf, &mut pos);
    let imgs = if n > 0 {
        let p = pool(uc, (2 * n) as u32);
        uc.w32(head, p);
        p
    } else {
        0
    };
    let co = actor_load_images(uc, a, lib, buf, pos, head, imgs, 0, n);
    runtime::cocall(uc, co);
}

#[allow(clippy::too_many_arguments)]
fn actor_load_images(uc: &mut Emu, a: u32, lib: u32, buf: u32, mut pos: u32, head: u32, imgs: u32, i: i32, n: i32) -> Co {
    if i < n {
        let s = rstr(uc, buf, &mut pos);
        let f = uc.r32(lib + 28);
        return Co::Call(
            f,
            vec![lib, s],
            Box::new(move |uc, idx| {
                w16(uc, imgs + 2 * i as u32, idx as i32);
                actor_load_images(uc, a, lib, buf, pos, head, imgs, i + 1, n)
            }),
        );
    }
    actor_load_rest(uc, lib, buf, pos, head);
    Co::Done(0)
}

fn actor_load_rest(uc: &mut Emu, lib: u32, buf: u32, mut pos: u32, head: u32) {
    let n = rint(uc, buf, &mut pos);
    if n > 0 {
        let frames = pool(uc, (10 * n) as u32);
        uc.w32(head + 4, frames);
        for i in 0..n as u32 {
            let f = frames + 10 * i;
            let x0 = rint(uc, buf, &mut pos);
            w16(uc, f, x0);
            let y0 = rint(uc, buf, &mut pos);
            w16(uc, f + 2, y0);
            let x1 = rint(uc, buf, &mut pos);
            w16(uc, f + 4, x1 - x0);
            let y1 = rint(uc, buf, &mut pos);
            w16(uc, f + 6, y1 - y0);
            let img = rint(uc, buf, &mut pos);
            w16(uc, f + 8, img);
        }
    }
    let n = rint(uc, buf, &mut pos);
    w16(uc, head + 8, n);
    if n > 0 {
        let acts = pool(uc, (8 * n) as u32);
        uc.w32(head + 12, acts);
        for i in 0..n as u32 {
            let act = acts + 8 * i;
            let nf = rint(uc, buf, &mut pos);
            w16(uc, act, nf);
            if nf <= 0 {
                continue;
            }
            let fl = pool(uc, (8 * nf) as u32);
            uc.w32(act + 4, fl);
            for j in 0..nf as u32 {
                let fr = fl + 8 * j;
                let dur = rint(uc, buf, &mut pos);
                w16(uc, fr, dur);
                let np = rint(uc, buf, &mut pos);
                w16(uc, fr + 2, np);
                if np <= 0 {
                    continue;
                }
                let parts = pool(uc, (10 * np) as u32);
                uc.w32(fr + 4, parts);
                for k in 0..np as u32 {
                    for m in 0..5u32 {
                        let v = rint(uc, buf, &mut pos);
                        w16(uc, parts + 10 * k + 2 * m, v);
                    }
                }
            }
        }
    }
    uc.w32(head + 16, lib);
    call_host(uc, crate::api::mem::free_big, &[buf]);
}

fn actor_frame(uc: &Emu, a: u32) -> u32 {
    let head = uc.r32(a + 12);
    let act = (uc.r32(head + 12) as i64 + 8 * rs16(uc, a + 6) as i64) as u32;
    (uc.r32(act + 4) as i64 + 8 * rs16(uc, a + 8) as i64) as u32
}

fn actor_draw_from(uc: &mut Emu, a: u32, ox: i32, oy: i32, i: i32) -> Co {
    let head = uc.r32(a + 12);
    if head == 0 || uc.r32(head + 16) == 0 || uc.r32(head + 12) == 0 {
        return Co::Done(0);
    }
    let fr = actor_frame(uc, a);
    if rs16(uc, fr + 2) > i {
        let part = uc.r32(fr + 4) + 10 * i as u32;
        let head = uc.r32(a + 12);
        let f = (uc.r32(head + 4) as i64 + 10 * rs16(uc, part) as i64) as u32;
        let lib = uc.r32(head + 16);
        let img = rs16(uc, (uc.r32(head) as i64 + 2 * rs16(uc, f + 8) as i64) as u32);
        let args = vec![
            lib,
            img as u32,
            s16(rs16(uc, part + 2) + uc.r16(a) as i32 - ox) as u32,
            s16(rs16(uc, part + 4) + uc.r16(a + 2) as i32 - oy) as u32,
            rs16(uc, f) as u32,
            rs16(uc, f + 2) as u32,
            rs16(uc, f + 4) as u32,
            rs16(uc, f + 6) as u32,
            (uc.r16(part + 6) & 0xFF) as u32,
            0,
        ];
        let m = uc.r32(lib + 64);
        return Co::Call(m, args, Box::new(move |uc, _| actor_draw_from(uc, a, ox, oy, s16(i + 1))));
    }
    Co::Done(0)
}

fn actor_draw(uc: &mut Emu) {
    let a = uc.arg(0);
    let co = actor_draw_from(uc, a, 0, 0, 0);
    runtime::cocall(uc, co);
}

fn actor_draw_at(uc: &mut Emu) {
    let (a, ox, oy) = (uc.arg(0), a16(uc, 1), a16(uc, 2));
    let co = actor_draw_from(uc, a, ox, oy, 0);
    runtime::cocall(uc, co);
}

fn actor_duration(uc: &Emu, a: u32) -> i32 {
    let head = uc.r32(a + 12);
    let act = (uc.r32(head + 12) as i64 + 8 * rs16(uc, a + 6) as i64) as u32;
    let (frame, last) = (rs16(uc, a + 8), rs16(uc, act) - 1);
    let fl = uc.r32(act + 4) as i64;
    if last <= frame {
        rs16(uc, (fl + 8 * frame as i64) as u32)
    } else {
        rs16(uc, (fl + 8 * frame as i64 + 8) as u32)
    }
}

fn actor_next(uc: &mut Emu) {
    let a = uc.arg(0);
    let t = uc.r16(a + 10) as i32 + 1;
    w16(uc, a + 10, t);
    let mut r = actor_duration(uc, a);
    if r <= rs16(uc, a + 10) {
        r = s16(uc.r16(a + 8) as i32 + 1);
        w16(uc, a + 8, r);
        let head = uc.r32(a + 12);
        let act = (uc.r32(head + 12) as i64 + 8 * rs16(uc, a + 6) as i64) as u32;
        if rs16(uc, act) <= r {
            w16(uc, a + 8, 0);
            w16(uc, a + 10, 0);
            r = 0;
        }
    }
    uc.ret(r as u32);
}

fn actor_set_action(uc: &mut Emu) {
    let (a, act) = (uc.arg(0), uc.arg(1) as i32);
    let head = uc.r32(a + 12);
    if rs16(uc, a + 6) != act && rs16(uc, head + 8) > act {
        w16(uc, a + 6, act);
        w16(uc, a + 8, 0);
        w16(uc, a + 10, 0);
    }
    uc.ret(a);
}

fn actor_last(uc: &mut Emu) {
    let a = uc.arg(0);
    let head = uc.r32(a + 12);
    let act = (uc.r32(head + 12) as i64 + 8 * rs16(uc, a + 6) as i64) as u32;
    let v = rs16(uc, (uc.r32(act + 4) as i64 + 8 * rs16(uc, act) as i64 - 8) as u32);
    uc.ret(v as u32);
}

fn actor_collide(uc: &mut Emu) {
    let (a, b, ta, tb) = (uc.arg(0), uc.arg(1), uc.arg(2) as i32, uc.arg(3) as i32);
    let (fa, fb) = (actor_frame(uc, a), actor_frame(uc, b));
    let (ha, hb) = (uc.r32(a + 12), uc.r32(b + 12));
    for i in 0..rs16(uc, fa + 2).max(0) as u32 {
        let pa = uc.r32(fa + 4) + 10 * i;
        for j in 0..rs16(uc, fb + 2).max(0) as u32 {
            if rs16(uc, pa + 8) != ta {
                continue;
            }
            let pb = uc.r32(fb + 4) + 10 * j;
            if rs16(uc, pb + 8) != tb {
                continue;
            }
            let ra = (uc.r32(ha + 4) as i64 + 10 * rs16(uc, pa) as i64) as u32;
            let rb = (uc.r32(hb + 4) as i64 + 10 * rs16(uc, pb) as i64) as u32;
            let (ax, ay) = (rs16(uc, pa + 2) + rs16(uc, a), rs16(uc, pa + 4) + rs16(uc, a + 2));
            let (bx, by) = (rs16(uc, pb + 2) + rs16(uc, b), rs16(uc, pb + 4) + rs16(uc, b + 2));
            let (aw, ah) = (rs16(uc, ra + 4), rs16(uc, ra + 6));
            let (bw, bh) = (rs16(uc, rb + 4), rs16(uc, rb + 6));
            if ax + aw - 1 >= bx && bx + bw - 1 >= ax && ay + ah - 1 >= by && by + bh - 1 >= ay {
                uc.ret(1);
                return;
            }
        }
    }
    uc.ret(0);
}

fn lcd_forward(uc: &mut Emu, f: ApiFn, args: &[u32]) {
    for (i, v) in args.iter().take(4).enumerate() {
        uc.setreg(i as u32, *v);
    }
    let sp = uc.reg_read(unicorn_engine::RegisterARM::SP).unwrap_or(0) as u32;
    let extra = &args[args.len().min(4)..];
    let saved = if extra.is_empty() {
        Vec::new()
    } else {
        uc.mem_read_as_vec(sp as u64, 4 * extra.len()).unwrap_or_default()
    };
    for (i, v) in extra.iter().enumerate() {
        uc.w32(sp + 4 * i as u32, *v);
    }
    f(uc);
    if !extra.is_empty() {
        uc.write(sp, &saved);
    }
}

fn u16a(uc: &Emu, i: u32) -> u32 {
    uc.arg(i) & 0xFFFF
}

pub fn draw_vline(uc: &mut Emu) {
    let (x, y, y2, c) = (u16a(uc, 1), u16a(uc, 2), u16a(uc, 4), u16a(uc, 5));
    lcd_forward(uc, crate::api::misc2::draw_line_ex, &[x, y, x, y2, c]);
}

pub fn draw_hline(uc: &mut Emu) {
    let (x, y, x2, c) = (u16a(uc, 1), u16a(uc, 2), u16a(uc, 3), u16a(uc, 5));
    lcd_forward(uc, crate::api::misc2::draw_line_ex, &[x, y, x2, y, c]);
}

pub fn draw_line(uc: &mut Emu) {
    let a: Vec<u32> = (1..6).map(|i| u16a(uc, i)).collect();
    lcd_forward(uc, crate::api::misc2::draw_line_ex, &a);
}

pub fn draw_rect(uc: &mut Emu) {
    let a: Vec<u32> = (1..6).map(|i| u16a(uc, i)).collect();
    lcd_forward(uc, crate::api::misc2::draw_rect_ex, &a);
}

pub fn draw_string_rect_old(uc: &mut Emu) {
    let (s, x, y, w, h, c) = (uc.arg(1), u16a(uc, 2), u16a(uc, 3), uc.arg(4), uc.arg(5), uc.arg(6));
    let x2 = (font_w(uc, true) as u32).wrapping_add(w).wrapping_sub(1) & 0xFFFF;
    lcd_forward(uc, crate::api::text::draw_string_rect, &[s, x, y, x2, h, c]);
}

pub fn num_to_zhifei(uc: &mut Emu) {
    const KEYS: [&str; 11] = [
        "zhifei0", "zhifei1", "zhifei2", "zhifei3", "zhifei4", "zhifei5", "zhifei6", "zhifei7", "zhifei8", "zhifei9",
        "zhifei10",
    ];
    let n = uc.arg(0);
    let key = if (1..=10).contains(&n) { n as usize } else { 0 };
    if let Some(&p) = uc.get_data().rt.host_bufs.get(KEYS[key]) {
        uc.ret(p);
        return;
    }
    let text: Vec<u8> = match key {
        0 => vec![0xA3, 0xB0, 0],
        10 => vec![0xA3, 0xB1, 0xA3, 0xB0, 0],
        k => vec![0xA3, 0xB0 + k as u8, 0],
    };
    let p = alloc(uc, text.len() as u32, "NumToZhiFei");
    uc.write(p, &text);
    uc.get_data_mut().rt.host_bufs.insert(KEYS[key], p);
    uc.ret(p);
}

pub fn init_df_map(uc: &mut Emu) {
    let (m, xy, wh, lib) = (uc.arg(0), uc.arg(1), uc.arg(2), uc.arg(3));
    let sp = uc.reg_read(unicorn_engine::RegisterARM::SP).unwrap_or(0) as u32;
    let (name_p, n) = (uc.r32(sp), uc.r32(sp + 4));
    let raw = uc.cstr(name_p, 256).unwrap_or_default();
    let name: String = raw.iter().map(|&c| c as char).collect();
    map_init(uc, m, xy, wh, lib, &name, n);
    uc.ret(0);
}

fn map_init(uc: &mut Emu, m: u32, xy: u32, wh: u32, lib: u32, name: &str, n: u32) {
    let methods: [(u32, &'static str, ApiFn); 3] = [
        (0x70, "DF_Map+0x70", map_reload),
        (0x74, "DF_Map+0x74", map_set_view),
        (0x78, "DF_Map+0x78", map_move_view),
    ];
    let tail = panel_tail(uc);
    for (off, name, f) in methods {
        let t = runtime::method(uc, name, f);
        uc.w32(m + off - tail, t);
    }
    uc.w32(m + 0x24, lib);
    init_panel(uc, m + 0x28, xy, wh, m, m, n);
    let t = runtime::method(uc, "DF_Map+0x58", map_draw);
    uc.w32(m + 0x58, t);
    w16(uc, m + 0x20, 0);
    w16(uc, m + 0x22, 0);
    map_load(uc, m, name);
}

fn map_load(uc: &mut Emu, m: u32, name: &str) {
    crate::api::dfpkg::sync_foreign(uc);
    let data = crate::api::dfpkg::entry_bytes_by_name(uc, name).unwrap_or_default();
    let raw = if data.first() == Some(&2) {
        cbelib::lz::unpack_entry(&data).unwrap_or_default()
    } else {
        data
    };
    let mut pos = 0usize;
    let rint = |pos: &mut usize| -> i32 {
        if *pos + 4 > raw.len() {
            return 0;
        }
        let v = i32::from_le_bytes([raw[*pos], raw[*pos + 1], raw[*pos + 2], raw[*pos + 3]]);
        *pos += 4;
        v
    };
    let lib = uc.r32(m + 0x24);

    let nset = rint(&mut pos).clamp(0, 256);
    let ids = pool(uc, 2 * nset as u32);
    uc.w32(m + 0x1c, ids);
    for i in 0..nset as u32 {
        let n = raw.get(pos).copied().unwrap_or(0) as usize;
        let s: String = raw
            .get(pos + 1..(pos + 1 + n).min(raw.len()))
            .unwrap_or(&[])
            .iter()
            .map(|&c| c as char)
            .collect();
        pos += 1 + n;
        crate::api::mem::gblock_reserve(uc, n as u32 + 1);
        let idx = pic_load_name(uc, lib, &s);
        w16(uc, ids + 2 * i, idx);
    }
    let (pw, ph, tw, th) = (rint(&mut pos), rint(&mut pos), rint(&mut pos), rint(&mut pos));
    for (i, v) in [pw, ph, tw, th].into_iter().enumerate() {
        uc.w32(m + 4 * i as u32, v as u32);
    }
    let cols = if tw != 0 { cdiv(pw, tw) } else { 0 };
    let rows = if th != 0 { cdiv(ph, th) } else { 0 };
    let (cols, rows) = if cols.max(0) as i64 * rows.max(0) as i64 > 1 << 20 || cols.max(rows) > 1 << 16 { (0, 0) } else { (cols, rows) };
    uc.w32(m + 0x10, cols as u32);
    uc.w32(m + 0x14, rows as u32);

    crate::api::mem::gblock_reserve(uc, 4 * cols.max(0) as u32);
    let pad = crate::api::mem::side_alloc(uc, 4 * (rows.max(0) as u32 + 2), "map_pad_col") + 4;
    let table = crate::api::mem::side_alloc(uc, 4 * (cols.max(0) as u32 + 2), "map_cols") + 4;
    uc.w32(table - 4, pad);
    uc.w32(table + 4 * cols.max(0) as u32, pad);
    uc.w32(m + 0x18, table);
    for c in 0..cols.max(0) as u32 {
        let col = pool(uc, 4 * rows.max(0) as u32);
        uc.w32(table + 4 * c, col);
        let le = uc.le();
        let cells: Vec<u8> = (0..rows.max(0))
            .flat_map(|_| {
                let v = rint(&mut pos);
                if le { v.to_le_bytes() } else { v.to_be_bytes() }
            })
            .collect();
        if col != 0 {
            uc.write(col, &cells);
        }
    }
}

fn map_reload(uc: &mut Emu) {
    let m = uc.arg(0);
    let raw = uc.cstr(uc.arg(1), 256).unwrap_or_default();
    let name: String = raw.iter().map(|&c| c as char).collect();
    map_load(uc, m, &name);
    uc.ret(0);
}

fn map_set_view(uc: &mut Emu) {
    let m = uc.arg(0);
    let (x, y) = (uc.arg(1) as i32, uc.arg(2) as i32);
    w16(uc, m + 0x20, x);
    w16(uc, m + 0x22, y);
    uc.ret(m);
}

fn map_move_view(uc: &mut Emu) {
    let m = uc.arg(0);
    let (dx, dy) = (a16(uc, 1), a16(uc, 2));
    let (x, y) = (rs16(uc, m + 0x20), rs16(uc, m + 0x22));
    w16(uc, m + 0x20, x + dx);
    w16(uc, m + 0x22, y + dy);
    uc.ret(m);
}

fn map_cell(uc: &Emu, m: u32, col: i32, row: i32) -> u32 {
    let colp = uc.r32((uc.r32(m + 0x18) as i64 + 4 * col as i64) as u32);
    uc.r32((colp as i64 + 4 * row as i64) as u32)
}

fn map_draw(uc: &mut Emu) {
    let m = uc.arg(0);
    let (sx, sy) = (rs16(uc, m + 64), rs16(uc, m + 66));
    let (vx, vy) = (rs16(uc, m + 0x20), rs16(uc, m + 0x22));
    let tw = uc.r32(m + 8) as i32;
    let th = uc.r32(m + 12) as i32;
    let cols = uc.r32(m + 16) as i32;
    let rows = uc.r32(m + 20) as i32;
    if tw > 0 && th > 0 {
        let (ox, oy, w, h) = (0, 0, sw(uc), sh(uc));
        let lib = uc.r32(m + 0x24);
        let ids = uc.r32(m + 0x1c);
        let c0 = cdiv(vx + ox, tw).max(0);
        let r0 = cdiv(vy + oy, th).max(0);
        let c1 = cdiv(w + vx + ox + tw - 1, tw).min(cols - 1);
        let r1 = cdiv(h + vy + oy + th - 1, th).min(rows - 1);
        let target = uc.r32(lib + 4);
        let target = if target != 0 { target } else { uc.get_data().rt.gfx.img };
        let mut x = sx - cmod(vx + ox, tw);
        for c in c0..=c1 {
            let mut y = sy - cmod(vy + oy, th);
            for r in r0..=r1 {
                let cell = map_cell(uc, m, c, r);
                let pic = rs16(uc, ids + 2 * ((cell >> 24) & 0xF));
                let img = pic_img(uc, lib, pic);
                let per_row = cdiv(gfx::img_wh(uc, img).0 as i32, tw);
                let frame = (cell & 0xFF_FFFF) as i32;
                if per_row > 0 {
                    clipped_blit(
                        uc,
                        target,
                        img,
                        cmod(frame, per_row) * tw,
                        cdiv(frame, per_row) * th,
                        tw,
                        th,
                        ox + x,
                        oy + y,
                        false,
                    );
                }
                y += th;
            }
            x += tw;
        }
    }
    uc.ret(0);
}

const SC_MAPS: u32 = 1564;
const SC_RECTS: u32 = 1568;
const SC_LIB: u32 = 1572;
const SC_PANEL: u32 = 1576;
const SC_ACTORS: u32 = 940;
const MAP_STRIDE: u32 = 0x84;

pub fn init_df_scene(uc: &mut Emu) {
    let (sc, xy, wh, lib) = (uc.arg(0), uc.arg(1), uc.arg(2), uc.arg(3));
    let sp = uc.reg_read(unicorn_engine::RegisterARM::SP).unwrap_or(0) as u32;
    let (name_p, n, mode, cb) = (uc.r32(sp), uc.r32(sp + 4), uc.r32(sp + 8), uc.r32(sp + 12));
    init_panel(uc, sc + SC_PANEL, xy, wh, sc, sc, n);
    uc.w32(sc + SC_LIB, lib);
    w16(uc, sc + 12, s16(mode as i32));
    let cbs: [(u32, &'static str, ApiFn); 3] = [
        (1620, "DF_Scene.logic", scene_logic),
        (1624, "DF_Scene.paint", scene_paint),
        (1640, "DF_Scene.event", scene_event),
    ];
    let methods: [(u32, &'static str, ApiFn); 7] = [
        (1648, "DF_Scene.SetCamera", scene_set_camera),
        (1652, "DF_Scene.MoveCamera", scene_move_camera),
        (1656, "DF_Scene.SetMapView", scene_set_map_view),
        (1660, "DF_Scene.AddActor", scene_add_actor),
        (1664, "DF_Scene.MoveX", scene_move_x),
        (1668, "DF_Scene.MoveY", scene_move_y),
        (1672, "DF_Scene.StopScript", scene_stop_script),
    ];
    let tail = panel_tail(uc);
    for (off, nm, f) in cbs.into_iter().chain(methods) {
        let off = match off {
            1640 if tail != 0 => continue,
            1648.. => off - tail,
            _ => off,
        };
        let t = runtime::method(uc, nm, f);
        uc.w32(sc + off, t);
    }
    uc.w32(sc + 1552, 0);
    for off in [14u32, 0, 2, 16, 18] {
        w16(uc, sc + off, 0);
    }
    let raw = uc.cstr(name_p, 256).unwrap_or_default();
    let name: String = raw.iter().map(|&c| c as char).collect();
    let co = scene_load(uc, sc, &name, cb);
    runtime::cocall(uc, co);
}

fn scene_load(uc: &mut Emu, sc: u32, name: &str, cb: u32) -> Co {
    crate::api::dfpkg::sync_foreign(uc);
    let data = crate::api::dfpkg::entry_bytes_by_name(uc, name).unwrap_or_default();
    let raw = if data.first() == Some(&2) {
        cbelib::lz::unpack_entry(&data).unwrap_or_default()
    } else {
        data
    };
    let buf = alloc(uc, raw.len().max(4) as u32, "scene_file");
    uc.write(buf, &raw);
    let mut pos = 0u32;
    let sce2 = raw.starts_with(b"SCE2");
    if sce2 {
        pos = 4;
    }
    let rd = |pos: &mut u32| -> i32 {
        let p = *pos as usize;
        *pos += 2;
        if p + 2 > raw.len() {
            return 0;
        }
        i16::from_le_bytes([raw[p], raw[p + 1]]) as i32
    };
    let rs = |pos: &mut u32| -> String {
        let p = *pos as usize;
        let n = raw.get(p).copied().unwrap_or(0) as usize;
        *pos += 1 + n as u32;
        raw.get(p + 1..(p + 1 + n).min(raw.len())).unwrap_or(&[]).iter().map(|&c| c as char).collect()
    };
    let w = rd(&mut pos);
    w16(uc, sc + 4, w);
    let h = rd(&mut pos);
    w16(uc, sc + 6, h);
    let nm = rd(&mut pos).max(0);
    w16(uc, sc + 10, nm);
    let rects = pool(uc, 8 * nm as u32);
    uc.w32(sc + SC_RECTS, rects);
    let maps = pool(uc, MAP_STRIDE * nm as u32);
    uc.w32(sc + SC_MAPS, maps);
    if rs16(uc, sc + 12) == 1 {
        let rb = render_buffer_global(uc);
        w16(uc, rb + 6, 0);
    }
    let (pxy, pwh, lib) = (uc.r32(sc + 1600), uc.r32(sc + 1604), uc.r32(sc + SC_LIB));
    for i in 0..nm as u32 {
        let mn = rs(&mut pos);
        crate::api::mem::gblock_reserve(uc, mn.len() as u32 + 1);
        let m = maps + MAP_STRIDE * i;
        map_init(uc, m, pxy, pwh, lib, &mn, 0);
        let t = runtime::method(uc, "DF_Map+0x7c", map_clip_dx);
        uc.w32(m + 0x7c, t);
        let t = runtime::method(uc, "DF_Map+0x80", map_clip_dy);
        uc.w32(m + 0x80, t);
        if rs16(uc, sc + 12) == 1 {
            let rb = render_buffer_global(uc);
            rb_add_map(uc, rb, m);
        }
        for k in 0..4 {
            let v = rd(&mut pos);
            w16(uc, rects + 8 * i + 2 * k, v);
        }
    }
    let mut tpls: Vec<String> = Vec::new();
    let mut acts: Vec<[i32; 4]> = Vec::new();
    let mut scripts: Vec<(String, [i32; 5])> = Vec::new();
    if sce2 {
        let na = rd(&mut pos);
        if na > 0 {
            let nl = rd(&mut pos).clamp(0, 6);
            w16(uc, sc + 18, nl);
            for i in 0..nl as u32 {
                let v = rd(&mut pos);
                w16(uc, sc + 1540 + 2 * i, v);
            }
            let nt = rd(&mut pos).clamp(0, 19);
            for _ in 0..nt {
                tpls.push(rs(&mut pos));
            }
            for _ in 0..na.min(100) {
                acts.push([rd(&mut pos), rd(&mut pos), rd(&mut pos), rd(&mut pos)]);
            }
        }
        let ns = rd(&mut pos).max(0);
        for _ in 0..ns {
            let script = rs(&mut pos);
            scripts.push((script, std::array::from_fn(|_| rd(&mut pos))));
        }
    }
    let ppos = alloc(uc, 4, "scene_pos");
    uc.w32(ppos, pos);
    let done: crate::api::xs::Fin = Box::new(move |uc| {

        let tab = if scripts.is_empty() { 0 } else { pool(uc, 20 * scripts.len() as u32) };
        if tab != 0 {
            uc.w32(sc + 1560, tab);
        }

        w16(uc, sc + 1556, if tab != 0 { scripts.len() as i32 } else { 0 });
        scene_load_scripts(uc, tab, scripts.into_iter(), 0, Box::new(move |uc| scene_rest(uc, buf, ppos, cb)))
    });
    scene_load_templates(uc, sc, tpls, acts, 0, done)
}

fn scene_load_scripts(
    uc: &mut Emu,
    tab: u32,
    mut scripts: std::vec::IntoIter<(String, [i32; 5])>,
    mut i: u32,
    fin: crate::api::xs::Fin,
) -> Co {

    while let Some((name, v)) = scripts.next() {
        if tab == 0 {
            break;
        }
        crate::api::mem::gblock_reserve(uc, name.len() as u32 + 1);
        let th = crate::api::xs::load_named(uc, &name, 0);
        let e = tab + 20 * i;
        i += 1;
        for (off, v) in [8, 4, 6, 0, 2].into_iter().zip(v) {
            w16(uc, e + off, v);
        }
        uc.w32(e + 12, th.unwrap_or(0));
        uc.write(e + 16, &[th.is_some() as u8]);
        if let Some(t) = th {
            return crate::api::xs::call_co(uc, t, b"Init", Box::new(move |uc| scene_load_scripts(uc, tab, scripts, i, fin)));
        }
    }
    fin(uc)
}

fn scene_rest(uc: &mut Emu, buf: u32, ppos: u32, cb: u32) -> Co {
    let free = move |uc: &mut Emu| {
        let h = &mut uc.get_data_mut().heap;
        h.free(buf);
        h.free(ppos);
        Co::Done(0)
    };
    if cb != 0 { Co::Call(cb, vec![buf, ppos], Box::new(move |uc, _| free(uc))) } else { free(uc) }
}

fn scene_load_templates(uc: &mut Emu, sc: u32, tpls: Vec<String>, acts: Vec<[i32; 4]>, j: usize, done: crate::api::xs::Fin) -> Co {
    if j < tpls.len() {
        let a = sc + 60 + 44 * j as u32;
        call_host(uc, init_df_actor, &[a, 0, 0]);
        let id = crate::api::dfpkg::res_id_of_name(uc, &tpls[j]).map(|i| i as i32).unwrap_or(-1);
        w16(uc, sc + 20 + 2 * j as u32, id);
        w16(uc, sc + 14, j as i32 + 1);
        let name = pool(uc, tpls[j].len() as u32 + 1);
        let bytes: Vec<u8> = tpls[j].chars().map(|c| c as u8).chain(std::iter::once(0)).collect();
        uc.write(name, &bytes);
        let f = uc.r32(a + 16);
        let lib = uc.r32(sc + SC_LIB);
        return Co::Call(
            f,
            vec![a, lib, name],
            Box::new(move |uc, _| scene_load_templates(uc, sc, tpls, acts, j + 1, done)),
        );
    }
    for (k, ac) in acts.iter().enumerate() {
        let a = pool(uc, 44);
        call_host(uc, init_df_actor, &[a, ac[1] as u32, ac[2] as u32]);
        uc.w32(sc + SC_ACTORS + 4 * k as u32, a);
        let t = (ac[0].max(0) as u32).min(18);
        let head = uc.r32(sc + 60 + 44 * t + 12);
        uc.w32(a + 12, head);
        w16(uc, sc + 1340 + 2 * k as u32, k as i32);
        w16(uc, a + 4, ac[3]);
    }
    w16(uc, sc + 16, acts.len() as i32);
    done(uc)
}

fn scene_maps(uc: &Emu, sc: u32) -> Vec<u32> {
    let n = rs16(uc, sc + 10).max(0) as u32;
    let base = uc.r32(sc + SC_MAPS);
    (0..n).map(|i| base + MAP_STRIDE * i).collect()
}

fn scene_set_map_view(uc: &mut Emu) {
    let (sc, x, y) = (uc.arg(0), uc.arg(1), uc.arg(2));
    for m in scene_maps(uc, sc) {
        call_host(uc, map_set_view, &[m, x, y]);
    }
    uc.ret(0);
}

fn scene_set_camera(uc: &mut Emu) {
    let (sc, x, y) = (uc.arg(0), uc.arg(1), uc.arg(2));
    for m in scene_maps(uc, sc) {
        call_host(uc, map_set_view, &[m, x, y]);
    }
    w16(uc, sc, s16(x as i32));
    w16(uc, sc + 2, s16(y as i32));
    uc.ret(0);
}

fn scene_move_camera(uc: &mut Emu) {
    let (sc, dx, dy) = (uc.arg(0), uc.arg(1), uc.arg(2));
    for m in scene_maps(uc, sc) {
        call_host(uc, map_move_view, &[m, dx, dy]);
    }
    let (x, y) = (rs16(uc, sc), rs16(uc, sc + 2));
    w16(uc, sc, x + s16(dx as i32));
    w16(uc, sc + 2, y + s16(dy as i32));
    uc.ret(0);
}

fn scene_move_axis(uc: &mut Emu, f: ApiFn) {
    let (sc, x, y, d) = (uc.arg(0), a16(uc, 1), a16(uc, 2), uc.arg(3));
    let Some(&m) = scene_maps(uc, sc).first() else {
        uc.ret(d);
        return;
    };
    let r = uc.r32(sc + SC_RECTS);
    let (ox, oy) = (rs16(uc, r), rs16(uc, r + 2));
    let v = call_host(uc, f, &[m, s16(x - ox) as u32, s16(y - oy) as u32, d]);
    uc.ret(v);
}

fn scene_move_x(uc: &mut Emu) {
    scene_move_axis(uc, map_clip_dx);
}

fn scene_move_y(uc: &mut Emu) {
    scene_move_axis(uc, map_clip_dy);
}

fn scene_stop_script(uc: &mut Emu) {
    let (sc, h) = (uc.arg(0), uc.arg(1));
    let tab = uc.r32(sc + 1560);
    for i in 0..rs16(uc, sc + 1556).max(0) as u32 {
        let e = tab + 20 * i;
        if uc.r8(e + 16) != 0 && uc.r32(e + 12) == h {
            uc.write(e + 16, &[0]);
            break;
        }
    }
    uc.ret(0);
}

fn scene_add_actor(uc: &mut Emu) {
    let (sc, name_p, x, y) = (uc.arg(0), uc.arg(1), uc.arg(2), uc.arg(3));
    let raw = uc.cstr(name_p, 256).unwrap_or_default();
    let name: String = raw.iter().map(|&c| c as char).collect();
    let id = crate::api::dfpkg::res_id_of_name(uc, &name).map(|i| i as i32).unwrap_or(-1);
    let nt = rs16(uc, sc + 14).max(0);
    let found = (0..nt).find(|&i| rs16(uc, sc + 20 + 2 * i as u32) == s16(id));
    let co = match found {
        Some(t) => scene_add_actor_done(uc, sc, t as u32, x, y),
        None if nt < 19 => {
            let a = sc + 60 + 44 * nt as u32;
            call_host(uc, init_df_actor, &[a, 0, 0]);
            w16(uc, sc + 20 + 2 * nt as u32, id);
            w16(uc, sc + 14, nt + 1);
            let (f, lib) = (uc.r32(a + 16), uc.r32(sc + SC_LIB));
            Co::Call(f, vec![a, lib, name_p], Box::new(move |uc, _| scene_add_actor_done(uc, sc, nt as u32, x, y)))
        }
        None => Co::Done(0),
    };
    runtime::cocall(uc, co);
}

fn scene_add_actor_done(uc: &mut Emu, sc: u32, t: u32, x: u32, y: u32) -> Co {
    let n = rs16(uc, sc + 16);
    if n >= 100 {
        return Co::Done(0);
    }
    let a = pool(uc, 44);
    call_host(uc, init_df_actor, &[a, x, y]);
    uc.w32(sc + SC_ACTORS + 4 * n as u32, a);
    let head = uc.r32(sc + 60 + 44 * t + 12);
    uc.w32(a + 12, head);
    w16(uc, sc + 1340 + 2 * n as u32, n);
    let ay = rs16(uc, a + 2);
    for i in 0..n {
        let k = rs16(uc, sc + 1340 + 2 * i as u32).max(0) as u32;
        let other = uc.r32(sc + SC_ACTORS + 4 * k);
        if rs16(uc, other + 2) > ay {
            let mut j = n;
            while j > i {
                let v = rs16(uc, sc + 1340 + 2 * (j - 1) as u32);
                w16(uc, sc + 1340 + 2 * j as u32, v);
                j -= 1;
            }
            w16(uc, sc + 1340 + 2 * i as u32, n);
            break;
        }
    }
    if rs16(uc, sc + 18) == 0 {
        w16(uc, sc + 18, 1);
        w16(uc, sc + 1540, 0);
    }
    w16(uc, sc + 16, n + 1);
    Co::Done(n as u32)
}

fn scene_logic(uc: &mut Emu) {
    let sc = uc.arg(0);
    let n = rs16(uc, sc + 16).max(0) as u32;
    let calls: Vec<(u32, Vec<u32>)> = (0..n)
        .map(|k| uc.r32(sc + SC_ACTORS + 4 * k))
        .map(|a| (uc.r32(a + 28), vec![a]))
        .collect();
    let co = scene_calls(uc, calls, Box::new(move |uc| scene_scripts_from(uc, sc, 0, false)));
    runtime::cocall(uc, co);
}

fn scene_event(uc: &mut Emu) {
    let (sc, ty, p) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let k = if p != 0 { uc.r32(p) } else { 0 };
    if (ty == 0 && k == 0x4000) || k == 0x20 {
        let co = scene_scripts_from(uc, sc, 0, true);
        runtime::cocall(uc, co);
    } else {
        uc.ret(0);
    }
}

fn scene_script_hit(uc: &Emu, sc: u32, e: u32) -> bool {
    let p = uc.r32(sc + 1552);
    if p == 0 {
        return false;
    }
    let near = |a: i32, half: i32, b: i32| a - half <= b && b <= a + half;
    near(rs16(uc, e), rs16(uc, e + 4) >> 1, rs16(uc, p))
        && near(rs16(uc, e + 2), rs16(uc, e + 6) >> 1, rs16(uc, p + 2))
}

fn scene_scripts_from(uc: &mut Emu, sc: u32, from: u32, event: bool) -> Co {
    let mut i = from;

    while (i as i32) < rs16(uc, sc + 1556) {
        let e = uc.r32(sc + 1560) + 20 * i;
        i += 1;
        if uc.r8(e + 16) == 0 {
            continue;
        }
        let run = match rs16(uc, e + 8) {
            0 => !event,
            1 => !event && scene_script_hit(uc, sc, e),
            2 => (event || uc.r32(sc + 1552) != 0 && uc.get_data().rt.keys_down & 0x4020 != 0) && scene_script_hit(uc, sc, e),
            _ => false,
        };
        if run {
            let th = uc.r32(e + 12);
            return crate::api::xs::trigger_co(uc, th, Box::new(move |uc| scene_scripts_from(uc, sc, i, event)));
        }
    }
    Co::Done(0)
}

fn scene_paint(uc: &mut Emu) {
    let sc = uc.arg(0);
    for m in scene_maps(uc, sc) {
        call_host(uc, map_draw, &[m]);
    }
    let (cx, cy) = (rs16(uc, sc) - rs16(uc, sc + 1600), rs16(uc, sc + 2) - rs16(uc, sc + 1602));
    let mut calls: Vec<(u32, Vec<u32>)> = Vec::new();
    let n = rs16(uc, sc + 16).max(0) as u32;
    for j in 0..rs16(uc, sc + 18).max(0) as u32 {
        let layer = uc.r16(sc + 1540 + 2 * j);
        for k in 0..n {
            let a = uc.r32(sc + SC_ACTORS + 4 * k);
            if uc.r16(a + 4) == layer {
                calls.push((uc.r32(a + 24), vec![a, s16(cx) as u32, s16(cy) as u32]));
            }
        }
    }
    let co = scene_calls(uc, calls, Box::new(|_| Co::Done(0)));
    runtime::cocall(uc, co);
}

fn scene_calls(uc: &mut Emu, mut calls: Vec<(u32, Vec<u32>)>, fin: crate::api::xs::Fin) -> Co {
    if calls.is_empty() {
        return fin(uc);
    }
    let (f, args) = calls.remove(0);
    Co::Call(f, args, Box::new(move |uc, _| scene_calls(uc, calls, fin)))
}

fn map_clip_dx(uc: &mut Emu) {
    let (m, x, y, d) = (uc.arg(0), a16(uc, 1), a16(uc, 2), uc.arg(3) as i32);
    let end = x + d;
    if end <= 0 {
        uc.ret(s16(-x) as u32);
        return;
    }
    let lim = uc.r32(m) as i32 - 1;
    if end >= lim {
        uc.ret(s16(lim - x) as u32);
        return;
    }
    let (tw, th) = (uc.r32(m + 8) as i32, uc.r32(m + 12) as i32);
    if tw <= 0 || th <= 0 {
        uc.ret(d as u32);
        return;
    }
    let (c0, c1) = (x / tw, end / tw);
    if c0 != c1 {
        let row = y / th;
        let a = map_cell(uc, m, c0, row) >> 28;
        let b = map_cell(uc, m, c1, row) >> 28;
        if d < 0 && (a & 1 != 0 || b & 4 != 0) {
            uc.ret(s16(tw * c0 - x) as u32);
            return;
        }
        if d > 0 && (a & 4 != 0 || b & 1 != 0) {
            uc.ret(s16(tw * c1 - 1 - x) as u32);
            return;
        }
    }
    uc.ret(d as u32);
}

fn map_clip_dy(uc: &mut Emu) {
    let (m, x, y, d) = (uc.arg(0), a16(uc, 1), a16(uc, 2), uc.arg(3) as i32);
    let end = y + d;
    if end <= 0 {
        uc.ret(s16(-y) as u32);
        return;
    }
    let lim = uc.r32(m + 4) as i32 - 1;
    if end >= lim {
        uc.ret(s16(lim - y) as u32);
        return;
    }
    let (tw, th) = (uc.r32(m + 8) as i32, uc.r32(m + 12) as i32);
    if tw <= 0 || th <= 0 {
        uc.ret(d as u32);
        return;
    }
    let (r0, r1) = (y / th, end / th);
    if r0 != r1 {
        let col = x / tw;
        let a = map_cell(uc, m, col, r0) >> 28;
        let b = map_cell(uc, m, col, r1) >> 28;
        if d < 0 && (a & 2 != 0 || b & 8 != 0) {
            uc.ret(s16(th * r0 - y) as u32);
            return;
        }
        if d > 0 && (a & 8 != 0 || b & 2 != 0) {
            uc.ret(s16(th * r1 - 1 - y) as u32);
            return;
        }
    }
    uc.ret(d as u32);
}

fn render_buffer_global(uc: &mut Emu) -> u32 {
    let p = uc.get_data().rt.df_render_buffer;
    if p != 0 {
        return p;
    }
    let p = alloc(uc, 0x80, "df_render_buffer");
    uc.get_data_mut().rt.df_render_buffer = p;
    p
}

pub fn get_render_buffer(uc: &mut Emu) {
    let p = render_buffer_global(uc);
    uc.ret(p);
}

pub fn get_vscroll_buffer(uc: &mut Emu) {
    let mut p = uc.get_data().rt.df_vscroll_buffer;
    if p == 0 {
        p = alloc(uc, 0x100, "df_vscroll_buffer");
        uc.get_data_mut().rt.df_vscroll_buffer = p;
    }
    uc.ret(p);
}

pub fn init_df_map_render_buffer(uc: &mut Emu) {
    let (rb, gfx_obj, xy, wh) = (uc.arg(0), uc.arg(1), uc.arg(2), uc.arg(3));
    let rb = if rb == 0 { render_buffer_global(uc) } else { rb };
    let sp = uc.reg_read(unicorn_engine::RegisterARM::SP).unwrap_or(0) as u32;
    let n = uc.r32(sp);
    init_panel(uc, rb + 40, xy, wh, rb, rb, n);
    let methods: [(u32, &'static str, ApiFn); 4] = [
        (88, "DF_MapRenderBuffer.paint", rb_paint),
        (112, "DF_MapRenderBuffer+0x70", rb_add),
        (116, "DF_MapRenderBuffer+0x74", rb_set_view),
        (120, "DF_MapRenderBuffer+0x78", rb_move_view),
    ];
    for (off, nm, f) in methods {
        let off = if off >= 112 { off - panel_tail(uc) } else { off };
        let t = runtime::method(uc, nm, f);
        uc.w32(rb + off, t);
    }
    uc.w32(rb + 16, wh);
    uc.w32(rb + 36, gfx_obj);
    uc.write(rb, &[1]);
    w16(uc, rb + 6, 0);
    let (w, h) = (rs16(uc, rb + 16), rs16(uc, rb + 18));
    w16(uc, rb + 8, -w);
    w16(uc, rb + 10, -h);
    w16(uc, rb + 12, 0);
    w16(uc, rb + 14, 0);
    uc.ret(0);
}

fn rb_maps(uc: &Emu, rb: u32) -> Vec<u32> {
    let n = rs16(uc, rb + 6).clamp(0, 4) as u32;
    (0..n).map(|i| uc.r32(rb + 20 + 4 * i)).filter(|&m| m != 0).collect()
}

fn rb_add_map(uc: &mut Emu, rb: u32, m: u32) {
    let n = rs16(uc, rb + 6);
    if (0..4).contains(&n) {
        uc.w32(rb + 20 + 4 * n as u32, m);
        w16(uc, rb + 6, n + 1);
    }
}

fn rb_add(uc: &mut Emu) {
    let (rb, m) = (uc.arg(0), uc.arg(1));
    rb_add_map(uc, rb, m);
    uc.ret(rb);
}

pub fn rb_paint(uc: &mut Emu) {
    let rb = uc.arg(0);
    for m in rb_maps(uc, rb) {
        call_host(uc, map_draw, &[m]);
    }
    uc.ret(0);
}

fn rb_set_view_at(uc: &mut Emu, rb: u32, x: i32, y: i32) {
    for m in rb_maps(uc, rb) {
        call_host(uc, map_set_view, &[m, x as u32, y as u32]);
    }
    w16(uc, rb + 12, x);
    w16(uc, rb + 14, y);
    let (w, h) = (rs16(uc, rb + 16), rs16(uc, rb + 18));
    w16(uc, rb + 8, x - w);
    w16(uc, rb + 10, y - h);
}

fn rb_set_view(uc: &mut Emu) {
    let (rb, x, y) = (uc.arg(0), a16(uc, 1), a16(uc, 2));
    rb_set_view_at(uc, rb, x, y);
    uc.ret(0);
}

fn rb_move_by(uc: &mut Emu, rb: u32, dx: i32, dy: i32) {
    for m in rb_maps(uc, rb) {
        call_host(uc, map_move_view, &[m, dx as u32, dy as u32]);
    }
    let (x, y) = (rs16(uc, rb + 12), rs16(uc, rb + 14));
    w16(uc, rb + 12, x + dx);
    w16(uc, rb + 14, y + dy);
}

fn rb_move_view(uc: &mut Emu) {
    let (rb, dx, dy) = (uc.arg(0), a16(uc, 1), a16(uc, 2));
    rb_move_by(uc, rb, dx, dy);
    uc.ret(0);
}

pub fn init_df_map_vscroll_buffer(uc: &mut Emu) {
    let (vb, gfx_obj, xy, wh) = (uc.arg(0), uc.arg(1), uc.arg(2), uc.arg(3));
    let (n, tw, th) = (uc.arg(4), a16(uc, 5), a16(uc, 6));
    init_panel(uc, vb + 44, xy, wh, vb, vb, n);
    let methods: [(u32, &'static str, ApiFn); 4] = [
        (92, "DF_MapVScollBuffer.paint", vb_paint),
        (116, "DF_MapVScollBuffer+0x74", vb_add),
        (120, "DF_MapVScollBuffer+0x78", vb_move_view),
        (124, "DF_MapVScollBuffer+0x7c", vb_set_view),
    ];
    for (off, nm, f) in methods {
        let off = if off >= 116 { off - panel_tail(uc) } else { off };
        let t = runtime::method(uc, nm, f);
        uc.w32(vb + off, t);
    }
    uc.w32(vb + 16, wh);
    w16(uc, vb + 20, tw);
    w16(uc, vb + 22, th);
    uc.w32(vb + 40, gfx_obj);
    w16(uc, vb + 2, 0);
    w16(uc, vb + 4, -1);
    uc.ret(0xFFFF_FFFF);
}

fn vb_maps(uc: &Emu, vb: u32) -> Vec<u32> {
    let n = rs16(uc, vb + 2).clamp(0, 4) as u32;
    (0..n).map(|i| uc.r32(vb + 24 + 4 * i)).filter(|&m| m != 0).collect()
}

fn vb_add(uc: &mut Emu) {
    let (vb, m) = (uc.arg(0), uc.arg(1));
    let n = rs16(uc, vb + 2);
    if (0..4).contains(&n) {
        uc.w32(vb + 24 + 4 * n as u32, m);
        w16(uc, vb + 2, n + 1);
    }
    uc.ret(vb);
}

fn vb_paint(uc: &mut Emu) {
    let vb = uc.arg(0);
    let (x, y) = (rs16(uc, vb + 68), rs16(uc, vb + 70));
    let (w, h) = (rs16(uc, vb + 16), rs16(uc, vb + 18));
    if rs16(uc, vb + 4) < 0 {
        w16(uc, vb + 4, h);
        let th = rs16(uc, vb + 22);
        w16(uc, vb + 6, h + th);
    }
    uc.get_data_mut().rt.oldlib_clip = [x, y, s16(x + w), s16(y + h)];
    for m in vb_maps(uc, vb) {
        call_host(uc, map_draw, &[m]);
    }
    uc.ret(0);
}

fn vb_move_view(uc: &mut Emu) {
    let (vb, dx, dy) = (uc.arg(0), a16(uc, 1), a16(uc, 2));
    for m in vb_maps(uc, vb) {
        call_host(uc, map_move_view, &[m, dx as u32, dy as u32]);
    }
    let (y, x) = (rs16(uc, vb + 6), rs16(uc, vb + 8));
    w16(uc, vb + 6, y + dy);
    w16(uc, vb + 8, x + dx);
    uc.ret(0);
}

fn vb_set_view(uc: &mut Emu) {
    let (vb, x, y) = (uc.arg(0), a16(uc, 1), a16(uc, 2));
    for m in vb_maps(uc, vb) {
        call_host(uc, map_set_view, &[m, x as u32, y as u32]);
    }
    w16(uc, vb + 8, x);
    uc.ret(0);
}

pub fn collection_test(uc: &mut Emu) {
    let [a, aw, b, bw] = [0, 1, 2, 3].map(|i| uc.arg(i));
    let hit = [0u32, 16].iter().all(|&k| {
        let v = |r: u32| s16((r >> k) as i32);
        v(a) + v(aw) > v(b) && v(b) + v(bw) > v(a)
    });
    uc.ret(u32::from(hit));
}

pub fn get_text_line(uc: &mut Emu) {
    let s = uc.cstr(uc.arg(0), 4096).unwrap_or_default();
    let width = uc.arg(1) as i32;
    let (full, half) = (font_w(uc, true), font_w(uc, false));
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let (mut w, mut i, mut lines) = (0i32, 0usize, 0u32);
    while at(i) != 0 {
        if at(i) == b'\n' {
            w = 0;
            while at(i) == b'\n' {
                i += 1;
            }
            lines += 1;
            continue;
        }
        let two = at(i) & 0x80 != 0;
        let step = if two { 2 } else { 1 };
        w += if two { full } else { str_width(uc, &[at(i)]) + half };
        if w > width {
            lines += 1;
            let c = at(i + step);
            w = if c & 0x80 != 0 {
                full
            } else if c == 0 {
                0
            } else {
                str_width(uc, &[c])
            };
        }
        i += step;
    }
    uc.ret(lines + u32::from(w > 0));
}

pub fn talk_repaint(uc: &mut Emu) {
    let l = uc.arg(0);
    let v = [1, 2, 3, 4].map(|i| a16(uc, i));
    let n = rs16(uc, l + 4);
    if n >= 0 && n < rs16(uc, l + 6) {
        let r = uc.r32(uc.r32(l) + 4 * n as u32);
        for (i, x) in v.into_iter().enumerate() {
            w16(uc, r + 2 * i as u32, x);
        }
        w16(uc, l + 4, n + 1);
    }
    uc.ret(l);
}

pub fn init_talker(uc: &mut Emu) {
    let (t, l) = (uc.arg(0), uc.arg(1));
    uc.w32(t, l);
    let f = runtime::method(uc, "Talker+0x4", talker_send);
    uc.w32(t + 4, f);
    uc.ret(t);
}

fn talker_send(uc: &mut Emu) {
    let l = uc.r32(uc.arg(0));
    let args = vec![l, uc.arg(1), uc.arg(2), uc.arg(3), uc.arg(4)];
    let co = Co::Call(uc.r32(l + 8), args, Box::new(|_, v| Co::Done(v)));
    runtime::cocall(uc, co);
}

pub fn init_listener(uc: &mut Emu) {
    init_listener_slots(uc, 4);
}

pub fn init_listener_v3(uc: &mut Emu) {
    init_listener_slots(uc, 1);
}

fn init_listener_slots(uc: &mut Emu, used: usize) {
    let (l, mem, n) = (uc.arg(0), uc.arg(1), a16(uc, 2));
    w16(uc, l + 6, n);
    w16(uc, l + 4, 0);
    let slots: [(u32, &'static str, ApiFn); 4] = [
        (8, "Listener+0x8", talk_repaint),
        (12, "Listener+0xc", noop),
        (16, "Listener+0x10", talk_repaint),
        (20, "Listener+0x14", init_talker),
    ];
    for (off, nm, f) in slots.into_iter().take(used) {
        let t = runtime::method(uc, nm, f);
        uc.w32(l + off, t);
    }
    if n <= 0 {
        uc.w32(l, 0);
        uc.ret(0);
        return;
    }
    let co = Co::Call(
        uc.r32(mem + 12),
        vec![mem, 4 * n as u32],
        Box::new(move |uc, tab| {
            uc.w32(l, tab);
            listener_rects(uc, mem, tab, n as u32)
        }),
    );
    runtime::cocall(uc, co);
}

fn listener_rects(uc: &mut Emu, mem: u32, tab: u32, left: u32) -> Co {
    if left == 0 || tab == 0 {
        return Co::Done(0);
    }
    let i = left - 1;
    Co::Call(
        uc.r32(mem + 12),
        vec![mem, 8],
        Box::new(move |uc, r| {
            uc.w32(tab + 4 * i, r);
            listener_rects(uc, mem, tab, i)
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::tiles;

    #[test]
    fn tiles_only_cover_the_screen() {
        assert_eq!(tiles(0, 10, 25, 240).collect::<Vec<_>>(), [(0, 0), (1, 10), (2, 20)]);
        assert_eq!(tiles(-25, 10, 5, 240).collect::<Vec<_>>(), [(2, -5)]);
        assert_eq!(tiles(0, 0, 100, 240).count(), 0);
        assert_eq!(tiles(0, -3, 100, 240).count(), 0);

        assert_eq!(tiles(32000, 100, 65000, 240).count(), 0);
        assert_eq!(tiles(-32768, 1, 65000, 240).count(), 240 + 0);
    }
}
