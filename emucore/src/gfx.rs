
use crate::machine::{Emu, Mach};

pub fn stride_of(w: u32) -> u32 {
    w + ((4u32.wrapping_sub(w)) & 3)
}

pub struct Gfx {

    pub buf: u32,

    pub img: u32,
    pub w: u32,
    pub h: u32,

    pub bytes: u32,

    pub fixed: bool,

    pub frames: u64,

    pub wide: bool,

    pub headers: (u32, u32),

    pub scratch: (Vec<u8>, Vec<u8>, Vec<u8>),
}

impl Default for Gfx {
    fn default() -> Self {
        Gfx {
            buf: 0,
            img: 0,
            w: 240,
            h: 400,
            bytes: 240 * 400 * 2,
            fixed: false,
            frames: 0,
            wide: false,
            headers: (0, 0),
            scratch: Default::default(),
        }
    }
}

pub fn init_fb(uc: &mut Emu, w: u32, h: u32) {
    let bytes = w * h * 2;

    let room = bytes.max(240 * 400 * 2);
    let buf = uc
        .get_data_mut()
        .heap
        .alloc(room, "LCD", true)
        .expect("帧缓冲分配失败");
    crate::api::fill(uc, buf, 0, bytes);
    let img = uc
        .get_data_mut()
        .heap
        .alloc(16, "VmImageType(screen)", true)
        .expect("VmImageType 分配失败");
    uc.w32(img, buf);
    let g = &mut uc.get_data_mut().rt.gfx;
    g.buf = buf;
    g.img = img;
    g.w = w;
    g.h = h;
    g.bytes = bytes;
    g.frames = 0;
    write_fb_header(uc);
}

pub fn header_size(uc: &Emu) -> u32 {
    if uc.get_data().rt.gfx.wide {
        16
    } else {
        12
    }
}

pub fn img_wh(uc: &Emu, addr: u32) -> (u32, u32) {
    if uc.get_data().rt.gfx.wide {
        (uc.r32(addr + 4), uc.r32(addr + 8))
    } else {
        (uc.r16(addr + 4) as u32, uc.r16(addr + 6) as u32)
    }
}

pub fn img_kind(uc: &Emu, addr: u32) -> u8 {
    uc.r8(addr + if uc.get_data().rt.gfx.wide { 12 } else { 8 })
}

pub fn set_img_wh(uc: &mut Emu, addr: u32, w: u32, h: u32, kind: u8) {
    if uc.get_data().rt.gfx.wide {
        uc.w32(addr + 4, w);
        uc.w32(addr + 8, h);
        uc.write(addr + 12, &[kind, 0, 0, 0]);
    } else {
        uc.w16(addr + 4, w as u16);
        uc.w16(addr + 6, h as u16);
        uc.write(addr + 8, &[kind, 0, 0, 0]);
    }
}

pub fn write_fb_header(uc: &mut Emu) {
    let (img, w, h, wide) = {
        let g = &uc.get_data().rt.gfx;
        (g.img, g.w, g.h, g.wide)
    };
    if wide {
        uc.w32(img + 4, w);
        uc.w32(img + 8, h);
        uc.w32(img + 12, 0);
    } else {
        uc.w16(img + 4, w as u16);
        uc.w16(img + 6, h as u16);
        uc.w32(img + 8, 0);
        uc.w32(img + 12, 0);
    }
}

pub const ADOPT_BEFORE_FRAME: u64 = 4;

pub const ADOPT_RANGE: (u32, u32, u32, u32) = (80, 320, 80, 480);

pub fn maybe_adopt(uc: &mut Emu, w: u32, h: u32) {
    let (lo_w, hi_w, lo_h, hi_h) = ADOPT_RANGE;
    {
        let g = &uc.get_data().rt.gfx;
        if g.fixed
            || g.frames >= ADOPT_BEFORE_FRAME
            || (w, h) == (g.w, g.h)
            || !(lo_w <= w && w <= hi_w && lo_h <= h && h <= hi_h)
            || w * h * 2 > g.bytes
        {
            return;
        }
    }
    let buf = uc.get_data().rt.gfx.buf;
    let bytes = w * h * 2;
    crate::api::fill(uc, buf, 0, bytes);
    let g = &mut uc.get_data_mut().rt.gfx;
    g.w = w;
    g.h = h;
    g.bytes = bytes;
    write_fb_header(uc);
}

