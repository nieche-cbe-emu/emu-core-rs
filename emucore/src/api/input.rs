
use crate::api::fileio::{wstr, wwrite};
use crate::api::text::gb18030_decode;
use crate::machine::{Emu, Mach};
use crate::runtime;

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub title: String,
    pub text: String,

    pub max: u32,

    pub kind: u8,
    pub password: bool,
    back: Back,
}

#[derive(Clone, Copy, Debug, Default)]
enum Back {
    #[default]
    Nowhere,

    Buffer { buf: u32, size: u32, cb: u32 },

    Window(u32),
}

#[derive(Default)]
pub struct Window {

    wndproc: u32,

    text: String,
    max: u32,

    copy: u32,
}

fn open(uc: &mut Emu, password: bool) {
    let (cb, p) = (uc.arg(0), uc.arg(1));

    let widget = uc.get_data().fixed_base && cb & 1 == 0;
    if widget || cb == 0 || p == 0 || uc.r32(p) == 0 || uc.r32(p + 4) == 0 {
        uc.ret(0);
        return;
    }
    let (buf, size) = (uc.r32(p), uc.r32(p + 4).min(4096));
    let title = match uc.r32(p + 8) {
        0 => String::new(),
        t => gb18030_decode(&uc.cstr(t, 128).unwrap_or_default()),
    };
    let r = Request {
        title,
        text: wstr(uc, buf, size as usize),
        max: size - 1,
        kind: uc.r8(p + 12),
        password,
        back: Back::Buffer { buf, size, cb },
    };
    ask(uc, r);
    uc.ret(1);
}

fn ask(uc: &mut Emu, r: Request) {
    let rt = &mut uc.get_data_mut().rt;
    rt.input = Some(r);
    rt.input_new = true;
}

pub fn input_text(uc: &mut Emu) {
    open(uc, false);
}

pub fn input_password(uc: &mut Emu) {
    open(uc, true);
}

pub fn input_is_open(uc: &mut Emu) {
    let v = uc.get_data().rt.input.is_some();
    uc.ret(u32::from(v));
}

pub fn reply(uc: &mut Emu, text: Option<&str>) -> bool {
    let Some(r) = uc.get_data_mut().rt.input.take() else {
        return false;
    };

    let text: Option<String> =
        text.map(|t| t.chars().filter(|c| (*c as u32) < 0x10000 && !c.is_control()).take(r.max as usize).collect());
    match r.back {
        Back::Nowhere => {}
        Back::Buffer { buf, size, cb } => {
            if let Some(t) = &text {
                uc.write(buf, &vec![0u8; 2 * size as usize]);
                wwrite(uc, buf, t);
            }
            runtime::defer(uc, cb, vec![u32::from(text.is_none()), buf], "inputText");
        }
        Back::Window(wndproc) => {
            let msg = if text.is_some() { MSG_OK } else { MSG_CANCEL };
            if let Some(t) = text {
                uc.get_data_mut().rt.input_win.text = t;
            }
            runtime::defer(uc, wndproc, vec![WIN, msg, 0], "inputText");
        }
    }
    true
}

const WIN: u32 = 1;
const CTRL: u32 = 1;
const MSG_OK: u32 = 118;
const MSG_CANCEL: u32 = 119;

pub const OLD_WINDOW: &[u32] = &[1030, 1031, 1035, 1069, 1070, 1094, 1099];

