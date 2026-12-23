
use crate::api::{fill, storage};
use crate::machine::{ApiFn, Emu, Mach};
use crate::runtime;

const NAME: u32 = 0x00;
const ITEMS: u32 = 0x04;
const SIZES: u32 = 0x08;
const COUNT: u32 = 0x0c;
const MAX: u32 = 0x0e;
const TOTAL: u32 = 0x10;
const CUR: u32 = 0x14;
const METHODS: u32 = 0x18;

fn rs16(uc: &Emu, a: u32) -> i32 {
    uc.r16(a) as i16 as i32
}

fn malloc_into(uc: &mut Emu, pp: u32, size: u32) {
    let p = if size != 0 {
        uc.get_data_mut().heap.alloc(size, "dF_Malloc", false).unwrap_or(0)
    } else {
        0
    };
    if p != 0 {
        fill(uc, p, 0, size);
    }
    uc.w32(pp, p);
}

fn free_at(uc: &mut Emu, pp: u32) {
    let p = uc.r32(pp);
    if p != 0 {
        uc.get_data_mut().heap.free(p);
    }
    uc.w32(pp, 0);
}

fn item(uc: &Emu, rec: u32, idx: u32) -> u32 {
    uc.r32(uc.r32(rec + ITEMS) + 4 * idx)
}

fn next_cur(uc: &mut Emu, rec: u32, n: u32) -> u32 {
    let c = uc.r32(rec + CUR);
    uc.w32(rec + CUR, c.wrapping_add(n));
    c
}

fn clear(uc: &mut Emu, rec: u32) {
    let max = rs16(uc, rec + MAX).max(0) as u32;
    if uc.r32(rec + ITEMS) != 0 {
        let n = rs16(uc, rec + COUNT).max(0) as u32;
        for i in 0..n {
            let pp = uc.r32(rec + ITEMS) + 4 * i;
            free_at(uc, pp);
        }
        free_at(uc, rec + ITEMS);
    }
    if uc.r32(rec + SIZES) != 0 {
        free_at(uc, rec + SIZES);
    }
    malloc_into(uc, rec + ITEMS, 4 * max);
    malloc_into(uc, rec + SIZES, 2 * max);
    uc.w16(rec + COUNT, 0);
}