pub fn raw565(uc: &Emu) -> Vec<u8> {
    let g = &uc.get_data().rt.gfx;
    let n = (g.w * g.h * 2) as usize;
    let mut raw = uc.mem_read_as_vec(g.buf as u64, n).unwrap_or_default();
    if !uc.le() {
        for c in raw.chunks_exact_mut(2) {
            c.swap(0, 1);
        }
    }
    raw
}

pub fn nonblank(uc: &Emu) -> u32 {
    raw565(uc).chunks_exact(2).filter(|c| c != &[0, 0]).count() as u32
}

pub fn fill_rect(uc: &mut Emu, x: i32, y: i32, w: i32, h: i32, color: u16) {
    let (gw, gh, buf) = {
        let g = &uc.get_data().rt.gfx;
        (g.w as i32, g.h as i32, g.buf)
    };
    let (x0, y0) = (x.max(0), y.max(0));
    let (x1, y1) = (x.saturating_add(w).min(gw), y.saturating_add(h).min(gh));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let px = if uc.le() {
        color.to_le_bytes()
    } else {
        color.to_be_bytes()
    };
    if x1 - x0 == gw {

        uc.write((buf as i32 + y0 * gw * 2) as u32, &px.repeat((gw * (y1 - y0)) as usize));
        return;
    }
    let row = px.repeat((x1 - x0) as usize);
    for yy in y0..y1 {
        let at = buf as i32 + (yy * gw + x0) * 2;
        uc.write(at as u32, &row);
    }
}

pub fn tile(uc: &mut Emu, src: u32, dst: u32, x: i32, y: i32, w: i32, h: i32) {
    let (Some(s), Some(d)) = (info(uc, src), info(uc, dst)) else {
        return;
    };
    let (x0, y0) = (x.max(0), y.max(0));
    let (x1, y1) = (x.saturating_add(w).min(d.w as i32), y.saturating_add(h).min(d.h as i32));
    if s.data == 0 || d.data == 0 || s.w == 0 || s.h == 0 || x1 <= x0 || y1 <= y0 {
        return;
    }
    let (srow, drow) = (s.st as u64 * 2, d.st as u64 * 2);
    let rows = (s.h as u64).min((y1 - y) as u64);
    let n = rows * srow;
    if n > MAX_BLIT {
        return;
    }
    let w2 = (x1 - x0) as usize * 2;
    let dbase = (d.data as u64 + y0 as u64 * drow + x0 as u64 * 2) as u32;
    let dlen = (y1 - y0 - 1) as usize * drow as usize + w2;
    let (Ok(sbuf), Ok(mut dbuf)) = (uc.mem_read_as_vec(s.data as u64, n as usize), uc.mem_read_as_vec(dbase as u64, dlen)) else {
        return;
    };
    for yy in y0..y1 {
        let sy = (yy - y) as usize % s.h as usize;
        let line = &sbuf[sy * srow as usize..];
        let out = &mut dbuf[(yy - y0) as usize * drow as usize..][..w2];
        for (k, o) in out.chunks_exact_mut(2).enumerate() {
            let sx = ((x0 - x) as usize + k) % s.w as usize * 2;
            o.copy_from_slice(&line[sx..sx + 2]);
        }
    }
    uc.write(dbase, &dbuf);
}

const MARK: &[u8; 11] = b"coolbar_png";
const MARK_LEN: usize = MARK.len() * 2;

fn mark(le: bool) -> [u8; MARK_LEN] {
    let mut m = [0u8; MARK_LEN];
    for (k, &c) in MARK.iter().enumerate() {
        m[2 * k + usize::from(!le)] = c;
    }
    m
}

struct Info {

    data: u32,
    w: u32,
    h: u32,
    st: u32,

    plane: u32,
}

