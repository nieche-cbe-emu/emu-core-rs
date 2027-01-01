
use crate::machine::{Emu, Mach};

pub fn read_short(uc: &mut Emu) {
    let (buf, ppos) = (uc.arg(0), uc.arg(1));
    let pos = if ppos != 0 { uc.r32(ppos) } else { 0 };
    let b0 = uc.r8(buf + pos) as u32;
    let b1 = uc.r8(buf + pos + 1) as u32;
    if ppos != 0 {
        uc.w32(ppos, pos + 2);
    }
    let v = b0 | (b1 << 8);
    uc.ret(if v & 0x8000 != 0 {
        (v as i32 - 0x10000) as u32
    } else {
        v
    });
}

pub fn read_int(uc: &mut Emu) {
    let (buf, ppos) = (uc.arg(0), uc.arg(1));
    let pos = if ppos != 0 { uc.r32(ppos) } else { 0 };
    let mut v = 0u32;
    for k in 0..4u32 {
        v |= (uc.r8(buf + pos + k) as u32) << (8 * k);
    }
    if ppos != 0 {
        uc.w32(ppos, pos + 4);
    }
    uc.ret(v);
}

fn is_file(uc: &Emu, h: u32) -> bool {
    uc.get_data().rt.vfs.handles.contains_key(&h)
}

pub fn file_read_short(uc: &mut Emu) {
    let h = uc.arg(0);
    if !is_file(uc, h) {
        return read_short(uc);
    }
    let d = uc.get_data_mut().rt.vfs.read(h, 2);
    let v = d.iter().enumerate().fold(0u32, |a, (k, b)| a | (*b as u32) << (8 * k));
    uc.ret(v as u16 as i16 as i32 as u32);
}

pub fn file_read_int(uc: &mut Emu) {
    let h = uc.arg(0);
    if !is_file(uc, h) {
        return read_int(uc);
    }
    let d = uc.get_data_mut().rt.vfs.read(h, 4);
    let v = d.iter().enumerate().fold(0u32, |a, (k, b)| a | (*b as u32) << (8 * k));
    uc.ret(v);
}

pub fn file_read_to_buffer(uc: &mut Emu) {
    let (h, buf, n) = (uc.arg(0), uc.arg(1), uc.arg(2) as i32);
    if buf != 0 && n > 0 {
        let d = uc.get_data_mut().rt.vfs.read(h, n as usize);
        if !d.is_empty() {
            uc.write(buf, &d);
        }
    }
    uc.ret(0);
}

pub fn write_short(uc: &mut Emu) {
    let (buf, ppos, v) = (uc.arg(0), uc.arg(1), uc.arg(2) & 0xFFFF);
    let pos = if ppos != 0 { uc.r32(ppos) } else { 0 };
    uc.write(buf + pos, &[(v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8]);
    if ppos != 0 {
        uc.w32(ppos, pos + 2);
    }
    uc.ret(0);
}

pub fn write_int(uc: &mut Emu) {
    let (buf, ppos, v) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let pos = if ppos != 0 { uc.r32(ppos) } else { 0 };
    uc.write(buf + pos, &v.to_le_bytes());
    if ppos != 0 {
        uc.w32(ppos, pos + 4);
    }
    uc.ret(0);
}

pub fn font_width(uc: &mut Emu) {
    let full = uc.arg(0) != 0;
    let (aw, hw) = {
        let f = &uc.get_data().rt.font;
        (f.aw, f.hw)
    };
    uc.ret(if full { hw } else { aw });
}

pub fn font_height(uc: &mut Emu) {
    let h = uc.get_data().rt.font.hh;
    uc.ret(h);
}

pub fn get_memblock(uc: &mut Emu) {
    let blk = crate::api::mem::gblock_ptr(uc);
    if blk != 0 && uc.r32(blk + 8) == 0 {
        crate::api::sysmisc::setup_memory_block(uc, blk, 0x40000);
    }
    uc.ret(blk);
}

pub fn get_stream_data(uc: &mut Emu) {
    let p = uc.arg(0);
    if p == 0 {
        uc.ret(0);
        return;
    }
    let hdr = uc.read_upto(p, 9);
    if hdr.len() < 9 || hdr[0] != 2 {
        uc.ret(p + 9);
        return;
    }

    let comp = u32::from_be_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
    let raw = uc.read_upto(p, comp.saturating_add(9));
    let data = cbelib::unpack_entry(&raw).unwrap_or_default();
    let buf = uc
        .get_data_mut()
        .heap
        .alloc(data.len().max(1) as u32, "stream", false)
        .unwrap_or(0);
    if buf != 0 && !data.is_empty() {
        uc.write(buf, &data);
    }
    uc.ret(buf);
}

fn read_string_n(uc: &mut Emu, lenbytes: u32) {
    let (buf, ppos) = (uc.arg(0), uc.arg(1));
    let pos = if ppos != 0 { uc.r32(ppos) } else { 0 };
    let mut n = 0u32;
    for k in 0..lenbytes {
        n |= (uc.r8(buf + pos + k) as u32) << (8 * k);
    }

    if n > 0x10000 {
        n = 0;
    }
    let s = if n != 0 {
        uc.read_guest(buf + pos + lenbytes, n as usize)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    if ppos != 0 {
        uc.w32(ppos, pos + lenbytes + n);
    }
    let p = crate::api::mem::gblock_alloc(uc, n + 1);
    if p != 0 {
        let mut v = s;
        v.push(0);
        uc.write(p, &v);
    }
    uc.ret(p);
}

pub fn read_string(uc: &mut Emu) {
    read_string_n(uc, 1);
}

pub fn read_string2(uc: &mut Emu) {
    read_string_n(uc, 4);
}

pub fn read_string_ex(uc: &mut Emu) {
    let (out, buf, ppos) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let pos = if ppos != 0 { uc.r32(ppos) } else { 0 };
    let n = uc.r8(buf + pos) as u32;
    let mut s = uc.read_guest(buf + pos + 1, n as usize).unwrap_or_default();
    s.push(0);
    if ppos != 0 {
        uc.w32(ppos, pos + 1 + n);
    }
    uc.setreg(0, out);
    uc.setreg(1, n + 1);
    crate::api::mem::df_malloc_in(uc);
    let p = uc.r32(out);
    if p != 0 {
        uc.write(p, &s);
    }
    uc.ret(0);
}

pub fn file_read_string(uc: &mut Emu) {
    let h = uc.arg(0);
    if !is_file(uc, h) {
        return read_string(uc);
    }
    let n = uc.get_data_mut().rt.vfs.read(h, 1).first().copied().unwrap_or(0);
    let s = uc.get_data_mut().rt.vfs.read(h, n as usize);
    let p = crate::api::mem::gblock_alloc(uc, n as u32 + 1);
    if p != 0 && !s.is_empty() {
        uc.write(p, &s);
    }
    uc.ret(p);
}
