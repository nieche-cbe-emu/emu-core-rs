
use crate::machine::{self, Emu, Mach};
use crate::runtime::{drive, Co};

pub const S_INIT: u32 = 0;
pub const S_DESTROY: u32 = 1;
pub const S_LOGIC: u32 = 2;
pub const S_RENDER: u32 = 3;
pub const S_PAUSE: u32 = 4;
pub const S_RESUME: u32 = 5;
pub const S_LOADRES: u32 = 6;

const DEPTH: usize = 30;

#[derive(Clone, Copy, Debug)]
pub struct Screen {

    pub scr: u32,
    pub param: u32,

    pub flag: u32,
    pub inited: bool,
}

#[derive(Default)]
pub struct Screens {
    pub stack: Vec<Screen>,

    pub next: Option<(u32, u32, u32)>,

    pub loading: (u32, u32),

    pub sub: u32,
    pub next_sub: u32,
    pub loading_sub: u32,
}

impl Screens {
    pub fn count(&self) -> usize {
        self.stack.len() + usize::from(self.sub != 0)
    }
}

fn slot(uc: &Emu, scr: u32, k: u32) -> u32 {
    if scr == 0 {
        0
    } else {
        uc.r32(scr + 4 * k)
    }
}

fn then(uc: &mut Emu, scr: u32, k: u32, args: Vec<u32>, next: impl FnOnce(&mut Emu, u32) -> Co + 'static) -> Co {
    match slot(uc, scr, k) {
        0 => next(uc, 0),
        f => Co::Call(f, args, Box::new(next)),
    }
}

fn run(uc: &mut Emu, scr: u32, k: u32, args: &[u32]) {
    let f = slot(uc, scr, k);
    if f != 0 {
        machine::call(uc, f, args);
    }
}

pub fn add(uc: &mut Emu, scr: u32, param: u32, flag: u32) -> Co {
    let (top, p) = uc.get_data().rt.screens.stack.last().map_or((0, 0), |s| (s.scr, s.param));
    then(uc, top, S_PAUSE, vec![p], move |uc, _| {
        let st = &mut uc.get_data_mut().rt.screens.stack;
        if st.len() < DEPTH {
            st.push(Screen { scr, param, flag: flag & 0xFF, inited: false });
        }
        Co::Done(0)
    })
}

pub fn delete(uc: &mut Emu, scr: u32) -> Co {
    let st = &mut uc.get_data_mut().rt.screens.stack;
    let Some(i) = st.iter().rposition(|s| scr != 0 && s.scr == scr) else {
        return Co::Done(scr);
    };
    let param = st[i].param;

    st[i].scr = 0;
    then(uc, scr, S_DESTROY, vec![param], move |uc, _| {
        let d = uc.get_data_mut();
        let st = &mut d.rt.screens.stack;
        if i < st.len() {
            st.remove(i);
        }
        let under = st.last().filter(|_| i == st.len() && !d.closing).map_or((0, 0), |s| (s.scr, s.param));
        then(uc, under.0, S_RESUME, vec![under.1], |_, _| Co::Done(0))
    })
}

pub fn load(uc: &mut Emu, scr: u32, param: u32) -> Co {
    if slot(uc, scr, S_LOADRES) != 0 {
        uc.get_data_mut().rt.screens.loading = (scr, param);
    }
    then(uc, scr, S_LOADRES, vec![param], |_, r| Co::Done(r))
}

pub fn enter(uc: &mut Emu) {

    uc.get_data_mut().rt.screens.stack.retain(|s| s.scr != 0);
    if uc.get_data().rt.screens.next.is_some() {
        if let Some(old) = uc.get_data_mut().rt.screens.stack.pop() {
            run(uc, old.scr, S_DESTROY, &[old.param]);
        }
        let s = &mut uc.get_data_mut().rt.screens;
        if let Some((scr, param, flag)) = s.next.take() {
            s.stack.push(Screen { scr, param, flag, inited: false });
        }
        s.loading = (0, 0);
    }
    let mut i = 0;
    while let Some(s) = uc.get_data().rt.screens.stack.get(i).copied() {
        if !s.inited {
            run(uc, s.scr, S_INIT, &[s.param]);

            if let Some(x) = uc.get_data_mut().rt.screens.stack.get_mut(i).filter(|x| x.scr == s.scr) {
                x.inited = true;
            }
        }
        i += 1;
    }
}

