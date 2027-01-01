
use crate::api::{dfpkg, oldlib};
use crate::machine::{ApiFn, Emu, Mach};
use crate::runtime;

fn s16(v: i32) -> i32 {
    v as i16 as i32
}

fn rs16(uc: &Emu, a: u32) -> i32 {
    uc.r16(a) as i16 as i32
}

fn w16(uc: &mut Emu, a: u32, v: i32) {
    uc.w16(a, v as u16);
}

fn alloc(uc: &mut Emu, blk: u32, size: u32) -> u32 {
    let p = if blk != 0 { crate::api::mem::pool_alloc(uc, blk, size) } else { 0 };
    if p != 0 { p } else { crate::api::mem::gblock_alloc(uc, size) }
}

pub fn init_sprite(uc: &mut Emu) {
    let (s, x, y) = (uc.arg(0), s16(uc.arg(1) as i32), s16(uc.arg(2) as i32));
    w16(uc, s, x);
    w16(uc, s + 2, y);
    let methods: [(u32, &'static str, ApiFn); 7] = [
        (12, "DF_Sprite.SetAction", set_action),
        (16, "DF_Sprite.Draw", draw),
        (20, "DF_Sprite.DrawAt", draw_at),
        (24, "DF_Sprite.Load", load),
        (28, "DF_Sprite.NextFrame", next_frame),
        (32, "DF_Sprite.FrameCount", frame_count),
        (36, "DF_Sprite.GetRect", get_rect),
    ];
    for (off, nm, f) in methods {
        let t = runtime::method(uc, nm, f);
        uc.w32(s + off, t);
    }
    uc.write(s + 4, &[0, 0]);
    uc.ret(s);
}

fn action_entry(uc: &Emu, s: u32) -> u32 {
    let data = uc.r32(s + 8);
    let act = uc.r8(s + 4) as i8 as i32;
    uc.r32((uc.r32(data + 12) as i64 + 4 * act as i64) as u32)
}

fn cur_frame(uc: &Emu, s: u32) -> u32 {
    let data = uc.r32(s + 8);
    let a = action_entry(uc, s);
    let fidx = uc.r8(uc.r32(a + 4) + uc.r8(s + 5) as u32) as u32;
    uc.r32(uc.r32(data + 8) + 4 * fidx)
}

fn stream_at(uc: &Emu, p: u32) -> Vec<u8> {
    let h = uc.read_upto(p, 9);
    if h.len() < 9 {
        return Vec::new();
    }
    let n = u32::from_be_bytes([h[1], h[2], h[3], h[4]]).min(0x10_0000) as usize;
    let raw = uc.read_upto(p, 9 + n);
    if h[0] == 2 {
        cbelib::unpack_entry(&raw).unwrap_or_default()
    } else {
        raw[9..].to_vec()
    }
}

fn load(uc: &mut Emu) {
    let (s, blk, id) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let raw = if id >= 0x1_0000 {
        stream_at(uc, id)
    } else {
        dfpkg::entry_bytes_by_id(uc, id).unwrap_or_default()
    };
    let mut pos = 0usize;
    let mut rd = || -> i32 {
        let v = match raw.get(pos..pos + 2) {
            Some(b) => i16::from_le_bytes([b[0], b[1]]) as i32,
            None => 0,
        };
        pos += 2;
        v
    };
    let data = alloc(uc, blk, 16);
    uc.w32(s + 8, data);
    let np = rd() & 0xFF;
    uc.write(data, &[np as u8]);
    let pics = alloc(uc, blk, 4 * np as u32);
    uc.w32(data + 4, pics);
    for i in 0..np as u32 {
        let e = alloc(uc, blk, 8);
        for k in 0..4 {
            let v = rd();
            w16(uc, e + 2 * k, v);
        }
        uc.w32(pics + 4 * i, e);
    }
    let nf = rd() & 0xFF;
    uc.write(data + 2, &[nf as u8]);
    let frames = alloc(uc, blk, 4 * nf as u32);
    uc.w32(data + 8, frames);
    for i in 0..nf as u32 {
        let fr = alloc(uc, blk, 28);
        for k in 0..10 {
            let v = rd();
            w16(uc, fr + 2 * k, v);
        }
        let nparts = rd() & 0xFF;
        uc.write(fr + 20, &[nparts as u8]);
        let parts = alloc(uc, blk, 4 * nparts as u32);
        uc.w32(fr + 24, parts);
        for j in 0..nparts as u32 {
            let pt = alloc(uc, blk, 6);
            let pic = rd();
            uc.write(pt, &[pic as u8]);
            let dx = rd();
            w16(uc, pt + 2, dx);
            let dy = rd();
            w16(uc, pt + 4, dy);
            uc.w32(parts + 4 * j, pt);
        }
        uc.w32(frames + 4 * i, fr);
    }
    let na = rd() & 0xFF;
    uc.write(data + 1, &[na as u8]);
    let acts = alloc(uc, blk, 4 * na as u32);
    uc.w32(data + 12, acts);
    for i in 0..na as u32 {
        let a = alloc(uc, blk, 8);
        let n = rd() & 0xFF;
        uc.write(a, &[n as u8]);
        let seq = alloc(uc, blk, n as u32);
        uc.w32(a + 4, seq);
        for j in 0..n as u32 {
            let v = rd();
            uc.write(seq + j, &[v as u8]);
        }
        uc.w32(acts + 4 * i, a);
    }
    uc.ret(0);
}

fn paint(uc: &mut Emu, s: u32, img: u32, cx: i32, cy: i32) {
    if uc.r32(s + 8) == 0 {
        return;
    }
    let data = uc.r32(s + 8);
    let fr = cur_frame(uc, s);
    if fr == 0 {
        return;
    }
    let n = uc.r8(fr + 20) as u32;
    let parts = uc.r32(fr + 24);
    let (x, y) = (rs16(uc, s), rs16(uc, s + 2));
    for j in 0..n {
        let pt = uc.r32(parts + 4 * j);
        let pic = uc.r32(uc.r32(data + 4) + 4 * uc.r8(pt) as u32);
        let (sx, sy, w, h) = (rs16(uc, pic), rs16(uc, pic + 2), rs16(uc, pic + 4), rs16(uc, pic + 6));
        let dx = s16(x - cx + rs16(uc, pt + 2));
        let dy = s16(y - cy + rs16(uc, pt + 4));
        oldlib::blit_to_screen(uc, img, sx, sy, w, h, dx, dy, true);
    }
}

fn draw(uc: &mut Emu) {
    let (s, img) = (uc.arg(0), uc.arg(1));
    paint(uc, s, img, 0, 0);
    uc.ret(0);
}

fn draw_at(uc: &mut Emu) {
    let (s, img, cx, cy) = (uc.arg(0), uc.arg(1), s16(uc.arg(2) as i32), s16(uc.arg(3) as i32));
    paint(uc, s, img, cx, cy);
    uc.ret(0);
}

fn set_action(uc: &mut Emu) {
    let (s, a) = (uc.arg(0), uc.arg(1));
    let data = uc.r32(s + 8);
    if data == 0 {
        uc.ret(0);
        return;
    }
    let na = uc.r8(data + 1) as u32;
    if na > a {
        let cur = uc.r8(s + 4) as i8 as i32 as u32;
        if cur != a {
            uc.write(s + 4, &[a as u8, 0]);
            uc.ret(0);
            return;
        }
        uc.ret(cur);
        return;
    }
    uc.ret(na);
}

fn next_frame(uc: &mut Emu) {
    let s = uc.arg(0);
    if uc.r32(s + 8) == 0 {
        uc.ret(0);
        return;
    }
    let f = uc.r8(s + 5).wrapping_add(1);
    uc.write(s + 5, &[f]);
    let n = uc.r8(action_entry(uc, s));
    if n > f {
        uc.ret(0);
        return;
    }
    uc.write(s + 5, &[0]);
    uc.ret(1);
}

fn frame_count(uc: &mut Emu) {
    let s = uc.arg(0);
    let v = if uc.r32(s + 8) != 0 { uc.r8(action_entry(uc, s)) as u32 } else { 0 };
    uc.ret(v);
}

fn get_rect(uc: &mut Emu) {
    let (out, s, which) = (uc.arg(0), uc.arg(1), uc.arg(2));
    if out == 0 || uc.r32(s + 8) == 0 {
        uc.ret(out);
        return;
    }
    let fr = cur_frame(uc, s);
    let base = if which != 0 { 6 } else { 2 };
    let (x, y) = (rs16(uc, s), rs16(uc, s + 2));
    let v = [
        x + rs16(uc, fr + 2 * base),
        y + rs16(uc, fr + 2 * (base + 1)),
        rs16(uc, fr + 2 * (base + 2)),
        rs16(uc, fr + 2 * (base + 3)),
    ];
    for (k, val) in v.into_iter().enumerate() {
        w16(uc, out + 2 * k as u32, val);
    }
    uc.ret(out);
}

pub fn init_sprite_library(uc: &mut Emu) {
    let (lib, n) = (uc.arg(0), s16(uc.arg(1) as i32).max(0) as u32);
    let ids = alloc(uc, 0, 2 * n);
    uc.w32(lib + 4, ids);
    let sprites = alloc(uc, 0, 40 * n);
    uc.w32(lib + 8, sprites);
    w16(uc, lib + 12, 0);
    w16(uc, lib, n as i32);
    let t = runtime::method(uc, "DF_SpriteLibrary.Add", lib_add);
    uc.w32(lib + 16, t);
    let t = runtime::method(uc, "DF_SpriteLibrary.GetData", lib_get_data);
    uc.w32(lib + 20, t);
    uc.ret(t);
}

fn lib_add(uc: &mut Emu) {
    let lib = uc.arg(0);
    let raw = uc.cstr(uc.arg(1), 256).unwrap_or_default();
    let name = dfpkg::latin1(&raw);
    let id = match dfpkg::res_id_of_name(uc, &name) {
        Some(v) => v,
        None => {
            uc.ret(u32::MAX);
            return;
        }
    };
    let (cap, n) = (rs16(uc, lib), rs16(uc, lib + 12));
    if n >= cap {
        uc.ret(u32::MAX);
        return;
    }
    let ids = uc.r32(lib + 4);
    for i in 0..n.max(0) as u32 {
        if rs16(uc, ids + 2 * i) == s16(id as i32) {
            uc.ret(i);
            return;
        }
    }
    let sp = uc.r32(lib + 8) + 40 * n as u32;
    uc.setreg(0, sp);
    uc.setreg(1, 0);
    uc.setreg(2, 0);
    init_sprite(uc);
    let blk = crate::api::mem::gblock_ptr(uc);
    uc.setreg(0, sp);
    uc.setreg(1, blk);
    uc.setreg(2, id);
    load(uc);
    w16(uc, ids + 2 * n as u32, id as i32);
    w16(uc, lib + 12, n + 1);
    uc.ret(n as u32);
}

fn lib_get_data(uc: &mut Emu) {
    let (lib, i) = (uc.arg(0), s16(uc.arg(1) as i32));
    if rs16(uc, lib + 12) <= i || i < 0 {
        uc.ret(0);
        return;
    }
    let v = uc.r32(uc.r32(lib + 8) + 40 * i as u32 + 8);
    uc.ret(v);
}