fn info(uc: &Emu, addr: u32) -> Option<Info> {
    if addr == 0 {
        return None;
    }
    let data = uc.r32(addr);
    let (w, h) = img_wh(uc, addr);
    if w > 0xFFFF || h > 0xFFFF {
        return None;
    }
    let st = stride_of(w);
    let mut s = Info { data, w, h, st, plane: 0 };
    if data != 0 && matches!(img_kind(uc, addr), 3 | 23) {
        let mut m = [0u8; MARK_LEN];
        if uc.mem_read(data as u64, &mut m).is_ok() && m == mark(uc.le()) {
            s.data = data.wrapping_add(MARK_LEN as u32);
            s.plane = s.data.wrapping_add(st.wrapping_mul(h).wrapping_mul(2));
        }
    }
    Some(s)
}

pub fn pixels(uc: &Emu, img: u32) -> Option<(u32, u32, u32, u32)> {
    info(uc, img).filter(|s| s.data != 0).map(|s| (s.data, s.st, s.w, s.h))
}

pub fn upload(uc: &mut Emu, im: &cbelib::Image, out_addr: u32) -> u32 {
    let (w, h) = (im.width as u32, im.height as u32);
    let st = stride_of(w);
    let (head, tail) = if im.alpha.is_some() { (MARK_LEN as u32, st * h) } else { (0, 0) };
    let bytes = (head + st * h * 2 + tail).max(2);
    let data = uc
        .get_data_mut()
        .heap
        .alloc(bytes, "img_data", false)
        .unwrap_or(0);
    if data == 0 {
        return 0;
    }
    let le = uc.le();
    let mut raw = vec![0u8; bytes as usize];
    if let Some(al) = &im.alpha {
        raw[..MARK_LEN].copy_from_slice(&mark(le));
        let base = (head + st * h * 2) as usize;
        for (y, line) in al.chunks_exact(im.width.max(1)).take(im.height).enumerate() {
            raw[base + y * st as usize..][..line.len()].copy_from_slice(line);
        }
    }
    for y in 0..h as usize {
        for x in 0..w as usize {
            let v = im.rgb565.get(y * w as usize + x).copied().unwrap_or(0);
            let b = if le { v.to_le_bytes() } else { v.to_be_bytes() };
            let o = head as usize + (y * st as usize + x) * 2;
            raw[o] = b[0];
            raw[o + 1] = b[1];
        }
    }
    uc.write(data, &raw);

    let vt = if out_addr != 0 {
        out_addr
    } else {
        new_header(uc)
    };
    if vt == 0 {
        uc.get_data_mut().heap.free(data);
        return 0;
    }
    uc.w32(vt, data);
    set_img_wh(uc, vt, w, h, im.kind);
    vt
}

fn new_header(uc: &mut Emu) -> u32 {
    const BATCH: u32 = 0x1000;
    let n = header_size(uc);
    let p = crate::api::mem::gblock_reserve(uc, n);
    if p != 0 {
        return p;
    }
    let (mut at, mut end) = uc.get_data().rt.gfx.headers;
    if at + n > end {
        at = uc.get_data_mut().heap.alloc(BATCH, "VmImageType", false).unwrap_or(0);
        if at == 0 {
            return 0;
        }
        end = at + BATCH;
    }
    uc.get_data_mut().rt.gfx.headers = (at + n, end);
    at
}

fn mix(d: u16, s: u16, a: u8) -> u16 {
    let split = |v: u16| (v as u32 & 0x07E0) << 16 | (v as u32 & 0xF81F);
    let k = (a as u32 + 4) >> 3;
    let m = (split(d) * (32 - k) + split(s) * k) >> 5;
    ((m >> 16) & 0x07E0 | m & 0xF81F) as u16
}

const MAX_BLIT: u64 = 0x100_0000;

