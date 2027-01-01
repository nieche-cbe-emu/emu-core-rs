
use crate::api::text::gb18030_decode;
use crate::machine::{Emu, Mach};
use crate::session::json_str;

pub enum Kind {
    Switch(bool),

    Number(i64),

    Pick(Vec<(String, i64, &'static str)>),
}

pub struct Item {
    pub id: &'static str,
    pub label: &'static str,

    pub title: &'static str,

    pub ask: &'static str,

    pub unit: &'static str,
    pub kind: Kind,
}

impl Item {
    pub fn to_json(&self) -> String {
        let body = match &self.kind {
            Kind::Switch(on) => format!("\"kind\":\"switch\",\"on\":{on}"),
            Kind::Number(v) => format!("\"kind\":\"number\",\"value\":{v}"),
            Kind::Pick(rows) => {
                let r: Vec<String> = rows
                    .iter()
                    .map(|(n, v, note)| format!("{{\"name\":{},\"value\":{v},\"note\":{}}}", json_str(n), json_str(note)))
                    .collect();
                format!("\"kind\":\"pick\",\"rows\":[{}]", r.join(","))
            }
        };
        format!(
            "{{\"id\":{},\"label\":{},\"title\":{},\"ask\":{},\"unit\":{},{body}}}",
            json_str(self.id),
            json_str(self.label),
            json_str(self.title),
            json_str(self.ask),
            json_str(self.unit)
        )
    }
}

#[derive(Default)]
pub struct Mods {

    durable: bool,

    patched: Vec<(u32, [u8; 4])>,
    tick: u32,
}

const LOCK_EVERY: u32 = 30;

fn is(uc: &Emu, name: &str) -> bool {
    uc.get_data().rt.module_name == name
}

impl Mods {

    pub fn items(&self, uc: &Emu) -> Vec<Item> {
        if is(uc, "BW") {
            let rows = bw::roster(uc);
            vec![
                Item {
                    id: "level",
                    label: "武将等级",
                    title: if rows.is_empty() { bw::NO_TABLE } else { "选择武将（在出战名单界面改最稳）" },
                    ask: "的等级（1-99，50 级起属性满）",
                    unit: "级",
                    kind: Kind::Pick(rows),
                },
                Item {
                    id: "durability",
                    label: "锁定耐久",
                    title: "",
                    ask: "",
                    unit: "",
                    kind: Kind::Switch(self.durable),
                },
            ]
        } else if let Some(p) = points_at(uc) {
            vec![Item {
                id: "points",
                label: "生存点",
                title: "",
                ask: "生存点（0-999999）",
                unit: "",
                kind: Kind::Number(uc.r32(p) as i64),
            }]
        } else {
            Vec::new()
        }
    }

    pub fn set(&mut self, uc: &mut Emu, id: &str, args: &[i64]) -> String {
        match (id, args) {
            ("level", &[i, lv]) if is(uc, "BW") => bw::set_level(uc, i, lv),
            ("durability", &[on]) if is(uc, "BW") => self.set_durable(uc, on != 0),
            ("points", &[v]) if points_at(uc).is_some() => set_points(uc, v),
            _ => "这个游戏没有这一项".to_string(),
        }
    }

    fn set_durable(&mut self, uc: &mut Emu, on: bool) -> String {
        self.durable = on;
        match self.apply_lock(uc) {
            Err(n) if on => format!("还没找到减耐久的代码（找到 {n} 处），游戏载入后会自动锁定"),
            _ if on => "耐久锁定已打开：武器不再磨损".to_string(),
            _ => "耐久锁定已关闭".to_string(),
        }
    }

    pub fn tick(&mut self, uc: &mut Emu) {
        if !self.durable {
            return;
        }
        self.tick += 1;
        if self.tick % LOCK_EVERY == 0 && is(uc, "BW") {
            let _ = self.apply_lock(uc);
        }
    }

    fn apply_lock(&mut self, uc: &mut Emu) -> Result<(), usize> {

        if self.patched.iter().any(|&(a, old)| !bw::is_site(uc, a, old)) {
            self.patched.clear();
        }
        if self.patched.is_empty() {
            let found = bw::sites(uc);
            if found.len() != 2 {
                return Err(found.len());
            }
            self.patched = found;
        }
        for &(a, old) in &self.patched {
            uc.write(a, if self.durable { &bw::NOP2 } else { &old });
        }
        Ok(())
    }
}

const POINTS_OFF: u32 = 0x57e4;
const POINTS_MAX: i64 = 999_999;

fn points_at(uc: &Emu) -> Option<u32> {
    let st = uc.get_data();
    (is(uc, "IsLet") && st.rw_size >= POINTS_OFF + 4).then_some(st.rw_base + POINTS_OFF)
}

fn set_points(uc: &mut Emu, v: i64) -> String {
    let Some(p) = points_at(uc) else { return String::new() };
    let (old, v) = (uc.r32(p), v.clamp(0, POINTS_MAX));
    uc.w32(p, v as u32);
    format!("生存点 {old} → {v}（打开商城可以看到）")
}

mod bw {
    use super::*;

    const REC: usize = 0x58;
    const UNIT: usize = 0x54;
    const COUNT: usize = 20;

    const ATTRS: [usize; 4] = [0x38, 0x3a, 0x3c, 0x3e];
    const NAME: usize = 0x0a;
    const LEVEL: usize = 0x24;
    const HP: usize = 0x2e;

    const TABLE_PTRS: [u32; 2] = [0x245c, 0x2468];

    const SITE: [u8; 10] = [0x78, 0x41, 0x29, 0x01, 0xd1, 0x03, 0x23, 0x19, 0x56, 0xc1];
    pub const NOP2: [u8; 4] = [0x46, 0xc0, 0x46, 0xc0];

    pub const NO_TABLE: &str = "没找到武将表（游戏还没进到主菜单之后？）";

    fn heap(uc: &Emu) -> (u32, Vec<u8>) {
        let h = &uc.get_data().heap;
        let (base, n) = (h.base, (h.cur - h.base) as usize);
        (base, uc.read_guest(base, n).unwrap_or_default())
    }

    fn find_all<'a>(hay: &'a [u8], key: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
        hay.windows(key.len()).enumerate().filter(move |(_, w)| *w == key).map(|(i, _)| i)
    }

    fn name_of(r: &[u8]) -> &[u8] {
        let n = &r[NAME..NAME + 6];
        &n[..n.iter().position(|&b| b == 0).unwrap_or(n.len())]
    }

    fn tables(base: u32, heap: &[u8]) -> Vec<u32> {
        find_all(heap, b"\xc1\xf5\xb1\xb8")
            .filter_map(|j| j.checked_sub(NAME))
            .filter(|&i| {
                i + COUNT * REC <= heap.len()
                    && (0..COUNT).all(|k| heap[i + k * REC + 4] == k as u8 + 1 && heap[i + k * REC + 5] == 1)
            })
            .map(|i| base + i as u32)
            .collect()
    }

    fn current(uc: &Emu, tables: &[u32]) -> Option<u32> {
        let data = uc.get_data().r9_live;
        let used = TABLE_PTRS.map(|o| uc.r32(data.wrapping_add(o)));
        tables.iter().copied().find(|t| used.contains(t)).or(tables.last().copied())
    }

    fn units(base: u32, heap: &[u8], rec: &[u8], tables: &[u32]) -> Vec<u32> {
        find_all(heap, name_of(rec))
            .filter_map(|j| j.checked_sub(NAME))
            .filter(|&a| a + UNIT <= heap.len())
            .filter(|&a| !tables.iter().any(|&t| (t..t + (COUNT * REC) as u32).contains(&(base + a as u32))))
            .filter(|&a| {
                let r = &heap[a..a + UNIT];
                r[4] == rec[4] && r[5] == 1 && ATTRS.iter().all(|&o| (15..=40).contains(&r[o + 1]))
            })
            .map(|a| base + a as u32)
            .collect()
    }

    pub fn roster(uc: &Emu) -> Vec<(String, i64, &'static str)> {
        let (base, heap) = heap(uc);
        let Some(t) = current(uc, &tables(base, &heap)) else { return Vec::new() };
        let at = (t - base) as usize;
        heap[at..at + COUNT * REC]
            .chunks(REC)
            .map(|r| (gb18030_decode(name_of(r)), r[LEVEL] as i64, if r[2] != 0 { "在队" } else { "" }))
            .collect()
    }

    fn s16(r: &[u8], o: usize) -> i32 {
        i16::from_be_bytes([r[o], r[o + 1]]) as i32
    }

    fn apply_level(r: &mut [u8], lv: u8) {
        let t = lv.min(50) as u32;
        for o in ATTRS {
            let cap = r[o + 1] as u32;
            r[o] = r[o].max((cap * t).div_ceil(50) as u8);
        }
        let ag = r[0x3e] as u32;
        (r[0x45], r[0x46], r[0x48]) = (r[0x38], r[0x3c], r[0x3e]);
        (r[0x47], r[0x49]) = ((ag * 3 / 2) as u8, (ag * 2 / 3) as u8);
        for (max, cur) in [(HP, 0x30), (0x32, 0x34)] {
            let v = s16(r, max).max(9999 * t as i32 / 50) as i16;
            r[max..max + 2].copy_from_slice(&v.to_be_bytes());
            r[cur..cur + 2].copy_from_slice(&v.to_be_bytes());
        }
        r[LEVEL] = lv;
        r[0x23] = 0;
    }

    pub fn set_level(uc: &mut Emu, idx: i64, lv: i64) -> String {
        let lv = lv.clamp(1, 99) as u8;
        let (base, heap) = heap(uc);
        let tables = tables(base, &heap);
        let Some(cur) = current(uc, &tables) else { return NO_TABLE.to_string() };
        let Some(off) = usize::try_from(idx).ok().filter(|&i| i < COUNT).map(|i| i * REC) else {
            return "没有这名武将".to_string();
        };
        let at = (cur - base) as usize + off;
        let old = heap[at..at + REC].to_vec();

        let mut targets: Vec<(u32, usize)> = tables
            .iter()
            .filter(|&&t| t != tables[0] || t == cur)
            .map(|&t| (t + off as u32, REC))
            .collect();
        targets.extend(units(base, &heap, &old, &tables).into_iter().map(|a| (a, UNIT)));
        for (a, n) in targets {
            let i = (a - base) as usize;
            let mut r = heap[i..i + n].to_vec();
            apply_level(&mut r, lv);
            uc.write(a, &r);
        }
        let mut new = old.clone();
        apply_level(&mut new, lv);
        let four = |r: &[u8]| ATTRS.map(|o| r[o].to_string()).join("/");
        format!(
            "{}：等级 {} → {lv}，武力/智力/统帅/敏捷 {} → {}，生命 {} → {}",
            gb18030_decode(name_of(&old)),
            old[LEVEL],
            four(&old),
            four(&new),
            s16(&old, HP),
            s16(&new, HP)
        )
    }

    pub fn sites(uc: &Emu) -> Vec<(u32, [u8; 4])> {
        let (base, heap) = heap(uc);
        find_all(&heap, &SITE)
            .map(|j| j + SITE.len())
            .filter(|&b| b + 4 <= heap.len() && heap[b] & 0xf8 == 0xf0)
            .map(|b| (base + b as u32, heap[b..b + 4].try_into().unwrap()))
            .collect()
    }

    pub fn is_site(uc: &Emu, a: u32, old: [u8; 4]) -> bool {
        let n = SITE.len();
        uc.read_guest(a - n as u32, n + 4)
            .is_ok_and(|b| b[..n] == SITE && (b[n..] == old || b[n..] == NOP2))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::machine::tests::blank_machine;

        fn table() -> Vec<u8> {
            let mut t = vec![0u8; COUNT * REC];
            for (k, r) in t.chunks_mut(REC).enumerate() {
                (r[2], r[4], r[5]) = (u8::from(k < 3), k as u8 + 1, 1);
                r[NAME..NAME + 4].copy_from_slice(if k == 0 { b"\xc1\xf5\xb1\xb8" } else { b"\xb9\xd8\xd3\xf0" });
                for o in ATTRS {
                    (r[o], r[o + 1]) = (4, 30);
                }
                r[LEVEL] = 1;
                r[HP..HP + 2].copy_from_slice(&220i16.to_be_bytes());
            }
            t
        }

        fn put(uc: &mut Emu, b: &[u8]) -> u32 {
            let p = uc.get_data_mut().heap.alloc(b.len() as u32, "test", false).unwrap();
            uc.write(p, b);
            p
        }

        fn bw() -> Emu<'static> {
            let mut uc = blank_machine();
            uc.get_data_mut().rt.module_name = "BW".into();
            uc
        }

        #[test]
        fn level_reaches_every_copy_but_the_template() {
            let mut uc = bw();
            assert!(set_level(&mut uc, 0, 50).starts_with("没找到武将表"));
            assert!(roster(&uc).is_empty());
            let t = table();
            let (template, used, spare) = (put(&mut uc, &t), put(&mut uc, &t), put(&mut uc, &t));
            let unit = put(&mut uc, &t[REC..REC + UNIT]);
            let p = put(&mut uc, &[0; 0x2470]);
            uc.get_data_mut().r9_live = p;
            let found = |uc: &Emu| current(uc, &[template, used, spare]);
            assert_eq!(found(&uc), Some(spare));
            for o in TABLE_PTRS {
                uc.w32(p + o, used);
                assert_eq!(found(&uc), Some(used));
                uc.w32(p + o, 0);
            }
            uc.w32(p + TABLE_PTRS[0], used);

            let r = roster(&uc);
            assert_eq!((r.len(), r[0].0.as_str(), r[0].1, r[0].2, r[3].2), (20, "刘备", 1, "在队", ""));
            let m = set_level(&mut uc, 1, 25);
            assert_eq!(m, "关羽：等级 1 → 25，武力/智力/统帅/敏捷 4/4/4/4 → 15/15/15/15，生命 220 → 4999");
            let lv = |uc: &Emu, a: u32| uc.r8(a + LEVEL as u32);
            assert_eq!([template, used, spare].map(|t| lv(&uc, t + REC as u32)), [1, 25, 25]);
            assert_eq!(lv(&uc, unit), 25);
            assert_eq!(lv(&uc, used), 1);

            let m = set_level(&mut uc, 1, 0);
            assert!(m.contains("25 → 1") && m.contains("15/15/15/15 → 15/15/15/15") && m.contains("4999 → 4999"), "{m}");
            assert!(set_level(&mut uc, 1, 1000).contains("→ 99，"));
            assert_eq!(set_level(&mut uc, 20, 5), "没有这名武将");
            assert_eq!(set_level(&mut uc, -1, 5), "没有这名武将");
        }

        #[test]
        fn durability_lock_follows_the_code() {
            let mut uc = bw();
            let mut m = Mods::default();
            assert!(m.set(&mut uc, "durability", &[1]).contains("找到 0 处"));
            let site = |t: u8| [&SITE[..], &[0xf0, 1, 0xf8, t]].concat();
            let (a, b) = (put(&mut uc, &site(1)) + 10, put(&mut uc, &site(2)) + 10);
            for _ in 0..LOCK_EVERY {
                m.tick(&mut uc);
            }
            let code = |uc: &Emu, a: u32| uc.read_guest(a, 4).unwrap();
            assert_eq!([code(&uc, a), code(&uc, b)], [NOP2, NOP2]);
            assert_eq!(m.set(&mut uc, "durability", &[0]), "耐久锁定已关闭");
            assert_eq!([code(&uc, a), code(&uc, b)], [[0xf0, 1, 0xf8, 1], [0xf0, 1, 0xf8, 2]]);

            assert!(m.set(&mut uc, "durability", &[1]).contains("已打开"));
            uc.write(a - 10, &[0x55; 14]);
            uc.write(b - 10, &[0x55; 14]);
            let (a2, b2) = (put(&mut uc, &site(3)) + 10, put(&mut uc, &site(4)) + 10);
            for _ in 0..LOCK_EVERY {
                m.tick(&mut uc);
            }
            assert_eq!([code(&uc, a), code(&uc, b)], [[0x55; 4]; 2]);
            assert_eq!([code(&uc, a2), code(&uc, b2)], [NOP2, NOP2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::tests::blank_machine;

    #[test]
    fn only_the_right_game_has_them() {
        let mut uc = blank_machine();
        let mut m = Mods::default();
        assert!(m.items(&uc).is_empty());
        for (id, args) in [("level", &[0, 5][..]), ("durability", &[1]), ("points", &[1])] {
            assert_eq!(m.set(&mut uc, id, args), "这个游戏没有这一项");
        }

        uc.get_data_mut().rt.module_name = "IsLet".into();
        uc.get_data_mut().rw_size = POINTS_OFF + 3;
        assert!(m.items(&uc).is_empty());
        uc.get_data_mut().rw_size = POINTS_OFF + 4;
        assert_eq!(m.set(&mut uc, "points", &[5_000_000]), "生存点 0 → 999999（打开商城可以看到）");
        assert!(matches!(m.items(&uc)[..], [Item { id: "points", kind: Kind::Number(999_999), .. }]));
        uc.get_data_mut().rt.module_name = "BW".into();
        let ids: Vec<&str> = m.items(&uc).iter().map(|i| i.id).collect();
        assert_eq!(ids, ["level", "durability"]);
        assert_eq!(m.set(&mut uc, "level", &[1]), "这个游戏没有这一项");
    }

    #[test]
    fn items_become_json() {
        let it = |kind| Item { id: "a", label: "甲", title: "", ask: "\"", unit: "级", kind };
        let head = "{\"id\":\"a\",\"label\":\"甲\",\"title\":\"\",\"ask\":\"\\\"\",\"unit\":\"级\",";
        assert_eq!(it(Kind::Switch(true)).to_json(), format!("{head}\"kind\":\"switch\",\"on\":true}}"));
        assert_eq!(it(Kind::Number(-3)).to_json(), format!("{head}\"kind\":\"number\",\"value\":-3}}"));
        assert_eq!(
            it(Kind::Pick(vec![("刘备".into(), 1, "在队")])).to_json(),
            format!("{head}\"kind\":\"pick\",\"rows\":[{{\"name\":\"刘备\",\"value\":1,\"note\":\"在队\"}}]}}")
        );
    }
}
