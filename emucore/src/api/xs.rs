
use std::collections::HashMap;

use crate::api::{dfpkg, fill};
use crate::machine::{Emu, Mach};
use crate::runtime::{self, Co};

const T_INT: i32 = 0;
const T_FLOAT: i32 = 1;
const T_STR: i32 = 2;
const T_ABS: i32 = 3;
const T_REL: i32 = 4;
const T_REG: i32 = 8;
const T_MARK: i32 = 9;

const MAX_THREADS: usize = 5;

const INSTR_PER_MS: i64 = 400;

const INVOKE_BUDGET: i64 = 4_000_000;

#[derive(Clone, Copy, Default)]
struct Val {
    ty: i32,

    off: i32,
    i: i32,
    f: f32,
    s: u32,
    stk: i32,
    ins: i32,
    func: i32,
    host: i32,
}

struct Instr {
    op: i32,
    ops: Vec<Val>,
}

struct Func {
    entry: i32,
    local: i32,
    frame: i32,
    name: Vec<u8>,
}

struct Thread {
    instrs: Vec<Instr>,
    funcs: Vec<Func>,
    hosts: Vec<Vec<u8>>,
    globals: i32,
    has_main: bool,
    main: usize,
    slice: i32,
    running: bool,
    paused: bool,
    pause_end: u32,
    ret: Val,
    ip: i32,
    stack: Vec<Val>,
    top: i32,
    frame: i32,
}

#[derive(Default)]
pub struct Xs {
    threads: [Option<Box<Thread>>; MAX_THREADS],

    host_api: Vec<(i32, Vec<u8>, u32)>,
    single: bool,
    cur: usize,
    activated: u32,
    exit: bool,
    block: u32,

    strings: HashMap<Vec<u8>, u32>,
}

fn xs<'a>(uc: &'a mut Emu<'_>) -> &'a mut Xs {
    &mut uc.get_data_mut().rt.xs
}

fn now(uc: &Emu) -> u32 {
    uc.get_data().rt.tick as u32
}

fn intern(uc: &mut Emu, s: &[u8]) -> u32 {
    if let Some(p) = xs(uc).strings.get(s) {
        return *p;
    }
    let p = uc.get_data_mut().heap.alloc(s.len() as u32 + 1, "xs_str", false).unwrap_or(0);
    if p != 0 {
        let mut v = s.to_vec();
        v.push(0);
        uc.write(p, &v);
        xs(uc).strings.insert(s.to_vec(), p);
    }
    p
}

fn text(uc: &Emu, p: u32) -> Vec<u8> {
    uc.cstr(p, 4096).unwrap_or_default()
}

pub(super) fn atof(s: &[u8]) -> f64 {
    let s = String::from_utf8_lossy(s);
    let s = s.trim_start();
    let end = s
        .char_indices()
        .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*i == 0 && matches!(c, '+' | '-'))))
        .map_or(s.len(), |t| t.0);
    s[..end].parse().unwrap_or(0.0)
}

fn as_int(uc: &Emu, v: &Val) -> i32 {
    match v.ty {
        T_INT => v.i,
        T_FLOAT => v.f as i32,
        T_STR => atof(&text(uc, v.s)) as i32,
        _ => 0,
    }
}

fn as_float(uc: &Emu, v: &Val) -> f32 {
    match v.ty {
        T_INT => v.i as f32,
        T_FLOAT => v.f,
        T_STR => atof(&text(uc, v.s)) as f32,
        _ => 0.0,
    }
}

fn as_str(uc: &mut Emu, v: &Val) -> u32 {
    match v.ty {
        T_INT => intern(uc, v.i.to_string().as_bytes()),
        T_FLOAT => intern(uc, format!("{:.6}", v.f).as_bytes()),
        T_STR => v.s,
        _ => 0,
    }
}