pub fn init_df_record(uc: &mut Emu) {
    let (rec, name, total, max) = (uc.arg(0), uc.arg(1), uc.arg(2), uc.arg(3));
    uc.w16(rec + MAX, max as u16);
    uc.w32(rec + CUR, 0);
    uc.w16(rec + TOTAL, total as u16);
    uc.w32(rec + NAME, name);
    let methods: [(&'static str, ApiFn); 10] = [
        ("DF_Record.Load", rec_load),
        ("DF_Record.Save", rec_save),
        ("DF_Record.Clear", rec_clear),
        ("DF_Record.AddItem", rec_add_item),
        ("DF_Record.ReadByte", rec_read_byte),
        ("DF_Record.ReadShort", rec_read_short),
        ("DF_Record.ReadInt", rec_read_int),
        ("DF_Record.WriteByte", rec_write_byte),
        ("DF_Record.WriteShort", rec_write_short),
        ("DF_Record.WriteInt", rec_write_int),
    ];
    for (i, (n, f)) in methods.into_iter().enumerate() {
        let t = runtime::method(uc, n, f);
        uc.w32(rec + METHODS + 4 * i as u32, t);
    }
    uc.w32(rec + ITEMS, 0);
    uc.w32(rec + SIZES, 0);
    uc.w16(rec + COUNT, 0);
    clear(uc, rec);
    uc.ret(0);
}

fn rec_clear(uc: &mut Emu) {
    let rec = uc.arg(0);
    clear(uc, rec);
    uc.ret(0);
}

fn rec_load(uc: &mut Emu) {
    let rec = uc.arg(0);
    uc.w32(rec + CUR, 0);
    let total = rs16(uc, rec + TOTAL).max(0) as u32;
    let tmp = uc.get_data_mut().heap.alloc(total.max(1), "DF_Record.tmp", false).unwrap_or(0);
    let mut n = 0i32;
    let name = uc.r32(rec + NAME);
    if tmp != 0 && storage::storage_io(uc, name, tmp, total, false) != 0 {
        clear(uc, rec);
        let rd16 = |uc: &mut Emu| -> i32 {
            let c = next_cur(uc, rec, 2);
            i16::from_le_bytes([uc.r8(tmp + c), uc.r8(tmp + c + 1)]) as i32
        };
        n = rd16(uc);
        let max = rs16(uc, rec + MAX);
        let mut i = 0;
        while i < n.min(max) {
            let sz = rd16(uc);
            let sizes = uc.r32(rec + SIZES);
            uc.w16(sizes + 2 * i as u32, sz as u16);
            let pp = uc.r32(rec + ITEMS) + 4 * i as u32;
            malloc_into(uc, pp, sz.max(0) as u32);
            let dst = uc.r32(pp);
            for k in 0..sz.max(0) as u32 {
                let c = next_cur(uc, rec, 1);
                let b = uc.r8(tmp + c);
                uc.write(dst + k, &[b]);
            }
            i += 1;
        }
    }
    uc.w16(rec + COUNT, n as u16);
    if tmp != 0 {
        uc.get_data_mut().heap.free(tmp);
    }
    uc.ret(n as u32);
}

fn rec_save(uc: &mut Emu) {
    let rec = uc.arg(0);
    let total = rs16(uc, rec + TOTAL).max(0) as u32;
    let n = rs16(uc, rec + COUNT);
    if n > 0 {
        let mut buf: Vec<u8> = Vec::new();
        buf.extend_from_slice(&(n as i16).to_le_bytes());
        for i in 0..n as u32 {
            let sz = rs16(uc, uc.r32(rec + SIZES) + 2 * i);
            buf.extend_from_slice(&(sz as i16).to_le_bytes());
            let src = item(uc, rec, i);
            for k in 0..sz.max(0) as u32 {
                buf.push(uc.r8(src + k));
            }
        }
        buf.resize(total as usize, 0);
        let tmp = uc.get_data_mut().heap.alloc(total.max(1), "DF_Record.tmp", false).unwrap_or(0);
        if tmp != 0 {
            uc.write(tmp, &buf);
            let name = uc.r32(rec + NAME);
            storage::storage_io(uc, name, tmp, total, true);
            uc.get_data_mut().heap.free(tmp);
        }
    }
    uc.ret(0);
}

fn rec_add_item(uc: &mut Emu) {
    let (rec, sz) = (uc.arg(0), uc.arg(1) as i16 as i32);
    let n = rs16(uc, rec + COUNT);
    if n >= rs16(uc, rec + MAX) {
        uc.ret(u32::MAX);
        return;
    }
    let sizes = uc.r32(rec + SIZES);
    uc.w16(sizes + 2 * n as u32, sz as u16);
    let pp = uc.r32(rec + ITEMS) + 4 * n as u32;
    malloc_into(uc, pp, sz.max(0) as u32);
    uc.w16(rec + COUNT, (n + 1) as u16);
    uc.ret((n + 1) as u32);
}

fn rec_read_byte(uc: &mut Emu) {
    let (rec, idx) = (uc.arg(0), uc.arg(1));
    let p = item(uc, rec, idx);
    let c = next_cur(uc, rec, 1);
    let v = uc.r8(p + c) as u32;
    uc.ret(v);
}

fn rec_write_byte(uc: &mut Emu) {
    let (rec, idx, v) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let p = item(uc, rec, idx);
    let c = next_cur(uc, rec, 1);
    uc.write(p + c, &[v as u8]);
    uc.ret(rec + SIZES);
}

fn rec_read_short(uc: &mut Emu) {
    let (rec, idx) = (uc.arg(0), uc.arg(1));
    let p = item(uc, rec, idx);
    let c = next_cur(uc, rec, 2);
    let v = i16::from_le_bytes([uc.r8(p + c), uc.r8(p + c + 1)]) as i32;
    uc.ret(v as u32);
}

fn rec_read_int(uc: &mut Emu) {
    let (rec, idx) = (uc.arg(0), uc.arg(1));
    let p = item(uc, rec, idx);
    let c = next_cur(uc, rec, 4);
    let v = u32::from_le_bytes([uc.r8(p + c), uc.r8(p + c + 1), uc.r8(p + c + 2), uc.r8(p + c + 3)]);
    uc.ret(v);
}

fn rec_write_short(uc: &mut Emu) {
    let (rec, idx, v) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let p = item(uc, rec, idx);
    let c = next_cur(uc, rec, 2);
    uc.write(p + c, &(v as u16).to_le_bytes());
    uc.ret(0);
}

fn rec_write_int(uc: &mut Emu) {
    let (rec, idx, v) = (uc.arg(0), uc.arg(1), uc.arg(2));
    let p = item(uc, rec, idx);
    let c = next_cur(uc, rec, 4);
    uc.write(p + c, &v.to_le_bytes());
    uc.ret(0);
}