pub fn logic(uc: &mut Emu, top: usize, ev: u32, data: u32) -> Co {
    for i in (0..top).rev() {
        let Some(s) = uc.get_data().rt.screens.stack.get(i).copied() else {
            continue;
        };
        let f = slot(uc, s.scr, S_LOGIC);
        if f == 0 {
            continue;
        }
        return Co::Call(
            f,
            vec![s.param, ev, data],
            Box::new(move |uc, r| {
                let flag = uc.get_data().rt.screens.stack.get(i).map_or(s.flag, |x| x.flag);
                if r != 0 || (flag != 0 && ev <= 5 && slot(uc, s.scr, S_LOGIC) != 0) {
                    Co::Done(r)
                } else {
                    logic(uc, i, ev, data)
                }
            }),
        );
    }
    Co::Done(0)
}

pub fn event(uc: &mut Emu, ev: u32, word: u32) {
    enter(uc);
    let n = uc.get_data().rt.screens.stack.len();
    let co = logic(uc, n, ev, word);
    drive(uc, co);
}

pub fn render(uc: &mut Emu) {
    let mut i = uc.get_data().rt.screens.stack.iter().rposition(|s| s.flag != 0).unwrap_or(0);
    while let Some(s) = uc.get_data().rt.screens.stack.get(i).copied() {
        if s.inited {
            run(uc, s.scr, S_RENDER, &[s.param]);
        }
        i += 1;
    }
}

pub fn load_sub(uc: &mut Emu, scr: u32) -> Co {
    if slot(uc, scr, S_LOADRES) != 0 {
        uc.get_data_mut().rt.screens.loading_sub = scr;
    }
    then(uc, scr, S_LOADRES, vec![0], |_, r| Co::Done(r))
}

pub fn enter_sub(uc: &mut Emu) {
    if uc.get_data().rt.screens.next_sub == 0 {
        return;
    }
    let old = uc.get_data().rt.screens.sub;
    run(uc, old, S_DESTROY, &[]);
    let s = &mut uc.get_data_mut().rt.screens;
    s.sub = s.next_sub;
    let scr = s.sub;
    run(uc, scr, S_INIT, &[0]);
    let s = &mut uc.get_data_mut().rt.screens;
    s.next_sub = 0;
    s.loading_sub = 0;
}

pub fn sub_alive(uc: &Emu) -> bool {
    let scr = uc.get_data().rt.screens.sub;
    (0..7).any(|k| slot(uc, scr, k) != 0)
}

pub fn frame_sub(uc: &mut Emu, ev: u32, word: u32) {
    for (k, args) in [(S_LOGIC, vec![0, ev, word]), (S_RENDER, vec![0])] {
        let s = &uc.get_data().rt.screens;
        if s.stack.is_empty() {
            let scr = s.sub;
            run(uc, scr, k, &args);
        }
    }
}