#[allow(clippy::too_many_arguments)]
pub fn blit(
    uc: &mut Emu,
    src: u32,
    dst: u32,
    mut dx: i32,
    mut dy: i32,
    w: Option<i32>,
    h: Option<i32>,
    mut sx: i32,
    mut sy: i32,
    alpha: bool,
) {
    let (Some(s), Some(d)) = (info(uc, src), info(uc, dst)) else {
        return;
    };
    if s.data == 0 || d.data == 0 {
        return;
    }
    let mut w = w.unwrap_or(s.w as i32);
    let mut h = h.unwrap_or(s.h as i32);

    w = w.min(s.w as i32).min(d.w as i32);
    if dy + h > d.h as i32 {
        h = d.h as i32 - dy;
    }
    if sy + h > s.h as i32 {
        h = s.h as i32 - sy;
    }
    if dx + w > d.st as i32 {
        w = d.st as i32 - dx;
    }
    if sx + w > s.st as i32 {
        w = s.st as i32 - sx;
    }
    if dx < 0 {
        sx -= dx;
        w += dx;
        dx = 0;
    }
    if dy < 0 {
        sy -= dy;
        h += dy;
        dy = 0;
    }
    if w <= 0 || h <= 0 || sx < 0 || sy < 0 {
        return;
    }

    let (srow, drow, w2) = (s.st as u64 * 2, d.st as u64 * 2, w as u64 * 2);
    let (slen, dlen) = ((h as u64 - 1) * srow + w2, (h as u64 - 1) * drow + w2);
    if slen > MAX_BLIT || dlen > MAX_BLIT {
        return;
    }
    let sbase = (s.data as u64 + sy as u64 * srow + sx as u64 * 2) as u32;
    let dbase = (d.data as u64 + dy as u64 * drow + dx as u64 * 2) as u32;
    let (srow, drow, w2) = (srow as usize, drow as usize, w2 as usize);
    let (mut sbuf, mut dbuf, mut abuf) = std::mem::take(&mut uc.get_data_mut().rt.gfx.scratch);
    sbuf.resize(slen as usize, 0);
    dbuf.resize(dlen as usize, 0);
    let mut ok = uc.mem_read(sbase as u64, &mut sbuf).is_ok();
    let blend = alpha && s.plane != 0;
    if ok && blend {
        abuf.resize((h as usize - 1) * s.st as usize + w as usize, 0);
        let at = s.plane as u64 + sy as u64 * s.st as u64 + sx as u64;
        ok = uc.mem_read(at, &mut abuf).is_ok();
    }

    if ok && (alpha || w2 != drow) {
        ok = uc.mem_read(dbase as u64, &mut dbuf).is_ok();
    }
    if ok {
        let le = uc.le();
        for row in 0..h as usize {
            let src = &sbuf[row * srow..][..w2];
            let out = &mut dbuf[row * drow..][..w2];
            if blend {
                let al = &abuf[row * s.st as usize..][..w as usize];
                for ((o, i), &a) in out.chunks_exact_mut(2).zip(src.chunks_exact(2)).zip(al) {
                    match a {
                        0 => {}
                        255 => o.copy_from_slice(i),
                        _ if le => o.copy_from_slice(&mix(u16::from_le_bytes([o[0], o[1]]), u16::from_le_bytes([i[0], i[1]]), a).to_le_bytes()),
                        _ => o.copy_from_slice(&mix(u16::from_be_bytes([o[0], o[1]]), u16::from_be_bytes([i[0], i[1]]), a).to_be_bytes()),
                    }
                }
            } else if alpha {

                for (o, i) in out.chunks_exact_mut(2).zip(src.chunks_exact(2)) {
                    let (old, v) = (u16::from_ne_bytes([o[0], o[1]]), u16::from_ne_bytes([i[0], i[1]]));
                    let new = if v == 0 { old } else { v };
                    o.copy_from_slice(&new.to_ne_bytes());
                }
            } else {

                out.copy_from_slice(src);
            }
        }
        uc.write(dbase, &dbuf);
    }
    uc.get_data_mut().rt.gfx.scratch = (sbuf, dbuf, abuf);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Emu<'static> {
        let mut uc = crate::machine::build(&crate::machine::tests::blank_module()).unwrap();
        init_fb(&mut uc, 240, 400);
        uc
    }

    fn image(w: usize, h: usize, px: u16, hole: bool) -> cbelib::Image {
        let rgb565 = (0..w * h).map(|i| if hole && i == 0 { 0 } else { px }).collect();
        cbelib::Image { width: w, height: h, rgb565, kind: 1, ..Default::default() }
    }

    fn at(uc: &Emu, x: u32, y: u32) -> u16 {
        uc.r16(uc.get_data().rt.gfx.buf + (y * 240 + x) * 2)
    }

    #[test]
    fn blit_clips_and_honours_transparency() {
        let mut uc = setup();
        let screen = uc.get_data().rt.gfx.img;
        fill_rect(&mut uc, 0, 0, 240, 400, 0x1111);
        let im = upload(&mut uc, &image(3, 2, 0xF800, true), 0);
        blit(&mut uc, im, screen, 10, 10, None, None, 0, 0, true);
        assert_eq!([at(&uc, 10, 10), at(&uc, 11, 10), at(&uc, 12, 11), at(&uc, 13, 10)], [0x1111, 0xF800, 0xF800, 0x1111]);
        blit(&mut uc, im, screen, -1, 399, None, None, 0, 0, false);
        assert_eq!([at(&uc, 0, 399), at(&uc, 1, 399), at(&uc, 2, 399)], [0xF800, 0xF800, 0x1111]);

        blit(&mut uc, im, screen, 20, 20, Some(50), None, 0, 0, false);
        assert_eq!([at(&uc, 22, 20), at(&uc, 23, 20)], [0xF800, 0x1111]);
    }

    #[test]
    fn alpha_plane_is_stored_and_blended_like_the_firmware() {
        let mut uc = setup();
        let screen = uc.get_data().rt.gfx.img;
        fill_rect(&mut uc, 0, 0, 240, 400, 0xFFFF);
        let im = cbelib::Image { width: 3, height: 2, rgb565: vec![0; 6], alpha: Some(vec![0, 128, 255, 3, 4, 252]), kind: 3 };
        let vt = upload(&mut uc, &im, 0);
        let data = uc.r32(vt);
        assert_eq!(uc.mem_read_as_vec(data as u64, 22).unwrap(), mark(uc.le()));
        assert_eq!(uc.mem_read_as_vec(data as u64 + 22 + 16, 8).unwrap(), [0, 128, 255, 0, 3, 4, 252, 0]);
        blit(&mut uc, vt, screen, 0, 0, None, None, 0, 0, true);
        let got: Vec<u16> = (0..6).map(|i| at(&uc, i % 3, i / 3)).collect();
        assert_eq!(got, [0xFFFF, 0x7BEF, 0, 0xFFFF, 0xF7BE, 0]);
        blit(&mut uc, vt, screen, 0, 0, None, None, 0, 0, false);
        assert_eq!(at(&uc, 0, 0), 0, "不透明贴法照样要跳过标记");
    }

    #[test]
    fn garbage_headers_are_survivable() {
        let mut uc = setup();
        let (screen, buf) = (uc.get_data().rt.gfx.img, uc.get_data().rt.gfx.buf);
        let im = upload(&mut uc, &image(4, 4, 1, false), 0);
        uc.get_data_mut().rt.gfx.wide = true;
        write_fb_header(&mut uc);
        uc.w32(im, buf);
        for (w, h) in [(u32::MAX, u32::MAX), (0x7FFF_FFFF, 2), (0x10_0000, 0x10_0000)] {
            set_img_wh(&mut uc, im, w, h, 0);
            blit(&mut uc, im, screen, 0, 0, None, None, 0, 0, true);
            blit(&mut uc, im, im, 0, 0, None, None, 0, 0, false);
            tile(&mut uc, im, screen, 0, 0, 240, 400);
        }
        fill_rect(&mut uc, i32::MAX, i32::MIN, i32::MAX, i32::MAX, 7);
        fill_rect(&mut uc, -5, -5, i32::MAX, i32::MAX, 7);
        assert_eq!(at(&uc, 239, 399), 7);
    }

    #[test]
    fn tile_equals_cell_by_cell() {
        let mut uc = setup();
        let screen = uc.get_data().rt.gfx.img;
        let px: Vec<u16> = (0..35).map(|v| v * 100 + 1).collect();
        let im = upload(&mut uc, &cbelib::Image { width: 5, height: 7, rgb565: px, ..Default::default() }, 0);
        let (x, y, w, h) = (-7, 380, 100, 50);
        tile(&mut uc, im, screen, x, y, w, h);
        let got = raw565(&uc);
        fill_rect(&mut uc, 0, 0, 240, 400, 0);
        for yy in (y..y + h).step_by(7) {
            for xx in (x..x + w).step_by(5) {
                blit(&mut uc, im, screen, xx, yy, Some(5.min(x + w - xx)), Some(7.min(y + h - yy)), 0, 0, false);
            }
        }
        assert!(got == raw565(&uc) && got.iter().any(|&b| b != 0));
    }
}
