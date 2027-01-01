
use std::collections::HashMap;

const RAW: &[u8] = include_bytes!("font12.cbef");

pub static FONT_LICENSE: &str = include_str!("FONT-LICENSE.txt");
const MAGIC: &[u8] = b"CBEF";

pub struct Font {

    pub aw: u32,
    pub ah: u32,
    pub hw: u32,
    pub hh: u32,
    abpr: usize,
    hbpr: usize,
    ascii: &'static [u8],
    hanzi: &'static [u8],
    mcache: HashMap<Vec<u8>, u32>,
}

impl Font {
    pub fn load() -> Option<Font> {
        let d = RAW;

        std::hint::black_box(FONT_LICENSE);
        if d.len() < 18 || &d[..4] != MAGIC {
            return None;
        }
        let (aw, ah, hw, hh) = (d[6] as u32, d[7] as u32, d[8] as u32, d[9] as u32);
        let n_ascii = u32::from_le_bytes([d[10], d[11], d[12], d[13]]) as usize;
        let n_hanzi = u32::from_le_bytes([d[14], d[15], d[16], d[17]]) as usize;
        let abpr = ((aw + 7) / 8) as usize;
        let hbpr = ((hw + 7) / 8) as usize;
        let mut o = 18usize;
        let alen = n_ascii * abpr * ah as usize;
        let ascii = d.get(o..o + alen)?;
        o += alen;
        let hlen = n_hanzi * hbpr * hh as usize;
        let hanzi = d.get(o..o + hlen)?;
        Some(Font {
            aw,
            ah,
            hw,
            hh,
            abpr,
            hbpr,
            ascii,
            hanzi,
            mcache: HashMap::new(),
        })
    }

    fn glyph(&self, is_hanzi: bool, idx: i32) -> (&'static [u8], usize) {
        let (h, bpr, buf) = if is_hanzi { (self.hh, self.hbpr, self.hanzi) } else { (self.ah, self.abpr, self.ascii) };
        let n = bpr * h as usize;
        let at = idx.max(0) as usize * n;
        (if idx < 0 { &[] } else { buf.get(at..at + n).unwrap_or(&[]) }, bpr)
    }

    pub fn iter_glyphs(&self, b: &[u8]) -> Vec<(bool, i32, u32)> {
        let mut out = Vec::new();
        let (mut i, n) = (0usize, b.len());
        while i < n {
            let c = b[i];
            if c >= 0xA1 && i + 1 < n && b[i + 1] >= 0xA1 {
                let (hi, lo) = ((c - 0xA1) as i32, (b[i + 1] - 0xA1) as i32);
                out.push((true, hi * 94 + lo, self.hw));
                i += 2;
            } else if c >= 0x80 && i + 1 < n {

                out.push((true, -1, self.hw));
                i += 2;
            } else {
                out.push((false, if c < 128 { c as i32 } else { 0 }, self.aw));
                i += 1;
            }
        }
        out
    }

    pub fn measure(&mut self, b: &[u8]) -> u32 {
        if let Some(&w) = self.mcache.get(b) {
            return w;
        }
        let w: u32 = self.iter_glyphs(b).iter().map(|&(_, _, x)| x).sum();
        if self.mcache.len() > 4096 {
            self.mcache.clear();
        }
        self.mcache.insert(b.to_vec(), w);
        w
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    uc: &mut crate::machine::Emu,
    buf: u32,
    stride: u32,
    sw: u32,
    sh: u32,
    text: &[u8],
    x: i32,
    y: i32,
    color: u16,
) {
    use crate::machine::Mach;
    let le = uc.le();
    let col = if le {
        color.to_le_bytes()
    } else {
        color.to_be_bytes()
    };
    let Some(f) = uc.get_data().rt.font_data.as_ref() else {
        return;
    };
    let glyphs = f.iter_glyphs(text);

    let (x, y, sw, sh, st) = (x as i64, y as i64, sw as i64, sh as i64, stride as i64);
    let total: i64 = glyphs.iter().map(|g| g.2 as i64).sum();
    let (x0, x1) = (x.max(0), (x + total).min(sw));
    let (y0, y1) = (y.max(0), (y + f.hh.max(f.ah) as i64).min(sh));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let n = ((y1 - y0 - 1) * st + x1 - x0) * 2;
    let at = (buf as i64 + (y0 * st + x0) * 2) as u32;
    if !(0..0x100_0000).contains(&n) {
        return;
    }
    let Ok(mut px) = uc.mem_read_as_vec(at as u64, n as usize) else {
        return;
    };
    let mut dirty = false;
    let mut gx = x;
    for (is_h, idx, w) in glyphs {
        let w = w as i64;
        let (bits, bpr) = f.glyph(is_h, idx);
        if gx < x1 && gx + w > x0 && !bits.is_empty() {
            for (dy, row) in bits.chunks_exact(bpr).enumerate() {
                let yy = y + dy as i64;
                if yy < y0 || yy >= y1 {
                    continue;
                }
                for cx in (x0 - gx).max(0)..w.min(x1 - gx) {
                    if row[cx as usize / 8] >> (7 - cx % 8) & 1 != 0 {
                        let k = (((yy - y0) * st + gx + cx - x0) * 2) as usize;
                        px[k..k + 2].copy_from_slice(&col);
                        dirty = true;
                    }
                }
            }
        }
        gx += w;
    }
    if dirty {
        uc.write(at, &px);
    }
}