pub fn old_window(uc: &mut Emu, sid: u32) {
    let frame = uc.arg(1);
    if frame == 0 {
        uc.ret(0);
        return;
    }
    match sid {
        1030 => {
            uc.get_data_mut().rt.input_win.wndproc = uc.r32(frame);
            uc.ret(WIN);
        }
        1070 => {
            let (p, max) = (uc.r32(frame + 8), u32::from(uc.r16(frame + 12)));
            let text = if p == 0 || uc.r32(p + 4) == 0 {
                String::new()
            } else {
                let (n, wide, s) = (uc.r16(p) as usize, uc.r8(p + 2) != 0, uc.r32(p + 4));
                if wide {
                    wstr(uc, s, n / 2)
                } else {
                    uc.cstr(s, n).unwrap_or_default().iter().map(|&c| c as char).collect()
                }
            };
            let w = &mut uc.get_data_mut().rt.input_win;
            (w.text, w.max) = (text, max);
            uc.ret(CTRL);
        }
        1035 => {
            let out = uc.r32(frame + 16);
            if out != 0 {
                uc.w32(out, CTRL);
            }
            let w = &uc.get_data().rt.input_win;
            let r = Request {
                text: w.text.clone(),
                max: w.max,
                back: Back::Window(w.wndproc),
                ..Default::default()
            };
            ask(uc, r);
            uc.ret(1);
        }
        1094 | 1099 => {
            let (wide, out) = (sid == 1094, uc.r32(frame + 4));
            let w = &uc.get_data().rt.input_win;
            let (text, old) = (w.text.clone(), w.copy);
            let n = text.chars().count() as u32;
            let heap = &mut uc.get_data_mut().heap;
            heap.free(old);
            let p = heap.alloc(2 * n + 2, "input_text", false).unwrap_or(0);
            uc.get_data_mut().rt.input_win.copy = p;
            let len = if p == 0 || out == 0 {
                0
            } else if wide {
                2 * wwrite(uc, p, &text)
            } else {
                let b: Vec<u8> = text.chars().map(|c| c as u8).chain([0]).collect();
                uc.write(p, &b);
                n
            };
            if out != 0 {
                uc.w32(out, p);
                uc.w16(out + 4, len as u16);
                uc.write(out + 6, &[u8::from(wide)]);
            }
            uc.ret(0);
        }
        1069 => input_is_open(uc),

        _ => uc.ret(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::tests::{blank_machine, heard, note, words};
    use crate::machine::{self, new_trap};
    use crate::runtime::frame;

    fn call(uc: &mut Emu, sid: u32, args: &[u32]) -> u32 {
        let f = words(uc, args);
        uc.setreg(1, f);
        old_window(uc, sid);
        uc.reg(0)
    }

    #[test]
    fn compat_window_hands_the_text_back() {
        fn wndproc(uc: &mut Emu) {
            let (win, msg) = (uc.arg(0), uc.arg(1));
            if msg != MSG_OK {
                note(uc, format!("{win} {msg}"));
                return;
            }
            let out = words(uc, &[0, 0]);
            let f = words(uc, &[CTRL, out]);
            uc.setreg(1, f);
            old_window(uc, 1094);
            let (p, n, wide) = (uc.r32(out), uc.r16(out + 4), uc.r8(out + 6));
            let s = wstr(uc, p, 64);
            note(uc, format!("{win} {msg} {s} {n} {wide}"));
        }
        let mut uc = blank_machine();
        let f = new_trap(&mut uc, "窗口过程", Some(wndproc));
        let slot = words(&mut uc, &[0]);
        for (answer, want) in [(Some("三国演义第一回"), "1 118 三国演义 8 1"), (None, "1 119")] {
            assert_eq!(call(&mut uc, 1030, &[f, 0, 0]), WIN);
            let s = words(&mut uc, &[0]);
            uc.write(s, b"abc\0");
            let old = words(&mut uc, &[3, s]);

            let ctrl = call(&mut uc, 1070, &[3, 0, old, 4, WIN]);
            assert_ne!(ctrl, 0);
            call(&mut uc, 1035, &[0, WIN, ctrl, 0, slot]);
            assert_eq!(uc.r32(slot), ctrl, "编辑框句柄写回去");
            assert_eq!(call(&mut uc, 1069, &[WIN]), 1);
            let r = uc.get_data().rt.input.clone().expect("外壳该看到一次输入");
            assert_eq!((r.text.as_str(), r.max), ("abc", 4));
            assert!(reply(&mut uc, answer));
            assert_eq!(call(&mut uc, 1069, &[WIN]), 0);
            frame(&mut uc, &[]);
            assert_eq!(heard(&mut uc), [want]);
        }
    }

    #[test]
    fn reply_fills_the_buffer() {
        fn cb(uc: &mut Emu) {
            let (r, p) = (uc.arg(0), uc.arg(1));
            let s = wstr(uc, p, 64);
            note(uc, format!("{r} {s}"));
        }
        let mut uc = blank_machine();
        let buf = words(&mut uc, &[0x0042_0041, 0, 0]);
        let cb = new_trap(&mut uc, "回调", Some(cb)) | 1;
        let p = words(&mut uc, &[buf, 6, 0, 0]);
        for (answer, want) in [(None, "1 AB"), (Some("一二三四五六七"), "0 一二三四五")] {
            let f = new_trap(&mut uc, "vmInputText", Some(input_text));
            assert_eq!(machine::call(&mut uc, f, &[cb, p]), 1);
            assert!(reply(&mut uc, answer));
            assert!(!reply(&mut uc, answer), "只能答一次");
            frame(&mut uc, &[]);
            assert_eq!(heard(&mut uc), [want]);
        }
    }
}