pub fn quit(uc: &mut Emu) {
    let s = &mut uc.get_data_mut().rt.screens;
    s.next = None;
    s.next_sub = 0;
    let (scr, param) = std::mem::take(&mut s.loading);
    run(uc, scr, S_DESTROY, &[param]);
    while let Some(s) = uc.get_data_mut().rt.screens.stack.pop() {
        run(uc, s.scr, S_DESTROY, &[s.param]);
    }
    let s = &mut uc.get_data_mut().rt.screens;
    let (loading, sub) = (std::mem::take(&mut s.loading_sub), std::mem::take(&mut s.sub));
    run(uc, loading, S_DESTROY, &[]);
    run(uc, sub, S_DESTROY, &[]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::screen;
    use crate::machine::tests::{blank_machine, heard, note, words};
    use crate::machine::{call, new_trap, ApiFn};
    use crate::runtime;

    fn screen_at(uc: &mut Emu) -> u32 {
        fn log(uc: &mut Emu, name: &str) {
            let p = uc.arg(0) & 0xFF;
            note(uc, format!("{name}{p}"));
            uc.ret(0);
        }
        let h: [ApiFn; 7] = [
            |uc| log(uc, "init"),
            |uc| log(uc, "destroy"),
            |uc| {
                let (p, ev) = (uc.arg(0), uc.arg(1));
                note(uc, format!("logic{}:{ev}", p & 0xFF));
                uc.ret(p >> 8);
            },
            |uc| log(uc, "render"),
            |uc| log(uc, "pause"),
            |uc| log(uc, "resume"),
            |uc| log(uc, "load"),
        ];
        let t = h.map(|f| new_trap(uc, "屏", Some(f)));
        words(uc, &t)
    }

    fn api(uc: &mut Emu, f: ApiFn, args: &[u32]) {
        let t = new_trap(uc, "接口", Some(f));
        call(uc, t, args);
    }

    fn add_ex(uc: &mut Emu, scr: u32, param: u32, flag: u32) {
        api(uc, screen::add_screen_ex, &[scr, param, flag]);
    }

    #[test]
    fn stack_follows_the_firmware() {
        let mut uc = blank_machine();
        let (a, b, c) = (screen_at(&mut uc), screen_at(&mut uc), screen_at(&mut uc));
        add_ex(&mut uc, a, 1, 1);
        add_ex(&mut uc, b, 2, 0);

        assert_eq!(heard(&mut uc), ["pause1"]);
        runtime::frame(&mut uc, &[]);
        assert_eq!(heard(&mut uc), ["init1", "init2", "render1", "render2"]);

        runtime::frame(&mut uc, &[(0, 0x4000)]);
        assert_eq!(heard(&mut uc), ["logic2:0", "logic1:0", "render1", "render2"]);

        add_ex(&mut uc, c, 3, 1);
        runtime::frame(&mut uc, &[(0, 1), (9, 0)]);
        assert_eq!(heard(&mut uc), ["pause2", "init3", "logic3:0", "logic3:9", "logic2:9", "logic1:9", "render3"]);

        api(&mut uc, screen::delete_screen, &[c]);
        assert_eq!(heard(&mut uc), ["destroy3", "resume2"]);

        api(&mut uc, screen::delete_screen, &[a]);
        assert_eq!(heard(&mut uc), ["destroy1"]);

        api(&mut uc, screen::change_screen_ex, &[c, 4, 1]);
        assert_eq!(heard(&mut uc), [""; 0]);
        runtime::frame(&mut uc, &[]);
        assert_eq!(heard(&mut uc), ["destroy2", "init4", "render4"]);

        add_ex(&mut uc, a, 1, 0);
        heard(&mut uc);
        runtime::app_stop(&mut uc);
        assert_eq!(heard(&mut uc), ["destroy1", "destroy4"]);
        assert_eq!(uc.get_data().rt.screens.count(), 0);
    }

    #[test]
    fn handled_events_stop() {
        let mut uc = blank_machine();
        let (a, b) = (screen_at(&mut uc), screen_at(&mut uc));
        add_ex(&mut uc, a, 1, 1);
        add_ex(&mut uc, b, 0x102, 0);
        runtime::frame(&mut uc, &[(0, 1), (9, 0)]);
        let h = heard(&mut uc);
        assert_eq!(h[3..5], ["logic2:0", "logic2:9"]);
        assert!(!h.iter().any(|s| s.starts_with("logic1")));
    }

    #[test]
    fn crashed_destroy_leaves_no_hole() {
        let mut uc = blank_machine();
        let (a, b) = (screen_at(&mut uc), screen_at(&mut uc));
        add_ex(&mut uc, a, 1, 1);
        add_ex(&mut uc, b, 2, 1);
        runtime::frame(&mut uc, &[]);
        heard(&mut uc);
        let udf = words(&mut uc, &[0xe7f0_00f0]);
        uc.w32(b + 4 * S_DESTROY, udf);
        api(&mut uc, screen::delete_screen, &[b]);
        assert!(uc.get_data().exit_reason.is_some());
        runtime::frame(&mut uc, &[]);
        let h = heard(&mut uc);
        assert!(h[0].starts_with("[模块出错]"), "{h:?}");
        assert_eq!(h[1..], ["render1"]);
    }

    #[test]
    fn old_sub_screen_runs_every_frame() {
        let mut uc = blank_machine();
        let (a, b) = (screen_at(&mut uc), screen_at(&mut uc));
        api(&mut uc, screen::change_sub, &[a]);
        runtime::frame(&mut uc, &[]);
        assert_eq!(heard(&mut uc), ["init0", "logic0:255", "render0"]);

        api(&mut uc, screen::notify_load_res, &[b]);
        api(&mut uc, screen::change_sub, &[b]);
        runtime::frame(&mut uc, &[(0, 0x1000)]);

        let h: Vec<String> = heard(&mut uc).iter().map(|s| s.trim_end_matches(char::is_numeric).to_string()).collect();
        assert_eq!(h, ["load", "destroy", "init", "logic0:", "render"]);
    }
}
