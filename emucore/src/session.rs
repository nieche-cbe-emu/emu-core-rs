
use std::collections::HashMap;

use crate::machine::Emu;
use crate::{clock, gfx, runtime};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Touch {
    Down,
    Move,
    Up,
}

impl Touch {

    pub fn from_i32(v: i32) -> Touch {
        match v {
            1 => Touch::Up,
            2 => Touch::Move,
            _ => Touch::Down,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {

    Audio(String),

    Exit,

    Log(String),

    Input {
        title: String,
        text: String,
        max: u32,
        kind: u8,
        password: bool,
    },
}

impl Event {

    pub fn to_json(&self) -> String {
        match self {

            Event::Audio(body) => {
                let inner = body.trim();
                let inner = inner.strip_prefix('{').unwrap_or(inner);
                let inner = inner.strip_suffix('}').unwrap_or(inner);
                format!("{{\"kind\":\"audio\",{inner}}}")
            }
            Event::Exit => "{\"kind\":\"exit\",\"why\":\"module\"}".to_string(),
            Event::Log(t) => format!("{{\"kind\":\"log\",\"text\":{}}}", json_str(t)),
            Event::Input { title, text, max, kind, password } => format!(
                "{{\"kind\":\"input\",\"title\":{},\"text\":{},\"max\":{max},\"type\":{kind},\"password\":{password}}}",
                json_str(title),
                json_str(text)
            ),
        }
    }
}

pub fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

const REP_DELAY: f64 = 0.40;
const REP_RATE: f64 = 0.12;

const SOFT_POS_LEFT: (f64, f64) = (0.08, 0.96);
const SOFT_POS_RIGHT: (f64, f64) = (0.93, 0.96);
const SOFT_BIT_LEFT: u32 = 1 << 12;
const SOFT_BIT_RIGHT: u32 = 1 << 13;

const LOG_KEEP: usize = 1000;

const SOFT_WAIT: i32 = 8;

const SOFT_MIN_CHANGE: f64 = 0.10;

struct SoftPending {
    bit: u32,
    left: i32,
    before: Vec<u8>,
}

pub struct Session {
    pub uc: Emu<'static>,

    keys: u32,

    latched: u32,
    prev_keys: u32,

    rep_next: HashMap<u32, f64>,

    touch: Option<(i32, i32, Touch)>,
    touch_queue: Vec<(i32, i32, Touch)>,

    pen_events: Vec<(u32, u32)>,
    soft: Option<SoftPending>,
    pub frame_no: u64,

    nlog: usize,
    events: Vec<Event>,
    pub alive: bool,
    booted: bool,

    pub cheat: crate::cheat::Cheat,

    mods: crate::mods::Mods,
}

fn now_secs() -> f64 {

    static BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    BASE.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

impl Session {

    pub fn open(path: &str) -> Result<Session, String> {
        let m = cbelib::load(path).map_err(|e| format!("{e}"))?;
        let mut uc = crate::machine::build(&m)?;
        runtime::setup(&mut uc, &m);
        Ok(Session::over(uc))
    }

    fn over(uc: Emu<'static>) -> Session {
        Session {
            uc,
            keys: 0,
            latched: 0,
            prev_keys: 0,
            rep_next: HashMap::new(),
            touch: None,
            touch_queue: Vec::new(),
            pen_events: Vec::new(),
            soft: None,
            frame_no: 0,
            nlog: 0,
            events: Vec::new(),
            alive: true,
            booted: false,
            cheat: crate::cheat::Cheat::default(),
            mods: crate::mods::Mods::default(),
        }
    }

    pub fn use_wall_clock(&mut self) {
        let n = clock::now();

        let up = 60_000 + n.as_millis() as u64 % 3_600_000;
        self.set_clock(n.as_secs(), up, n.as_nanos() as u32 ^ n.as_secs() as u32);
        self.uc.get_data_mut().rt.wall = true;
    }

    pub fn set_clock(&mut self, secs: u64, up_ms: u64, seed: u32) {
        let rt = &mut self.uc.get_data_mut().rt;
        rt.wall = false;
        rt.epoch = secs.saturating_sub(up_ms / 1000);
        rt.tick = up_ms;
        rt.rand_state = seed;
    }

    pub fn boot(&mut self) -> bool {
        if self.booted {
            return true;
        }
        runtime::boot(&mut self.uc);
        runtime::app_start(&mut self.uc);
        self.booted = true;
        true
    }

    pub fn stop(&mut self) {
        self.alive = false;

        if std::mem::replace(&mut self.booted, false) {
            runtime::app_stop(&mut self.uc);
        }
    }

    pub fn set_keys(&mut self, mask: u32) {
        self.latched |= mask & !self.keys;
        self.keys = mask;
    }

    pub fn input_reply(&mut self, text: Option<&str>) -> bool {

        self.latched = 0;
        self.touch_queue.clear();
        crate::api::input::reply(&mut self.uc, text)
    }

    pub fn set_touch(&mut self, x: i32, y: i32, state: Touch) {

        if state == Touch::Move
            && self
                .touch_queue
                .last()
                .is_some_and(|e| e.2 == Touch::Move)
        {
            *self.touch_queue.last_mut().unwrap() = (x, y, state);
        } else if self.touch_queue.len() < 64 || (state == Touch::Up && self.touch_queue.last().is_some_and(|e| e.2 != Touch::Up)) {

            self.touch_queue.push((x, y, state));
        }
    }

    pub fn soft_key(&mut self, side: &str, pressed: bool) {
        if !pressed {
            return;
        }
        let (pos, bit) = match side {
            "left" => (SOFT_POS_LEFT, SOFT_BIT_LEFT),
            "right" => (SOFT_POS_RIGHT, SOFT_BIT_RIGHT),
            _ => return,
        };
        let (w, h) = {
            let g = &self.uc.get_data().rt.gfx;
            (g.w, g.h)
        };
        let x = (w as f64 * pos.0) as i32;
        let y = (h as f64 * pos.1) as i32;
        self.set_touch(x, y, Touch::Down);
        self.set_touch(x, y, Touch::Up);
        self.soft = Some(SoftPending {
            bit,
            left: SOFT_WAIT,
            before: gfx::raw565(&self.uc),
        });
    }

    fn soft_followup(&mut self) {
        let Some(sp) = self.soft.as_mut() else { return };
        sp.left -= 1;
        if sp.left > 0 {
            return;
        }
        let sp = self.soft.take().unwrap();
        let cur = gfx::raw565(&self.uc);

        let n = cur.len() / 16;
        let changed = if sp.before == cur {
            0
        } else {
            (0..cur.len())
                .step_by(16)
                .filter(|&i| sp.before.get(i) != cur.get(i))
                .count()
        };
        if (changed as f64) < n as f64 * SOFT_MIN_CHANGE {
            self.latched |= sp.bit;
        }
    }

    fn autorepeat(&mut self, bits: u32, now: f64) -> u32 {
        let mut out = 0u32;
        for b in 0..32u32 {
            let m = 1u32 << b;
            if bits & m == 0 {
                self.rep_next.remove(&b);
            } else {
                match self.rep_next.get(&b).copied() {
                    None => {
                        self.rep_next.insert(b, now + REP_DELAY);
                    }
                    Some(t) if now >= t => {
                        self.rep_next.insert(b, now + REP_RATE);
                        out |= m;
                    }
                    _ => {}
                }
            }
        }
        out
    }

    fn apply_input(&mut self, now: f64) {
        let bits = self.keys | self.latched;
        self.latched = 0;

        let down = bits & !self.prev_keys;
        let up = self.prev_keys & !bits;
        let rep = self.autorepeat(bits, now);
        self.prev_keys = bits;
        {
            let rt = &mut self.uc.get_data_mut().rt;
            rt.keys_down = down | rep;
            rt.keys_hold = bits;
            rt.keys_up = up;
        }

        if !self.touch_queue.is_empty() {
            let (x, y, st) = self.touch_queue.remove(0);
            let ev = match st {
                Touch::Down => 3,
                Touch::Up => 4,
                Touch::Move => 5,
            };
            if self.pen_events.len() < 64 || (ev == 4 && self.pen_events.last().is_some_and(|e| e.0 != 4)) {
                self.pen_events.push((ev, ((y as u32) << 16) | (x as u32 & 0xFFFF)));
            }
            self.touch = Some((x, y, st));
        }
        if let Some((x, y, st)) = self.touch {
            let rt = &mut self.uc.get_data_mut().rt;
            rt.pointer = (x, y);
            rt.touch_down = u32::from(st == Touch::Down);
            rt.touch_hold = u32::from(st == Touch::Down || st == Touch::Move);
            rt.touch_up = u32::from(st == Touch::Up);
            rt.touch_drag = u32::from(st == Touch::Move);
            self.touch = match st {
                Touch::Up => None,

                Touch::Down => Some((x, y, Touch::Move)),
                Touch::Move => Some((x, y, Touch::Move)),
            };
        }
    }

    fn input_events(&mut self) -> Vec<(u32, u32)> {
        use crate::api::screen::plain;
        let rt = &self.uc.get_data().rt;
        let mut ev = Vec::new();
        for (kind, bits) in [(1, plain(rt.keys_up)), (0, plain(rt.keys_down))] {
            ev.extend((0..32).map(|b| 1 << b).filter(|b| bits & b != 0).map(|b| (kind, b)));
        }
        if !self.pen_events.is_empty() {
            ev.push(self.pen_events.remove(0));
        }
        ev
    }

    pub fn step(&mut self) -> Vec<u8> {
        self.step_at(now_secs())
    }

    pub fn step_at(&mut self, now: f64) -> Vec<u8> {
        if !self.booted {
            return gfx::raw565(&self.uc);
        }
        if self.uc.get_data().rt.input.is_some() {
            self.drain();
            return gfx::raw565(&self.uc);
        }
        self.apply_input(now);
        let events = self.input_events();
        self.cheat.apply_locks(&mut self.uc);
        self.mods.tick(&mut self.uc);

        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            runtime::frame(&mut self.uc, &events);
        }));
        if r.is_err() {
            self.events.push(Event::Log("[宿主错误] 帧执行 panic".to_string()));
        }
        self.frame_no += 1;
        self.soft_followup();
        self.drain();
        gfx::raw565(&self.uc)
    }

    fn drain(&mut self) {
        let auds: Vec<String> = std::mem::take(&mut self.uc.get_data_mut().rt.audio.events);
        for a in auds {
            self.events.push(Event::Audio(a));
        }
        if self.uc.get_data().rt.exit_requested && self.alive {
            self.events.push(Event::Exit);
            self.alive = false;
        }
        let rt = &mut self.uc.get_data_mut().rt;
        if std::mem::take(&mut rt.input_new) {
            if let Some(r) = rt.input.clone() {
                self.events.push(Event::Input {
                    title: r.title,
                    text: r.text,
                    max: r.max,
                    kind: r.kind,
                    password: r.password,
                });
            }
        }
        let logs = &self.uc.get_data().rt.logs;
        if logs.len() > self.nlog {
            let new: Vec<String> = logs[self.nlog..].to_vec();
            self.nlog = logs.len();
            for l in new {
                self.events.push(Event::Log(l));
            }
        }

        if self.nlog > LOG_KEEP * 2 {
            let cut = self.nlog - LOG_KEEP;
            self.uc.get_data_mut().rt.logs.drain(..cut);
            self.nlog -= cut;
        }
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    pub fn put_back_events(&mut self, mut evs: Vec<Event>) {
        evs.append(&mut self.events);
        self.events = evs;
    }

    pub fn peek_logs(&self) -> String {
        self.uc.get_data().rt.logs.join("\n")
    }

    pub fn take_logs(&mut self) -> String {
        let joined = self.uc.get_data().rt.logs.join("\n");
        self.uc.get_data_mut().rt.logs.clear();
        self.nlog = 0;
        joined
    }

    pub fn cheat_cmd(&mut self, line: &str) -> String {
        let mut it = line.split_whitespace();
        let op = it.next().unwrap_or("");
        let id = if op == "set" { it.next().unwrap_or("") } else { "" };
        let nums: Option<Vec<i64>> = it.map(|s| s.parse().ok()).collect();
        let note = match nums.as_deref().map(|n| (op, n)) {
            Some(("list", [])) => String::new(),
            Some(("reset", [])) => {
                self.cheat.reset();
                String::new()
            }
            Some(("search", &[w, v])) => self.sized(w, v, |s, w| {
                s.cheat.search(&s.uc, w, v);
                true
            }),
            Some(("write", &[a, w, v])) => self.sized(w, v, |s, w| s.cheat_write(a as u32, w, v)),
            Some(("lock", &[a, w, v])) => self.sized(w, v, |s, w| {
                let ok = s.cheat_write(a as u32, w, v);
                s.cheat.lock(a as u32, w, v, ok);
                ok
            }),
            Some(("unlock", &[a])) => {
                self.cheat.lock(a as u32, 0, 0, false);
                String::new()
            }
            Some(("set", n)) => self.mods.set(&mut self.uc, id, n),
            _ => "先输入一个整数".to_string(),
        };
        self.cheat_state(note)
    }

    fn sized(&mut self, w: i64, v: i64, f: impl FnOnce(&mut Self, u32) -> bool) -> String {
        if !crate::cheat::fits(w as u32, v) {
            format!("{v} 超出了 {w} 字节的范围")
        } else if !f(self, w as u32) {
            "这个地址写不进去".to_string()
        } else {
            String::new()
        }
    }

    fn cheat_state(&self, note: String) -> String {
        const LIST_MAX: usize = 200;
        let n = self.cheat.count();
        let info = match n {
            _ if !note.is_empty() => note,
            None => "输入一个数值开始搜索。数值变化后（关掉修改器玩一会儿）再输新值筛选。".to_string(),
            Some(0) => "没有找到。换个宽度试试，或点「重新开始」。".to_string(),
            Some(n) if n > LIST_MAX => format!("找到 {n} 个，太多了。回游戏让这个数值变一变，再输新值筛选。"),
            Some(n) => format!("找到 {n} 个。点一个可以修改或锁定。"),
        };
        let hits = match n {
            Some(n) if n <= LIST_MAX => self.cheat_results(n),
            _ => Vec::new(),
        };
        let hits: Vec<String> = hits.iter().map(|(a, v)| format!("[{a},{v}]")).collect();
        let locks: Vec<String> = self.cheat.locks.iter().map(|(a, (w, v))| format!("[{a},{w},{v}]")).collect();
        let mods: Vec<String> = self.mods.items(&self.uc).iter().map(|i| i.to_json()).collect();
        format!(
            "{{\"width\":{},\"count\":{},\"info\":{},\"hits\":[{}],\"locks\":[{}],\"mods\":[{}]}}",
            self.cheat.width(),
            n.map_or(-1, |n| n as i64),
            json_str(&info),
            hits.join(","),
            locks.join(","),
            mods.join(",")
        )
    }

    pub fn cheat_search(&mut self, width: u32, value: i64) -> u32 {
        self.cheat.search(&self.uc, width, value)
    }

    pub fn cheat_reset(&mut self) {
        self.cheat.reset();
    }

    pub fn cheat_results(&self, limit: usize) -> Vec<(u32, u32)> {
        self.cheat.results(&self.uc, limit)
    }

    pub fn cheat_write(&mut self, addr: u32, width: u32, value: i64) -> bool {
        crate::cheat::Cheat::write(&mut self.uc, addr, width, value)
    }

    pub fn mem_read(&self, addr: u32, len: usize) -> Option<Vec<u8>> {
        self.uc.mem_read_as_vec(addr as u64, len).ok()
    }

    pub fn mem_write(&mut self, addr: u32, data: &[u8]) -> bool {
        self.uc.mem_write(addr as u64, data).is_ok()
    }

    pub fn cheat_lock(&mut self, addr: u32, width: u32, value: i64, on: bool) {
        self.cheat.lock(addr, width, value, on);
    }

    pub fn size(&self) -> (u32, u32) {
        let g = &self.uc.get_data().rt.gfx;
        (g.w, g.h)
    }

    pub fn name(&self) -> String {
        self.uc.get_data().rt.module_name.clone()
    }

    pub fn screens(&self) -> u32 {
        self.uc.get_data().rt.screens.count() as u32
    }

    pub fn nonblank(&self) -> u32 {
        gfx::nonblank(&self.uc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::tests::{blank_machine, words};
    use crate::machine::{call, new_trap, Mach};

    fn blank() -> Session {
        let mut s = Session::over(blank_machine());
        s.booted = true;
        s
    }

    fn events(s: &mut Session, mask: u32, now: f64) -> Vec<(u32, u32)> {
        s.set_keys(mask);
        s.apply_input(now);
        s.input_events()
    }

    #[test]
    fn cheat_panel_round_trip() {
        let mut s = blank();
        let a = words(&mut s.uc, &[777, 777, 5]);
        let part = |j: &str, from: &str, to: &str| {
            let i = j.find(from).expect(from) + from.len();
            j[i..i + j[i..].find(to).unwrap()].to_string()
        };
        let info = |j: &str| part(j, "\"info\":\"", "\"");
        let hits = |j: &str| part(j, "\"hits\":[", "],\"locks\"");

        let j = s.cheat_cmd("list");
        assert!(j.starts_with("{\"width\":0,\"count\":-1,\"info\":\"输入一个数值开始搜索。"), "{j}");
        assert!(j.ends_with("\"hits\":[],\"locks\":[],\"mods\":[]}"), "{j}");

        let j = s.cheat_cmd("search 4 777");
        assert_eq!(hits(&j), format!("[{a},777],[{},777]", a + 4));
        assert!(j.contains("\"width\":4,\"count\":2,") && info(&j).starts_with("找到 2 个。"));
        s.uc.w32(a + 4, 778);
        assert_eq!(hits(&s.cheat_cmd("search 4 778")), format!("[{},778]", a + 4));

        let j = s.cheat_cmd(&format!("lock {} 4 -2", a + 4));
        assert!(j.contains(&format!("\"hits\":[[{},4294967294]],\"locks\":[[{},4,-2]]", a + 4, a + 4)), "{j}");
        s.uc.w32(a + 4, 1);
        s.step_at(0.0);
        assert_eq!(s.uc.r32(a + 4), -2i32 as u32);
        assert!(s.cheat_cmd(&format!("unlock {}", a + 4)).contains("\"locks\":[]"));
        s.cheat_cmd(&format!("write {} 4 9", a + 4));
        s.step_at(0.1);
        assert_eq!(s.uc.r32(a + 4), 9);

        for bad in ["search 4 ", "search 4 abc", "search 4 1 2", "search 4 1.5", "write x 4 1", "", "unlock", "unlock y"] {
            let j = s.cheat_cmd(bad);
            assert_eq!(info(&j), "先输入一个整数", "{bad}");
            assert!(j.contains("\"count\":1,"), "{bad} {j}");
        }
        assert_eq!(info(&s.cheat_cmd("search 1 256")), "256 超出了 1 字节的范围");
        assert_eq!(info(&s.cheat_cmd(&format!("lock {a} 2 -32769"))), "-32769 超出了 2 字节的范围");
        let j = s.cheat_cmd("lock 3735879680 4 1");
        assert!(info(&j) == "这个地址写不进去" && j.contains("\"locks\":[]"), "{j}");
        assert_eq!(info(&s.cheat_cmd("set points 5")), "这个游戏没有这一项");
        assert_eq!(s.uc.r32(a), 777);

        assert!(info(&s.cheat_cmd("search 4 123456789")).starts_with("没有找到。"));
        assert!(s.cheat_cmd("reset").contains("\"count\":-1,"));

        let j = s.cheat_cmd("search 1 0");
        assert!(info(&j).contains("太多了") && hits(&j).is_empty(), "{j}");
    }

    #[test]
    fn one_event_per_key_edge() {
        let mut s = blank();
        let (up, two, soft) = (1 << 17, 1 << 2, 1 << 12);
        assert_eq!(events(&mut s, up | two, 0.0), [(0, up)]);
        assert_eq!(events(&mut s, up | two, 0.2), []);
        assert_eq!(events(&mut s, up | two, 0.5), [(0, up)]);

        assert_eq!(events(&mut s, soft, 0.6), [(1, up), (0, soft)]);
        assert_eq!(events(&mut s, 0, 0.7), [(1, soft)]);

        s.set_keys(soft);
        assert_eq!(events(&mut s, 0, 0.8), [(0, soft)]);
        assert_eq!(events(&mut s, 0, 0.9), [(1, soft)]);
    }

    #[test]
    fn taps_arrive_one_per_frame() {
        let mut s = blank();
        s.set_touch(3, 5, Touch::Down);
        s.set_touch(3, 5, Touch::Up);
        assert_eq!(events(&mut s, 0, 0.0), [(3, 5 << 16 | 3)]);
        assert_eq!(events(&mut s, 0, 0.1), [(4, 5 << 16 | 3)]);
        assert_eq!(events(&mut s, 0, 0.2), []);
    }

    #[test]
    fn wall_clock_reaches_the_module() {
        let read = |s: &mut Session| {
            let out = words(&mut s.uc, &[0; 6]);
            let (secs, date) = (
                new_trap(&mut s.uc, "秒", Some(crate::api::sysmisc::total_seconds)),
                new_trap(&mut s.uc, "日期", Some(crate::api::misc2::current_time)),
            );
            let t = call(&mut s.uc, secs, &[]);
            call(&mut s.uc, date, &[out]);
            (t, s.uc.r32(out), s.uc.get_data().rt.rand_state)
        };
        let (mut a, mut b, mut c) = (blank(), blank(), blank());
        assert_eq!(read(&mut a), read(&mut b));
        assert_eq!(read(&mut a).1, 2013);
        c.use_wall_clock();
        let (t, year, seed) = read(&mut c);
        assert!((t as u64).abs_diff(clock::now().as_secs()) <= 2);
        assert!(year >= 2024);
        assert_ne!(seed, read(&mut a).2);
    }
}