impl Thread {
    fn get(&self, i: i32) -> Val {
        let i = if i < 0 { i.wrapping_add(self.frame) } else { i };
        usize::try_from(i).ok().and_then(|i| self.stack.get(i)).copied().unwrap_or_default()
    }

    fn set(&mut self, i: i32, v: Val) {
        let i = if i < 0 { i.wrapping_add(self.frame) } else { i };
        if let Some(p) = usize::try_from(i).ok().and_then(|i| self.stack.get_mut(i)) {
            *p = v;
        }
    }

    fn push(&mut self, v: Val) {
        self.set(self.top.max(0), v);
        self.top = self.top.saturating_add(1);
    }

    fn pop(&mut self) -> Val {
        self.top = (self.top - 1).max(0);
        self.get(self.top)
    }

    fn push_frame(&mut self, n: i32) {
        self.top = self.top.saturating_add(n);
        self.frame = self.top;
    }

    fn raw(&self, k: usize) -> Val {
        self.instrs.get(self.ip as usize).and_then(|x| x.ops.get(k)).copied().unwrap_or_default()
    }

    fn slot(&self, o: &Val) -> i32 {
        if o.ty == T_REL { o.stk.wrapping_add(self.get(o.off).i) } else { o.stk }
    }

    fn val(&self, k: usize) -> Val {
        let o = self.raw(k);
        match o.ty {
            T_ABS | T_REL => self.get(self.slot(&o)),
            T_REG => self.ret,
            _ => o,
        }
    }

    fn store(&mut self, k: usize, v: Val) {
        let o = self.raw(k);
        match o.ty {
            T_ABS | T_REL => self.set(self.slot(&o), v),
            T_REG => self.ret = v,
            _ => {}
        }
    }

    fn call(&mut self, f: i32) {
        let Some(fun) = usize::try_from(f).ok().and_then(|i| self.funcs.get(i)) else {
            return;
        };
        let (entry, local) = (fun.entry, fun.local);
        let prev = self.frame;
        self.push(Val { ins: self.ip, ..Val::default() });
        self.push_frame(local + 1);
        self.set(self.top - 1, Val { func: f, off: prev, ..Val::default() });
        self.ip = entry;
    }

    fn reset(&mut self) {
        let main = self.funcs.get(self.main).map(|f| (f.entry, f.local));
        if let (true, Some((entry, _))) = (self.has_main, main) {
            self.ip = entry;
        }
        self.top = 0;
        self.frame = 0;
        self.paused = false;
        self.push_frame(self.globals);
        self.push_frame(main.map_or(0, |m| m.1) + 1);
    }

    fn find(&self, name: &[u8]) -> Option<i32> {
        self.funcs.iter().position(|f| f.name.eq_ignore_ascii_case(name)).map(|i| i as i32)
    }
}

