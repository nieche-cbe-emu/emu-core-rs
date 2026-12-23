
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
    buf: u32,
    size: u32,
    cb: u32,
}

fn open(uc: &mut Emu, password: bool) {
    let (cb, p) = (uc.arg(0), uc.arg(1));
    if cb == 0 || p == 0 || uc.r32(p) == 0 || uc.r32(p + 4) == 0 {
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
        buf,
        size,
        cb,
    };
    let rt = &mut uc.get_data_mut().rt;
    rt.input = Some(r);
    rt.input_new = true;
    uc.ret(1);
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
    if let Some(t) = text {

        let t: String = t
            .chars()
            .filter(|c| (*c as u32) < 0x10000 && !c.is_control())
            .take(r.max as usize)
            .collect();
        uc.write(r.buf, &vec![0u8; 2 * r.size as usize]);
        wwrite(uc, r.buf, &t);
    }
    runtime::defer(uc, r.cb, vec![u32::from(text.is_none()), r.buf], "inputText");
    true
}
