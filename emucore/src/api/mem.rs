
use crate::api::fill;
use crate::machine::{Emu, Mach};

pub fn df_malloc_in(uc: &mut Emu) {
    let (pp, size) = (uc.arg(0), uc.arg(1));
    let p = if size != 0 {
        uc.get_data_mut()
            .heap
            .alloc(size, "dF_Malloc", false)
            .unwrap_or(0)
    } else {
        0
    };
    if p != 0 {
        fill(uc, p, 0, size);
    }
    uc.w32(pp, p);
    uc.ret(if p != 0 { 1 } else { 0 });
}

pub fn df_free(uc: &mut Emu) {
    let pp = uc.arg(0);
    if pp != 0 {
        let p = uc.r32(pp);
        uc.get_data_mut().heap.free(p);
        uc.w32(pp, 0);
    }
    uc.ret(0);
}

pub fn malloc_big(uc: &mut Emu) {
    let size = uc.arg(0);
    let p = if size != 0 {
        uc.get_data_mut()
            .heap
            .alloc(size, "bigmem", false)
            .unwrap_or(0)
    } else {
        0
    };
    if p != 0 {
        fill(uc, p, 0, size);
    }
    uc.ret(p);
}

pub fn free_big(uc: &mut Emu) {
    let p = uc.arg(0);
    uc.get_data_mut().heap.free(p);
    uc.ret(0);
}

pub fn remalloc_big(uc: &mut Emu) {
    let (old, size) = (uc.arg(0), uc.arg(1));
    let p = uc
        .get_data_mut()
        .heap
        .alloc(size, "bigmem", false)
        .unwrap_or(0);

    if old != 0 && (p != 0 || size == 0) {
        let n = uc.get_data().heap.block_size(old).unwrap_or(0).min(size);
        if n != 0 && p != 0 {
            if let Ok(b) = uc.mem_read_as_vec(old as u64, n as usize) {
                uc.write(p, &b);
            }
        }
        uc.get_data_mut().heap.free(old);
    }
    uc.ret(p);
}

pub fn gblock_ptr(uc: &mut Emu) -> u32 {
    let cur = uc.get_data().rt.gblock;
    if cur != 0 {
        return cur;
    }
    let a = uc
        .get_data_mut()
        .heap
        .alloc(0x20, "MemoryBlock", false)
        .unwrap_or(0);
    if a != 0 {
        fill(uc, a, 0, 0x20);
    }
    uc.get_data_mut().rt.gblock = a;
    a
}

pub fn get_gblock(uc: &mut Emu) {
    let p = gblock_ptr(uc);
    uc.ret(p);
}

pub fn pool_alloc(uc: &mut Emu, blk: u32, n: u32) -> u32 {
    let (base, used, cap) = (uc.r32(blk), uc.r32(blk + 4), uc.r32(blk + 8));
    let end = used as u64 + ((n as u64 + 3) & !3);
    if cap as i32 <= 0 || end > cap as u64 {
        return 0;
    }
    uc.w32(blk + 4, end as u32);
    let p = base.wrapping_add(used);
    fill(uc, p, 0, end as u32 - used);
    p
}

pub fn side_alloc(uc: &mut Emu, size: u32, tag: &'static str) -> u32 {
    let blk = uc.get_data().rt.gblock;
    let used = if blk != 0 { uc.r32(blk + 4) } else { 0 };
    let d = uc.get_data_mut();
    while let Some(&(mark, p)) = d.rt.pool_side.last() {
        if mark <= used {
            break;
        }
        d.rt.pool_side.pop();
        d.heap.free(p);
    }
    let p = d.heap.alloc(size, tag, false).unwrap_or(0);
    if p != 0 {
        d.rt.pool_side.push((used, p));
        fill(uc, p, 0, size);
    }
    p
}

fn side_free(uc: &mut Emu, blk: u32) {
    let d = uc.get_data_mut();
    if blk == d.rt.gblock {
        for (_, p) in std::mem::take(&mut d.rt.pool_side) {
            d.heap.free(p);
        }
    }
}

pub fn pool_reset(uc: &mut Emu, blk: u32) {
    side_free(uc, blk);
    let cap = uc.r32(blk + 8);
    if cap as i32 > 0 {
        if uc.get_data().rt.old_calls.is_empty() {
            let base = uc.r32(blk);
            fill(uc, base, 0, cap);
        }
        uc.w32(blk + 4, 0);
    }
}

pub fn pool_release(uc: &mut Emu, blk: u32) {
    side_free(uc, blk);
    if uc.r32(blk + 8) as i32 > 0 {
        let base = uc.r32(blk);
        uc.get_data_mut().heap.free(base);
        uc.w32(blk + 8, 0);
    }
}

pub fn init_gblock(uc: &mut Emu) {
    let size = uc.arg(0);
    let blk = gblock_ptr(uc);
    if blk != 0 {
        crate::api::sysmisc::setup_memory_block(uc, blk, size);
    }
    uc.ret(0);
}

pub fn release_gblock(uc: &mut Emu) {
    let blk = uc.get_data().rt.gblock;
    if blk != 0 {
        pool_release(uc, blk);
        fill(uc, blk, 0, 24);
    }
    uc.ret(0);
}

pub fn reset_gblock(uc: &mut Emu) {
    let blk = uc.get_data().rt.gblock;
    if blk != 0 {
        pool_reset(uc, blk);
    }
    uc.ret(0);
}

pub fn gblock_alloc(uc: &mut Emu, size: u32) -> u32 {
    let p = gblock_reserve(uc, size);
    if p != 0 || size == 0 {
        return p;
    }
    side_alloc(uc, size, "gblock")
}

pub fn gblock_reserve(uc: &mut Emu, size: u32) -> u32 {
    let blk = uc.get_data().rt.gblock;
    if blk != 0 { pool_alloc(uc, blk, size) } else { 0 }
}

pub fn gblock_malloc(uc: &mut Emu) {
    let p = gblock_alloc(uc, uc.arg(0));
    uc.ret(p);
}

pub fn noop(uc: &mut Emu) {
    uc.ret(0);
}