struct Rd<'a>(&'a [u8], usize);

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.0.get(self.1..self.1.checked_add(n)?)?;
        self.1 += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<i32> {
        self.take(1).map(|b| b[0] as i32)
    }

    fn peek(&self) -> usize {
        self.0.get(self.1).copied().unwrap_or(0) as usize
    }
    fn i16(&mut self) -> Option<i32> {
        self.take(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as i32)
    }
    fn i32(&mut self) -> Option<i32> {
        self.take(4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn name(&mut self) -> Option<Vec<u8>> {
        let n = self.u8()? as usize;
        let mut v = self.take(n)?.to_vec();
        if let Some(z) = v.iter().position(|c| *c == 0) {
            v.truncate(z);
        }
        Some(v)
    }

    fn count(&mut self) -> Option<usize> {
        let n = usize::try_from(self.i32()?).ok()?;
        (n <= self.0.len() - self.1).then_some(n)
    }
}

fn parse(d: &[u8], prio: i32) -> Option<(Thread, Vec<Vec<u8>>, u32)> {
    let mut r = Rd(d, 0);
    let mut room = 0u32;
    let mut take = |each: usize, n: usize| room = room.saturating_add((each * n + 3) as u32 & !3);
    if r.take(4)? != b"XSE0" {
        return None;
    }
    r.take(2)?;
    let stack = match r.i32()? {
        n if n <= 0 => 128,
        n => n.min(0x10000),
    };
    take(40, stack as usize);
    let globals = r.i32()?.clamp(0, 0x10000);
    let has_main = r.u8()? != 0;
    let main = r.i32()?.max(0) as usize;
    let file_prio = r.u8()?;
    let slice = r.i32()?;
    let slice = match if prio != 0 { prio } else { file_prio } {
        1 => 20,
        2 => 40,
        3 => 80,
        _ => slice,
    };
    let n = r.count()?;
    take(12, n);
    let mut instrs = Vec::with_capacity(n);
    for _ in 0..n {
        let op = r.i16()?;
        let mut ops = Vec::new();
        for _ in 0..r.u8()? {
            let mut v = Val { ty: r.u8()?, ..Val::default() };
            match v.ty {
                T_INT | T_STR => v.i = r.i32()?,
                T_FLOAT => v.f = r.i16()? as f32,
                T_ABS => v.stk = r.i32()?,
                T_REL => {
                    v.stk = r.i32()?;
                    v.off = r.i32()?;
                }
                5 => v.ins = r.i32()?,
                6 => v.func = r.i32()?,
                7 => v.host = r.i32()?,
                T_REG => {
                    r.i32()?;
                }
                _ => {}
            }
            ops.push(v);
        }
        take(40, ops.len());
        instrs.push(Instr { op, ops });
    }
    let mut strs = Vec::new();
    let n = r.count()?;
    take(4, n);
    for _ in 0..n {
        let n = usize::try_from(r.i32()?).ok()?;
        strs.push(r.take(n)?.to_vec());
        take(1, n + 1);
    }
    let mut funcs = Vec::new();
    let n = r.count()?;
    take(20, n);
    for _ in 0..n {
        let entry = r.i32()?;
        let params = r.u8()?;
        let local = r.i32()?.clamp(0, 0x10000);
        take(1, r.peek() + 1);
        funcs.push(Func { entry, local, frame: params + local + 1, name: r.name()? });
    }
    let mut hosts = Vec::new();
    let n = r.count()?;
    take(4, n);
    for _ in 0..n {
        take(1, r.peek() + 1);
        hosts.push(r.name()?);
    }
    let t = Thread {
        instrs,
        funcs,
        hosts,
        globals,
        has_main,
        main,
        slice,
        running: false,
        paused: false,
        pause_end: 0,
        ret: Val::default(),
        ip: 0,
        stack: vec![Val { ty: -1, ..Val::default() }; stack as usize],
        top: 0,
        frame: 0,
    };
    Some((t, strs, room))
}

fn thread<'a>(uc: &'a mut Emu<'_>, i: u32) -> Option<&'a mut Thread> {
    xs(uc).threads.get_mut(i as usize)?.as_deref_mut()
}

fn clear(uc: &mut Emu) {
    let x = xs(uc);
    x.threads = Default::default();
    x.host_api.clear();
    x.single = false;
    x.cur = 0;
}

pub fn init(uc: &mut Emu) {
    clear(uc);
    let mut p = xs(uc).block;
    if p == 0 {
        p = uc.get_data_mut().heap.alloc(116 * MAX_THREADS as u32, "xs_scripts", false).unwrap_or(0);
        xs(uc).block = p;
    }
    if p != 0 {
        fill(uc, p, 0, 116 * MAX_THREADS as u32);
    }
    uc.ret(p);
}

pub fn shutdown(uc: &mut Emu) {
    clear(uc);
    uc.ret(0);
}

pub fn load(uc: &mut Emu) {
    let (name, out, prio) = (text(uc, uc.arg(0)), uc.arg(1), uc.arg(2) as i32);
    let name: String = name.iter().map(|c| *c as char).collect();
    match load_named(uc, &name, prio) {
        Some(i) => {
            if out != 0 {
                uc.w32(out, i);
            }
            uc.ret(0);
        }
        None => uc.ret(1),
    }
}

pub fn load_named(uc: &mut Emu, name: &str, prio: i32) -> Option<u32> {
    let slot = xs(uc).threads.iter().position(Option::is_none)?;
    let id = dfpkg::res_id_of_name(uc, name)?;
    let (mut t, strs, room) = parse(&dfpkg::entry_bytes_by_id(uc, id)?, prio)?;
    crate::api::mem::gblock_reserve(uc, room);
    let ptrs: Vec<u32> = strs
        .iter()
        .map(|s| intern(uc, s.split(|c| *c == 0).next().unwrap_or(&[])))
        .collect();
    for v in t.instrs.iter_mut().flat_map(|i| i.ops.iter_mut()).filter(|v| v.ty == T_STR) {
        v.s = usize::try_from(v.i).ok().and_then(|i| ptrs.get(i)).copied().unwrap_or(0);
    }
    t.reset();
    xs(uc).threads[slot] = Some(Box::new(t));
    Some(slot as u32)
}

pub type Fin = Box<dyn FnOnce(&mut Emu) -> Co>;

fn run(uc: &mut Emu, end: Option<u32>, mut budget: i64, fin: Fin) -> Co {
    loop {
        budget -= 1;
        if budget < 0 {
            return fin(uc);
        }
        let t0 = now(uc);
        let x = xs(uc);
        if !x.single {
            let (cur, act) = (x.cur, x.activated);
            let stay = x.threads[cur]
                .as_ref()
                .is_some_and(|t| t.running && act.wrapping_add(t.slice as u32) >= t0);
            if !stay {
                let next = (1..=MAX_THREADS)
                    .map(|k| (cur + k) % MAX_THREADS)
                    .find(|i| x.threads[*i].as_ref().is_some_and(|t| t.running));
                let Some(i) = next else {
                    return fin(uc);
                };
                x.cur = i;
                x.activated = t0;
            }
        }
        let cur = x.cur;
        let Some(t) = x.threads[cur].as_deref_mut() else {
            return fin(uc);
        };
        if t.paused {
            if t.pause_end > t0 {

                if end.is_some() {
                    return fin(uc);
                }
                let d = (t.pause_end - t0) as u64;
                uc.get_data_mut().rt.tick += d;
                continue;
            }
            t.paused = false;
        }
        let f = step(uc, cur, t0);
        let after = move |uc: &mut Emu, fin: Fin| -> Result<Fin, Co> {
            if xs(uc).exit || end.is_some_and(|e| e < now(uc)) {
                return Err(fin(uc));
            }
            Ok(fin)
        };
        if f != 0 {
            return Co::Call(
                f,
                vec![cur as u32],
                Box::new(move |uc, _| match after(uc, fin) {
                    Ok(fin) => run(uc, end, budget, fin),
                    Err(c) => c,
                }),
            );
        }
        if xs(uc).exit || end.is_some_and(|e| e < now(uc)) {
            return fin(uc);
        }
    }
}

fn step(uc: &mut Emu, cur: usize, t0: u32) -> u32 {
    let Some(mut t) = xs(uc).threads[cur].take() else {
        return 0;
    };
    let ip = t.ip;
    let mut host = None;
    match usize::try_from(ip).ok().and_then(|i| t.instrs.get(i)).map(|i| i.op) {

        None => t.running = false,
        Some(op) => match op {
            0 => {
                let v = t.val(1);
                t.store(0, v);
            }
            1..=6 | 10..=12 | 14 | 15 => {
                let (mut d, s) = (t.val(0), t.val(1));
                if d.ty == T_INT {
                    let (a, b) = (d.i, as_int(uc, &s));
                    let sh = b as u32 & 0xFF;
                    d.i = match op {
                        1 => a.wrapping_add(b),
                        2 => a.wrapping_sub(b),
                        3 => a.wrapping_mul(b),
                        4 => a.checked_div(b).unwrap_or(0),
                        5 => a.checked_rem(b).unwrap_or(0),
                        6 => 0,
                        10 => a & b,
                        11 => a | b,
                        12 => a ^ b,
                        14 => a.checked_shl(sh).unwrap_or(0),
                        _ => a >> sh.min(31),
                    };
                } else {
                    let (a, b) = (d.f, as_float(uc, &s));
                    match op {
                        1 => d.f = a + b,
                        2 => d.f = a - b,
                        3 => d.f = a * b,
                        4 => d.f = a / b,
                        6 => d.f = 0.0,
                        _ => {}
                    }
                }
                t.store(0, d);
            }
            7 | 8 | 9 | 13 => {
                let mut d = t.val(0);
                if d.ty == T_INT {
                    d.i = match op {
                        7 => d.i.wrapping_neg(),
                        8 => d.i.wrapping_add(1),
                        9 => d.i.wrapping_sub(1),
                        _ => !d.i,
                    };
                } else {
                    match op {
                        7 => d.f = -d.f,
                        8 => d.f += 1.0,
                        9 => d.f -= 1.0,
                        _ => {}
                    }
                }
                t.store(0, d);
            }
            16 => {
                let (mut d, s) = (t.val(0), t.val(1));
                if d.ty == T_STR {
                    let s = as_str(uc, &s);
                    let mut v = text(uc, d.s);
                    v.extend(text(uc, s));
                    d.s = intern(uc, &v);
                    t.store(0, d);
                }
            }
            17 => {
                let (mut d, s, i) = (t.val(0), t.val(1), t.val(2));
                let s = as_str(uc, &s);
                let i = as_int(uc, &i);
                let c = usize::try_from(i).ok().and_then(|i| text(uc, s).get(i).copied());
                d.ty = T_STR;
                d.s = intern(uc, c.as_slice());
                t.store(0, d);
            }
            18 => {
                let (mut d, i, s) = (t.val(0), t.val(1), t.val(2));
                if d.ty == T_STR {
                    let i = as_int(uc, &i);
                    let s = as_str(uc, &s);
                    let c = text(uc, s).first().copied().unwrap_or(0);
                    let mut v = text(uc, d.s);
                    if let Some(p) = usize::try_from(i).ok().and_then(|i| v.get_mut(i)) {
                        *p = c;
                        let end = v.iter().position(|c| *c == 0).unwrap_or(v.len());
                        d.s = intern(uc, &v[..end]);
                        t.store(0, d);
                    }
                }
            }
            19 => t.ip = t.val(0).ins,
            20..=25 => {
                let (a, b) = (t.val(0), t.val(1));
                let num = |i: std::cmp::Ordering| match op {
                    20 => i.is_eq(),
                    21 => i.is_ne(),
                    22 => i.is_gt(),
                    23 => i.is_lt(),
                    24 => i.is_ge(),
                    _ => i.is_le(),
                };
                let hit = match a.ty {
                    T_INT => num(a.i.cmp(&b.i)),
                    T_STR if op <= 21 => num(text(uc, a.s).cmp(&text(uc, b.s))),
                    T_FLOAT => a.f.partial_cmp(&b.f).map_or(op == 21, num),
                    _ => false,
                };
                if hit {
                    t.ip = t.val(2).ins;
                }
            }
            26 => {
                let v = t.val(0);
                t.push(v);
            }
            27 => {
                let v = t.pop();
                t.store(0, v);
            }
            28 => {
                let f = t.val(0).func;
                t.ip += 1;
                t.call(f);
            }
            29 => {
                let m = t.pop();
                xs(uc).exit = true;
                if let Some((local, frame)) = usize::try_from(m.func)
                    .ok()
                    .and_then(|i| t.funcs.get(i))
                    .map(|f| (f.local, f.frame))
                {
                    let ra = t.get((t.top - (local + 1)).max(0));
                    t.top = (t.top - frame).max(0);
                    t.frame = m.off;
                    t.ip = ra.ins;
                }
            }
            30 => host = t.hosts.get(t.val(0).host as usize).cloned(),
            31 => {
                let v = t.val(0);
                t.pause_end = t0.wrapping_add(as_int(uc, &v) as u32);
                t.paused = true;
            }
            32 => t.running = false,
            _ => {}
        },
    }
    if t.ip == ip {

        t.ip += 1;
    }
    let x = xs(uc);
    x.threads[cur] = Some(t);
    host.and_then(|n| {
        x.host_api
            .iter()
            .find(|h| h.1 == n && (h.0 == -1 || h.0 == cur as i32))
            .map(|h| h.2)
    })
    .unwrap_or(0)
}

pub fn run_scripts(uc: &mut Emu) {
    let ms = uc.arg(0) as i32;
    xs(uc).exit = false;
    let (end, budget) = if ms == -1 {
        (None, INVOKE_BUDGET)
    } else {
        (Some(now(uc).wrapping_add(ms as u32)), ms.max(1) as i64 * INSTR_PER_MS)
    };
    let co = run(uc, end, budget, Box::new(|_| Co::Done(0)));
    runtime::cocall(uc, co);
}

pub fn invoke_func(uc: &mut Emu) {
    let (i, name) = (uc.arg(0), text(uc, uc.arg(1)));
    push_call(uc, i, &name);
    uc.ret(0);
}

fn push_call(uc: &mut Emu, i: u32, name: &[u8]) -> bool {
    let Some(t) = thread(uc, i) else {
        return false;
    };
    let Some(f) = t.find(name) else {
        return false;
    };
    t.call(f);
    true
}

pub fn call_func(uc: &mut Emu) {
    let (i, name) = (uc.arg(0), text(uc, uc.arg(1)));
    let co = call_co(uc, i, &name, Box::new(|_| Co::Done(0)));
    runtime::cocall(uc, co);
}

pub fn call_co(uc: &mut Emu, i: u32, name: &[u8], fin: Fin) -> Co {
    if !push_call(uc, i, name) {
        return fin(uc);
    }
    if let Some(t) = thread(uc, i) {
        let mut m = t.get(t.top - 1);
        m.ty = T_MARK;
        t.set(t.top - 1, m);
    }
    let x = xs(uc);
    let saved = (x.single, x.cur);
    x.single = true;
    x.cur = i as usize;
    x.exit = false;
    run(uc, None, INVOKE_BUDGET, Box::new(move |uc| {
        let x = xs(uc);
        (x.single, x.cur) = saved;
        fin(uc)
    }))
}

pub fn trigger_co(uc: &mut Emu, i: u32, fin: Fin) -> Co {
    start_thread(uc, i);
    push_call(uc, i, b"_main");
    xs(uc).exit = false;
    run(uc, None, INVOKE_BUDGET, fin)
}

pub fn reset(uc: &mut Emu) {
    let i = uc.arg(0);
    if let Some(t) = thread(uc, i) {
        t.reset();
    }
    uc.ret(0);
}

fn start_thread(uc: &mut Emu, i: u32) {
    let t0 = now(uc);
    if let Some(t) = thread(uc, i) {
        t.running = true;
        let x = xs(uc);
        x.cur = i as usize;
        x.activated = t0;
    }
}

pub fn start(uc: &mut Emu) {
    let i = uc.arg(0);
    start_thread(uc, i);
    uc.ret(0);
}

pub fn stop(uc: &mut Emu) {
    let i = uc.arg(0);
    if let Some(t) = thread(uc, i) {
        t.running = false;
    }
    uc.ret(0);
}

pub fn pause(uc: &mut Emu) {
    let (i, ms) = (uc.arg(0), uc.arg(1));
    let t0 = now(uc);
    if let Some(t) = thread(uc, i) {
        t.paused = true;
        t.pause_end = t0.wrapping_add(ms);
    }
    uc.ret(0);
}

pub fn unpause(uc: &mut Emu) {
    let i = uc.arg(0);
    if let Some(t) = thread(uc, i) {
        t.paused = false;
    }
    uc.ret(0);
}

pub fn register(uc: &mut Emu) {
    let (i, name, f) = (uc.arg(0) as i32, text(uc, uc.arg(1)), uc.arg(2));
    if xs(uc).host_api.len() < 64 {
        crate::api::mem::gblock_reserve(uc, name.len() as u32 + 1);
        xs(uc).host_api.push((i, name, f));
    }
    uc.ret(0);
}

pub fn ret_int(uc: &mut Emu) {
    let i = uc.arg(0);
    let v = thread(uc, i).map_or(0, |t| t.ret.i);
    uc.ret(v as u32);
}

pub fn ret_float(uc: &mut Emu) {
    let i = uc.arg(0);
    let v = thread(uc, i).map_or(0, |t| t.ret.f.to_bits());
    uc.ret(v);
}

pub fn ret_str(uc: &mut Emu) {
    let i = uc.arg(0);
    let v = thread(uc, i).map_or(0, |t| t.ret.s);
    uc.ret(v);
}

fn host_return(uc: &mut Emu, set: fn(&mut Val, u32)) {
    let (i, n, v) = (uc.arg(0), uc.arg(1) as i32, uc.arg(2));
    if let Some(t) = thread(uc, i) {
        t.top = t.top.saturating_sub(n).max(0);
        set(&mut t.ret, v);
    }
    uc.ret(0);
}

pub fn host_ret(uc: &mut Emu) {
    host_return(uc, |_, _| {});
}

pub fn host_ret_int(uc: &mut Emu) {
    host_return(uc, |r, v| {
        r.ty = T_INT;
        r.i = v as i32;
    });
}

pub fn host_ret_float(uc: &mut Emu) {
    host_return(uc, |r, v| {
        r.ty = T_FLOAT;
        r.f = f32::from_bits(v);
    });
}

pub fn host_ret_str(uc: &mut Emu) {
    host_return(uc, |r, v| {
        r.ty = T_STR;
        r.s = v;
    });
}

fn param(uc: &mut Emu) -> Val {
    let (i, n) = (uc.arg(0), uc.arg(1) as i32);
    thread(uc, i).map_or_else(Val::default, |t| t.get(t.top.saturating_sub(n).saturating_sub(1)))
}

pub fn param_int(uc: &mut Emu) {
    let v = param(uc);
    let r = as_int(uc, &v);
    uc.ret(r as u32);
}

pub fn param_float(uc: &mut Emu) {
    let v = param(uc);
    let r = as_float(uc, &v);
    uc.ret(r.to_bits());
}

pub fn param_str(uc: &mut Emu) {
    let v = param(uc);
    let r = as_str(uc, &v);
    uc.ret(r);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_rejects() {
        let mut d = b"XSE0\x00\x08".to_vec();
        d.extend([0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 2, 0, 0, 0, 0]);
        d.extend(1i32.to_le_bytes());
        d.extend([32, 0, 1, 0, 7, 0, 0, 0]);
        d.extend(0i32.to_le_bytes());
        d.extend(1i32.to_le_bytes());
        d.extend([0, 0, 0, 0, 0, 2, 0, 0, 0, 4]);
        d.extend(b"MAIN");
        d.extend(0i32.to_le_bytes());
        let (mut t, _, room) = parse(&d, 0).unwrap();

        assert!(room >= 40 * t.stack.len() as u32 && room % 4 == 0);
        t.reset();
        assert_eq!((t.instrs.len(), t.slice, t.top, t.find(b"main")), (1, 40, 4, Some(0)));
        assert!(parse(&d[..d.len() - 5], 0).is_none());
        assert!(parse(b"nope", 0).is_none());
    }
}
