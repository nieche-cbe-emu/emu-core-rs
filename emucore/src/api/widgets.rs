
use crate::api::gfx_api::clip_blit;
use crate::api::{pubui, text};
use crate::gfx;
use crate::machine::{ApiFn, Emu, Mach};
use crate::runtime::{self, cocall, method, Co};
use crate::screens;

const NO_TIMER: u16 = 0xFFFF;
const KEY_OK: u32 = 0x4000;
const KEY_LEFT: u32 = 0x1000;
const KEY_RIGHT: u32 = 0x2000;
const KEY_UP: u32 = 0x2_0000;
const KEY_DOWN: u32 = 0x4_0000;

fn s16(uc: &Emu, a: u32) -> i32 {
    i32::from(uc.r16(a) as i16)
}

fn set16(uc: &mut Emu, a: u32, v: i32) {
    uc.w16(a, v as u16);
}

fn set8(uc: &mut Emu, a: u32, v: u8) {
    uc.write(a, &[v]);
}

fn str_at(uc: &Emu, p: u32) -> Vec<u8> {
    uc.cstr(p, 512).unwrap_or_default()
}

fn font_h(uc: &Emu) -> i32 {
    uc.get_data().rt.font.hh as i32
}

fn img_wh(uc: &Emu, img: u32) -> (i32, i32) {
    if img == 0 || uc.r32(img) == 0 {
        return (0, 0);
    }
    let (w, h) = gfx::img_wh(uc, img);
    (w as i32, h as i32)
}

fn hit(r: [i32; 4], x: i32, y: i32) -> bool {
    r[0] <= x && x <= r[2] && r[1] <= y && y <= r[3]
}

fn start(uc: &mut Emu, at: u32, ms: u64, name: &'static str, f: ApiFn, obj: u32) {
    let cb = method(uc, name, f);
    let id = runtime::start_timer(uc, ms, cb, obj);
    uc.w16(at, id as u16);
}

fn stop(uc: &mut Emu, at: u32) {
    let id = uc.r16(at);
    if id != NO_TIMER {
        runtime::stop_timer(uc, u32::from(id));
        uc.w16(at, NO_TIMER);
    }
}

fn advance(uc: &mut Emu, at: u32, s: &[u8]) {
    let off = s16(uc, at).max(0) as usize;
    let n = if s.get(off).is_some_and(|&c| c >= 0x80) { 2 } else { 1 };
    set16(uc, at, if off + n >= s.len() { 0 } else { (off + n) as i32 });
}

fn tail(uc: &Emu, at: u32, s: &[u8]) -> Vec<u8> {
    s.get(s16(uc, at).max(0) as usize..).unwrap_or_default().to_vec()
}

fn put_methods(uc: &mut Emu, at: u32, list: &[(&'static str, ApiFn)]) {
    for (i, (name, f)) in list.iter().enumerate() {
        let t = method(uc, name, *f);
        uc.w32(at + 4 * i as u32, t);
    }
}

mod p {
    pub const RECT: u32 = 4;
    pub const MSG: u32 = 12;
    pub const MSG2: u32 = 16;
    pub const OFF: u32 = 20;
    pub const RIGHT: u32 = 24;
    pub const LEFT: u32 = 28;
    pub const ICON: u32 = 32;
    pub const FRAMES: u32 = 36;
    pub const FRAME: u32 = 37;
    pub const TIMER: u32 = 40;
    pub const FG: u32 = 44;
    pub const BG: u32 = 46;
    pub const BACK: u32 = 48;
    pub const BAR: u32 = 52;
    pub const BAR_FG: u32 = 56;
    pub const T_SCROLL: u32 = 58;
    pub const T_CLOSE: u32 = 60;
    pub const T_ICON: u32 = 62;
    pub const SCREEN: u32 = 64;
    pub const CB: u32 = 92;
    pub const METHODS: u32 = 96;
    pub const SIZE: u32 = 124;
}

const BOX_BG: u16 = 0xAD53;

fn pop_open(uc: &mut Emu, pp: u32, cb: u32, fill: impl FnOnce(&mut Emu, u32) + 'static) {
    if pp == 0 {
        uc.ret(0);
        return;
    }
    let co = pop_release(uc, pp).then(uc, move |uc, _| {
        let Ok(b) = uc.get_data_mut().heap.alloc(p::SIZE, "popbox", false) else {
            return Co::Done(0);
        };
        uc.write(b, &[0; p::SIZE as usize]);
        uc.w32(pp, b);
        uc.w32(b, pp);
        uc.w16(b + p::BG, BOX_BG);
        set8(uc, b + p::FRAMES, 1);
        fill(uc, b);
        uc.w32(b + p::CB, cb);
        put_methods(
            uc,
            b + p::METHODS,
            &[
                ("PopBox.KeyInit", pop_keys),
                ("PopBox.TextAndIconInit", pop_text),
                ("PopBox.BackGroundInit", pop_back),
                ("PopBox.handlerMessage", pop_logic),
                ("PopBox.PopBoxDisplay", pop_draw),
                ("PopBox.Release", pop_release_api),
                ("PopBox.AddSoftkey", pop_softkey),
            ],
        );
        for at in [p::T_SCROLL, p::T_CLOSE, p::T_ICON] {
            uc.w16(b + at, NO_TIMER);
        }
        let ms = uc.r32(b + p::TIMER);
        if ms != 0 {
            uc.w32(b + p::TIMER, ms.max(500));
            start(uc, b + p::T_CLOSE, u64::from(ms.max(500)), "PopBox.timeout", pop_timeout, b);
        }
        if uc.r8(b + p::FRAMES) > 1 {
            start(uc, b + p::T_ICON, 600, "PopBox.icon", pop_icon, b);
        }
        for (k, name, f) in [
            (screens::S_DESTROY, "PopBox.destroy", pop_destroy as ApiFn),
            (screens::S_LOGIC, "PopBox.handlerMessage", pop_logic),
            (screens::S_RENDER, "PopBox.PopBoxDisplay", pop_draw),
        ] {
            let t = method(uc, name, f);
            uc.w32(b + p::SCREEN + 4 * k, t);
        }
        screens::add(uc, b + p::SCREEN, b, 0)
    });
    cocall(uc, co);
}

pub fn pop_init_ex(uc: &mut Emu) {
    let (pp, a, cb) = (uc.arg(0), uc.arg(1), uc.arg(2));
    pop_open(uc, pp, cb, move |uc, b| {
        if a == 0 {
            return;
        }
        for (from, to) in [
            (0, p::RECT),
            (4, p::RECT + 4),
            (8, p::TIMER),
            (12, p::LEFT),
            (16, p::RIGHT),
            (20, p::MSG),
            (24, p::MSG2),
            (28, p::BACK),
            (36, p::ICON),
            (44, p::BAR),
        ] {
            let v = uc.r32(a + from);
            uc.w32(b + to, v);
        }
        for (from, to) in [(32, p::BG), (34, p::FG), (48, p::BAR_FG)] {
            let v = uc.r16(a + from);
            uc.w16(b + to, v);
        }
        let n = uc.r8(a + 40).max(1);
        set8(uc, b + p::FRAMES, n);
    });
}

pub fn pop_init(uc: &mut Emu) {
    let a: Vec<u32> = (0..6).map(|i| uc.arg(i)).collect();
    pop_open(uc, a[0], a[5], move |uc, b| {
        for (i, v) in [20, 120, 201, 99].into_iter().enumerate() {
            set16(uc, b + p::RECT + 2 * i as u32, v);
        }
        uc.w32(b + p::TIMER, 1000);
        uc.w32(b + p::BACK, a[1]);
        uc.w32(b + p::ICON, a[2]);
        uc.w32(b + p::MSG, a[3]);
        uc.w32(b + p::MSG2, a[4]);
    });
}

fn pop_keys(uc: &mut Emu) {
    let (b, l, r) = (uc.arg(0), uc.arg(1), uc.arg(2));
    uc.w32(b + p::LEFT, l);
    uc.w32(b + p::RIGHT, r);
}

fn pop_text(uc: &mut Emu) {
    let (b, s, icon) = (uc.arg(0), uc.arg(1), uc.arg(2));
    uc.w32(b + p::MSG, s);
    uc.w32(b + p::ICON, icon);
}

fn pop_back(uc: &mut Emu) {
    let (b, img) = (uc.arg(0), uc.arg(1));
    uc.w32(b + p::BACK, img);
}

fn pop_softkey(uc: &mut Emu) {
    pop_keys(uc);
    let (b, img, c) = (uc.arg(0), uc.arg(3), uc.arg(4));
    uc.w32(b + p::BAR, img);
    uc.w16(b + p::BAR_FG, c as u16);
}

fn pop_release(uc: &mut Emu, pp: u32) -> Co {
    let b = if pp == 0 { 0 } else { uc.r32(pp) };
    if b == 0 {
        return Co::Done(0);
    }
    for at in [p::T_SCROLL, p::T_CLOSE, p::T_ICON] {
        stop(uc, b + at);
    }
    screens::delete(uc, b + p::SCREEN).then(uc, move |uc, _| {
        let b = uc.r32(pp);
        if b != 0 {
            uc.get_data_mut().heap.free(b);
            uc.w32(pp, 0);
        }
        Co::Done(0)
    })
}

fn pop_release_api(uc: &mut Emu) {
    let co = pop_release(uc, uc.arg(0));
    cocall(uc, co);
}

fn pop_destroy(uc: &mut Emu) {
    let b = uc.arg(0);
    let pp = if b == 0 { 0 } else { uc.r32(b) };
    let co = pop_release(uc, pp);
    cocall(uc, co);
}

fn pop_fire(uc: &mut Emu, pp: u32, code: u32) -> Co {
    let b = uc.r32(pp);
    let close = move |uc: &mut Emu, _| match uc.r32(pp) {
        0 => Co::Done(1),
        b => {
            let pp = uc.r32(b);
            pop_release(uc, pp).then(uc, |_, _| Co::Done(1))
        }
    };
    match uc.r32(b + p::CB) {
        0 => close(uc, 0),
        cb => Co::Call(cb, vec![b, code], Box::new(close)),
    }
}

fn pop_logic(uc: &mut Emu) {
    let (b, ev, at) = (uc.arg(0), uc.arg(1), uc.arg(2));
    if b == 0 {
        uc.ret(0);
        return;
    }
    let v = uc.r32(at);
    let code = match ev {
        0 if v == KEY_LEFT || v == KEY_OK => Some(0),
        0 if v == KEY_RIGHT => Some(1),
        3 => {
            let (w, h) = (uc.get_data().rt.gfx.w as i32, uc.get_data().rt.gfx.h as i32);
            let (x, y) = ((v & 0xFFFF) as i32, (v >> 16) as i32);
            if hit([10, h - 27, 50, h - 1], x, y) {
                Some(0)
            } else if hit([w - 50, h - 27, w - 10, h - 1], x, y) {
                Some(1)
            } else {
                None
            }
        }
        _ => None,
    };
    match code {

        Some(k) if uc.r32(b + if k == 0 { p::LEFT } else { p::RIGHT }) != 0 => {
            let co = pop_fire(uc, uc.r32(b), k);
            cocall(uc, co);
        }
        _ => uc.ret(u32::from(ev != 9)),
    }
}

fn pop_timeout(uc: &mut Emu) {
    let b = uc.arg(0);
    if uc.r16(b + p::T_CLOSE) != NO_TIMER {
        uc.w16(b + p::T_CLOSE, NO_TIMER);
        let co = pop_fire(uc, uc.r32(b), 2);
        cocall(uc, co);
    }
}

fn pop_icon(uc: &mut Emu) {
    let b = uc.arg(0);
    if uc.r16(b + p::T_ICON) != NO_TIMER {
        let next = (uc.r8(b + p::FRAME) + 1) % uc.r8(b + p::FRAMES).max(1);
        set8(uc, b + p::FRAME, next);
        start(uc, b + p::T_ICON, 500, "PopBox.icon", pop_icon, b);
    }
}

fn pop_scroll(uc: &mut Emu) {
    let b = uc.arg(0);
    if uc.r16(b + p::T_SCROLL) != NO_TIMER {

        let (msg, msg2) = (uc.r32(b + p::MSG), uc.r32(b + p::MSG2));
        let s = str_at(uc, if msg2 != 0 { msg2 } else { msg });
        advance(uc, b + p::OFF, &s);
        start(uc, b + p::T_SCROLL, 200, "PopBox.scroll", pop_scroll, b);
    }
}

fn pop_line(uc: &mut Emu, b: u32, s: Vec<u8>, x: i32, y: i32, w: i32) {
    let fg = uc.r16(b + p::FG);
    if (text::text_width(uc, &s) as i32) < w {
        text::draw_clip(uc, s, x, y, w, 1, fg);
        return;
    }
    let s = tail(uc, b + p::OFF, &s);
    text::draw_clip(uc, s, x, y, w, 0, fg);
    if uc.r16(b + p::T_SCROLL) == NO_TIMER {
        start(uc, b + p::T_SCROLL, 200, "PopBox.scroll", pop_scroll, b);
    }
}

fn pop_draw(uc: &mut Emu) {
    let b = uc.arg(0);
    if b == 0 {
        return;
    }
    let r = b + p::RECT;
    let (x, y, w, h) = (s16(uc, r), s16(uc, r + 2), s16(uc, r + 4), s16(uc, r + 6));
    match uc.r32(b + p::BACK) {
        0 => gfx::fill_rect(uc, x, y, w, h, uc.r16(b + p::BG)),
        img => clip_blit(uc, img, 0, 0, x, y, w, h, false),
    }
    let (msg, msg2) = (uc.r32(b + p::MSG), uc.r32(b + p::MSG2));
    let fh = font_h(uc);
    let (mut at, mut iw, mut ih) = (x, 0, 0);
    let icon = uc.r32(b + p::ICON);
    if icon != 0 {
        (iw, ih) = img_wh(uc, icon);
        let n = i32::from(uc.r8(b + p::FRAMES));
        if n > 1 {
            iw /= n;
        }
        let iy;
        if msg != 0 && msg2 != 0 {
            iy = (h - ih) / 2 + y;
            at = x + (w - iw) / 10;
        } else {
            iy = 2 * (h - ih - fh) / 5 + y;
            at = x + (w - iw) / 2;
        }
        let k = if n > 1 { i32::from(uc.r8(b + p::FRAME)) } else { 0 };
        clip_blit(uc, icon, k * iw, 0, at, iy, iw, h, true);
    }
    if msg != 0 && msg2 != 0 {

        let tx = at + iw + 4;
        let (tw, mid) = (w - tx - 4, h / 2 + y);
        let (s, s2) = (str_at(uc, msg), str_at(uc, msg2));
        let fg = uc.r16(b + p::FG);
        text::draw_clip(uc, s, tx, mid - 8 - fh, tw, 1, fg);
        pop_line(uc, b, s2, tx, mid + 8, tw);
    } else if msg != 0 || msg2 != 0 {
        let s = str_at(uc, msg.max(msg2));
        pop_line(uc, b, s, x + 4, 3 * (h - ih - fh) / 5 + y + ih, w - 8);
    }
    let (sw, sh) = {
        let g = &uc.get_data().rt.gfx;
        (g.w as i32, g.h as i32)
    };
    let (bar, fg) = (uc.r32(b + p::BAR), uc.r16(b + p::BAR_FG));
    let keys = [uc.r32(b + p::LEFT), 0, uc.r32(b + p::RIGHT)];
    if bar == 0 {

        if uc.r16(b + p::BG) == fg {
            uc.w16(b + p::BG, 0xBDF7);
        }
        gfx::fill_rect(uc, 0, sh - 30, sw, 30, uc.r16(b + p::BG));
    }
    pubui::softkeys(uc, false, bar, keys, fg);
}

mod l {
    pub const ROOT: u32 = 4;
    pub const HOT: u32 = 8;

    pub const BAR: u32 = 12;
    pub const SCREEN: u32 = 48;
    pub const IMAGES: u32 = 76;
    pub const I_BACK: u32 = 124;
    pub const I_SEL: u32 = 126;
    pub const I_OPT: u32 = 128;
    pub const I_EXT: u32 = 130;
    pub const TITLE_IMG: u32 = 132;
    pub const TITLE_STYLE: u32 = 136;
    pub const HAS_STYLE: u32 = 142;
    pub const SOFT_IMG: u32 = 144;
    pub const IMG_N: u32 = 148;
    pub const TITLE: u32 = 152;
    pub const LEFT: u32 = 156;
    pub const MID: u32 = 160;
    pub const RIGHT: u32 = 164;
    pub const FG: u32 = 168;
    pub const FG_SEL: u32 = 170;
    pub const BG: u32 = 172;
    pub const BG_SEL: u32 = 174;
    pub const SOFT_FG: u32 = 176;
    pub const MAX: u32 = 178;
    pub const SEL: u32 = 180;
    pub const TOP: u32 = 182;
    pub const COUNT: u32 = 184;
    pub const SHOWN: u32 = 186;
    pub const RECT: u32 = 188;
    pub const BAR_W: u32 = 196;
    pub const ROW_H: u32 = 198;
    pub const OFF: u32 = 200;
    pub const SCROLLS: u32 = 202;
    pub const T_SCROLL: u32 = 204;
    pub const STYLE: u32 = 206;
    pub const SEL_TOP: u32 = 207;
    pub const DIGITS: u32 = 208;
    pub const NO_BAR: u32 = 209;
    pub const CB: u32 = 212;
    pub const METHODS: u32 = 216;
    pub const PASS: u32 = 316;
    pub const SET_PASS: u32 = 320;
    pub const LINES: u32 = 324;
    pub const SET_LINES: u32 = 328;
    pub const SIZE: u32 = 340;
}

mod o {
    pub const PICKED: u32 = 1;
    pub const IMG: u32 = 2;
    pub const TEXT: u32 = 4;
    pub const NEXT: u32 = 132;
    pub const SIZE: u32 = 136;
}

const RADIO: u8 = 1;
const MULTI: u8 = 2;
const NUMBERED: u8 = 4;
const MAX_IMAGES: i32 = 12;

const CLEAR: u16 = 3400;

pub fn list_init_ex(uc: &mut Emu) {
    let (pos, size) = (uc.arg(2), uc.arg(3));
    let (style, flag, cb) = (uc.arg(4), uc.arg(5), uc.arg(6));
    list_open(uc, style as u8, flag & 0xFF, cb, move |uc, at| {
        uc.w32(at, pos);
        uc.w32(at + 4, size);
    });
}

pub fn list_init(uc: &mut Emu) {
    let (style, cb) = (uc.arg(2), uc.arg(3));
    list_open(uc, style as u8, 1, cb, |uc, at| {
        let (w, h) = (uc.get_data().rt.gfx.w as i32, uc.get_data().rt.gfx.h as i32);
        for (i, v) in [0, 30, w, h - 58].into_iter().enumerate() {
            set16(uc, at + 2 * i as u32, v);
        }
    });
}

fn list_open(uc: &mut Emu, style: u8, flag: u32, cb: u32, rect: impl FnOnce(&mut Emu, u32) + 'static) {
    let (pp, max) = (uc.arg(0), uc.arg(1) & 0xFFFF);
    if pp == 0 || max == 0 {
        uc.ret(0);
        return;
    }
    let co = list_release(uc, pp).then(uc, move |uc, _| {
        let room = o::SIZE * (max + 1);
        let Ok(b) = uc.get_data_mut().heap.alloc(l::SIZE, "listbox", false) else {
            return Co::Done(0);
        };
        let Ok(root) = uc.get_data_mut().heap.alloc(room, "listbox", false) else {
            uc.get_data_mut().heap.free(b);
            return Co::Done(0);
        };
        uc.write(b, &[0; l::SIZE as usize]);
        uc.write(root, &vec![0; room as usize]);

        set8(uc, root, 1);
        uc.w32(pp, b);
        uc.w32(b, pp);
        uc.w32(b + l::ROOT, root);
        set16(uc, b + l::MAX, max as i32 + 1);
        put_methods(
            uc,
            b + l::METHODS,
            &[
                ("ListBox.AddOption", list_add),
                ("ListBox.ShowList", list_draw),
                ("ListBox.DoSendMessage", list_send),
                ("ListBox.AddBackground", list_background),
                ("ListBox.SetnumShortCutK", list_digits),
                ("ListBox.SetFontColor", list_font_color),
                ("ListBox.SetBackColor", list_back_color),
                ("ListBox.AddOptionImageList", list_option_image),
                ("ListBox.AddSelectOptionImage", list_select_image),
                ("ListBox.AddSelectOptionImageEx", list_select_image_ex),
                ("ListBox.SetOptionHeight", list_row_height),
                ("ListBox.AddExtOptionImageList", list_ext_image),
                ("ListBox.AddScrollBarImage", list_bar_image),
                ("ListBox.AddTitleBar", list_title),
                ("ListBox.AddTitleBarEx", list_title_ex),
                ("ListBox.AddSoftkeyBar", list_softkeys),
                ("ListBox.SetSoftBarColor", list_soft_color),
                ("ListBox.GetSelectIndex", list_get_picked),
                ("ListBox.SetSelectIndex", list_set_picked),
                ("ListBox.GethighlightIndex", list_get_hot),
                ("ListBox.SethighlightIndex", list_set_hot),
                ("ListBox.GetIndexText", list_get_text),
                ("ListBox.GetMultiSelect", list_get_multi),
                ("ListBox.ClearAllOption", list_clear),
                ("ListBox.Release", list_release_api),
            ],
        );
        put_methods(uc, b + l::SET_PASS, &[("ListBox.SetPassKeyMsg", list_set_pass)]);
        put_methods(uc, b + l::SET_LINES, &[("ListBox.SetItemLineNum", list_set_lines)]);
        uc.w32(b + l::CB, cb);
        for at in [l::I_BACK, l::I_SEL, l::I_OPT, l::I_EXT] {
            set16(uc, b + at, -1);
        }
        uc.w16(b + l::T_SCROLL, NO_TIMER);
        set8(uc, b + l::DIGITS, 1);
        set8(uc, b + l::STYLE, style);
        set8(uc, b + l::PASS, 1);
        rect(uc, b + l::RECT);
        let (y, w, h) = (s16(uc, b + l::RECT + 2), s16(uc, b + l::RECT + 4), s16(uc, b + l::RECT + 6));
        set16(uc, b + l::BAR_W, 8);
        for (i, v) in [w - 8, y, 8, h].into_iter().enumerate() {
            set16(uc, b + l::BAR + 2 * i as u32, v);
        }
        set_row_height(uc, b, 29);
        for (k, name, f) in [
            (screens::S_DESTROY, "ListBox.destroy", list_destroy as ApiFn),
            (screens::S_LOGIC, "ListBox.logic", list_logic),
            (screens::S_RENDER, "ListBox.ShowList", list_draw),
        ] {
            let t = method(uc, name, f);
            uc.w32(b + l::SCREEN + 4 * k, t);
        }
        screens::add(uc, b + l::SCREEN, b, flag).then(uc, |_, _| Co::Done(1))
    });
    cocall(uc, co);
}

fn list_release(uc: &mut Emu, pp: u32) -> Co {
    let b = if pp == 0 { 0 } else { uc.r32(pp) };
    if b == 0 {
        return Co::Done(0);
    }
    stop(uc, b + l::T_SCROLL);
    screens::delete(uc, b + l::SCREEN).then(uc, move |uc, _| {
        let b = uc.r32(pp);
        if b != 0 {
            let root = uc.r32(b + l::ROOT);
            uc.get_data_mut().heap.free(root);
            uc.get_data_mut().heap.free(b);
            uc.w32(pp, 0);
        }
        Co::Done(0)
    })
}

fn list_release_api(uc: &mut Emu) {
    let co = list_release(uc, uc.arg(0));
    cocall(uc, co);
}

fn list_destroy(uc: &mut Emu) {
    let b = uc.arg(0);
    let pp = if b == 0 { 0 } else { uc.r32(b) };
    let co = list_release(uc, pp);
    cocall(uc, co);
}

fn option(uc: &Emu, b: u32, k: i32) -> u32 {
    let mut p = uc.r32(uc.r32(b + l::ROOT) + o::NEXT);
    for _ in 0..k.max(0) {
        if p == 0 {
            break;
        }
        p = uc.r32(p + o::NEXT);
    }
    p
}

fn options(uc: &Emu, b: u32) -> Vec<u32> {
    let n = s16(uc, b + l::COUNT).max(0) as usize;
    let mut v = Vec::new();
    let mut p = uc.r32(uc.r32(b + l::ROOT) + o::NEXT);
    while p != 0 && v.len() < n {
        v.push(p);
        p = uc.r32(p + o::NEXT);
    }
    v
}

fn sync_bar(uc: &mut Emu, b: u32) {
    let (pos, n) = (s16(uc, b + l::SEL), s16(uc, b + l::COUNT));
    let h = s16(uc, b + l::BAR + 6);
    set16(uc, b + l::BAR + 16, (n - 1).max(1));
    set16(uc, b + l::BAR + 14, pos);
    set16(uc, b + l::BAR + 12, (h / n.max(1)).max(14));
}

fn list_add(uc: &mut Emu) {
    let (b, s, img) = (uc.arg(0), uc.arg(1), uc.arg(2) as i16 as i32);
    let mut s = str_at(uc, s);
    s.truncate(127);
    let root = uc.r32(b + l::ROOT);
    let max = s16(uc, b + l::MAX).max(0) as u32;
    let Some(p) = (0..max).map(|i| root + o::SIZE * i).find(|&p| uc.r8(p) == 0) else {
        uc.ret(0);
        return;
    };
    let n = s16(uc, b + l::COUNT);
    let ext = image(uc, b, l::I_EXT);
    let k = if img > 0 {
        img
    } else if img == -1 && ext != 0 && uc.r8(b + l::STYLE) & NUMBERED != 0 {
        let (w, h) = img_wh(uc, ext);
        if h > 0 && n < w / h { n } else { 0 }
    } else {
        0
    };
    uc.write(p, &[0; o::SIZE as usize]);
    set8(uc, p, 1);
    set16(uc, p + o::IMG, k);
    uc.write(p + o::TEXT, &s);
    let last = options(uc, b).last().copied().unwrap_or(root);
    uc.w32(last + o::NEXT, p);
    set16(uc, b + l::COUNT, n + 1);
    sync_bar(uc, b);
    uc.ret(1);
}

fn list_clear(uc: &mut Emu) {
    let b = uc.arg(0);
    let root = uc.r32(b + l::ROOT);
    let max = s16(uc, b + l::MAX).max(0) as usize;
    uc.write(root, &vec![0; o::SIZE as usize * max]);
    set8(uc, root, 1);
    uc.w32(b + l::HOT, 0);
    for at in [l::SEL, l::TOP, l::COUNT, l::OFF] {
        set16(uc, b + at, 0);
    }
    set8(uc, b + l::SCROLLS, 0);
    uc.ret(0);
}

fn image(uc: &Emu, b: u32, which: u32) -> u32 {
    match s16(uc, b + which) {
        k @ 0..MAX_IMAGES => uc.r32(b + l::IMAGES + 4 * k as u32),
        _ => 0,
    }
}

fn add_image(uc: &mut Emu, which: u32) -> i32 {
    let (b, img) = (uc.arg(0), uc.arg(1));
    let n = s16(uc, b + l::IMG_N);
    if !(0..MAX_IMAGES).contains(&n) {
        uc.ret(u32::MAX);
        return -1;
    }
    uc.w32(b + l::IMAGES + 4 * n as u32, img);
    set16(uc, b + l::IMG_N, n + 1);
    set16(uc, b + which, n);
    uc.ret(n as u32);
    n
}

fn list_background(uc: &mut Emu) {
    add_image(uc, l::I_BACK);
}

fn list_option_image(uc: &mut Emu) {
    add_image(uc, l::I_OPT);
}

fn list_ext_image(uc: &mut Emu) {
    add_image(uc, l::I_EXT);
}

fn list_select_image(uc: &mut Emu) {
    let b = uc.arg(0);
    add_image(uc, l::I_SEL);
    set8(uc, b + l::SEL_TOP, 0);
}

fn list_select_image_ex(uc: &mut Emu) {
    let (b, top) = (uc.arg(0), uc.arg(2));
    add_image(uc, l::I_SEL);
    set8(uc, b + l::SEL_TOP, top as u8);
}

fn list_bar_image(uc: &mut Emu) {
    let (b, body, thumb, arrow) = (uc.arg(0), uc.arg(1), uc.arg(2), uc.arg(3));
    if body == 0 || thumb == 0 || arrow == 0 {
        uc.ret(u32::MAX);
        return;
    }
    let w = img_wh(uc, body).0;
    set16(uc, b + l::BAR_W, w);
    uc.w32(b + l::BAR + 20, body);
    uc.w32(b + l::BAR + 24, thumb);
    uc.w32(b + l::BAR + 28, arrow);
    let right = s16(uc, b + l::BAR) + s16(uc, b + l::BAR + 4);
    set16(uc, b + l::BAR, right - w);
    set16(uc, b + l::BAR + 4, w);
    uc.ret(1);
}

fn set_row_height(uc: &mut Emu, b: u32, h: i32) {
    set16(uc, b + l::ROW_H, h);
    let rows = s16(uc, b + l::RECT + 6) / h.max(1);
    set16(uc, b + l::SHOWN, rows);
}

fn list_row_height(uc: &mut Emu) {
    let (b, h) = (uc.arg(0), uc.arg(1) as i16 as i32);
    set_row_height(uc, b, h);
}

fn list_font_color(uc: &mut Emu) {
    let (b, c, sel) = (uc.arg(0), uc.arg(1) as u16, uc.arg(2) as u16);
    uc.w16(b + l::FG, c);
    uc.w16(b + l::FG_SEL, sel);
    uc.w16(b + l::BAR + 32, c);
}

fn list_back_color(uc: &mut Emu) {
    let (b, c, sel) = (uc.arg(0), uc.arg(1) as u16, uc.arg(2) as u16);
    uc.w16(b + l::BG, c);
    uc.w16(b + l::BG_SEL, sel);
    uc.w16(b + l::BAR + 34, c);
}

fn list_title(uc: &mut Emu) {
    let (b, img, s) = (uc.arg(0), uc.arg(1), uc.arg(2));
    uc.w32(b + l::TITLE_IMG, img);
    uc.w32(b + l::TITLE, s);
}

fn list_title_ex(uc: &mut Emu) {
    list_title(uc);
    let (b, style) = (uc.arg(0), uc.arg(3));
    if style != 0 {
        let v = uc.read_upto(style, 6);
        uc.write(b + l::TITLE_STYLE, &v);
        set8(uc, b + l::HAS_STYLE, 1);
    }
    uc.ret(1);
}

fn list_softkeys(uc: &mut Emu) {
    let b = uc.arg(0);
    for (i, at) in [l::SOFT_IMG, l::LEFT, l::MID, l::RIGHT].into_iter().enumerate() {
        let v = uc.arg(1 + i as u32);
        uc.w32(b + at, v);
    }
}

fn list_soft_color(uc: &mut Emu) {
    let (b, c) = (uc.arg(0), uc.arg(1) as u16);
    uc.w16(b + l::SOFT_FG, c);
}

fn list_digits(uc: &mut Emu) {
    let (b, v) = (uc.arg(0), uc.arg(1) as u8);
    set8(uc, b + l::DIGITS, v);
}

fn list_set_pass(uc: &mut Emu) {
    let (b, v) = (uc.arg(0), uc.arg(1) as u8);
    set8(uc, b + l::PASS, v);
}

fn list_set_lines(uc: &mut Emu) {
    let (b, v) = (uc.arg(0), uc.arg(1) as u16);
    uc.w16(b + l::LINES, v);
}

fn list_get_picked(uc: &mut Emu) {
    let k = options(uc, uc.arg(0)).iter().position(|&p| uc.r8(p + o::PICKED) == 1);
    uc.ret(k.map_or(u32::MAX, |k| k as u32));
}

fn list_set_picked(uc: &mut Emu) {
    let p = option(uc, uc.arg(0), uc.arg(1) as i16 as i32);
    let v = u8::from(uc.arg(2) & 0xFF == 1);
    if p != 0 {
        set8(uc, p + o::PICKED, v);
    }
}

fn list_get_hot(uc: &mut Emu) {
    let v = s16(uc, uc.arg(0) + l::SEL);
    uc.ret(v as u32);
}

fn list_set_hot(uc: &mut Emu) {
    let (b, k) = (uc.arg(0), uc.arg(1) as i16 as i32);
    let (n, rows, top) = (s16(uc, b + l::COUNT), s16(uc, b + l::SHOWN), s16(uc, b + l::TOP));
    let k = k.min(n - 1).max(0);
    set16(uc, b + l::SEL, k);
    if k < top || top + rows <= k {
        set16(uc, b + l::TOP, if k + rows > n { (n - rows).max(0) } else { k });
    }
    sync_bar(uc, b);
}

fn list_get_text(uc: &mut Emu) {
    let p = option(uc, uc.arg(0), uc.arg(1) as i16 as i32);
    uc.ret(if p == 0 { 0 } else { p + o::TEXT });
}

fn list_get_multi(uc: &mut Emu) {
    let (b, out) = (uc.arg(0), uc.arg(1));
    if uc.r8(b + l::STYLE) & MULTI == 0 || out == 0 {
        uc.ret(0);
        return;
    }
    let all = options(uc, b);
    let picked = all.iter().enumerate().filter(|(_, &p)| uc.r8(p + o::PICKED) == 1).map(|(i, _)| i as u16);
    let picked: Vec<u16> = picked.take(20).collect();
    for (i, k) in picked.iter().enumerate() {
        uc.w16(out + 2 * i as u32, *k);
    }
    set8(uc, out + 40, picked.len() as u8);
    uc.ret(1);
}

fn list_fire(uc: &mut Emu, b: u32, code: u32) -> Co {
    match uc.r32(b + l::CB) {
        0 => Co::Done(0),
        cb => Co::Call(cb, vec![b, code], Box::new(|_, _| Co::Done(1))),
    }
}

fn list_goto(uc: &mut Emu, b: u32, k: i32, top: i32) {
    set16(uc, b + l::SEL, k);
    set16(uc, b + l::TOP, top);
    set16(uc, b + l::OFF, 0);
    set8(uc, b + l::SCROLLS, 0);
    sync_bar(uc, b);
}

fn list_key(uc: &mut Emu, b: u32, key: u32) -> Co {
    let (sel, top) = (s16(uc, b + l::SEL), s16(uc, b + l::TOP));
    let (n, rows) = (s16(uc, b + l::COUNT), s16(uc, b + l::SHOWN));
    let style = uc.r8(b + l::STYLE);
    match key {
        KEY_RIGHT => list_fire(uc, b, 1),
        KEY_LEFT | KEY_OK => {
            let cur = option(uc, b, sel);
            let mut code = if key == KEY_OK { 4 } else { 0 };
            if style & RADIO != 0 {
                for p in options(uc, b) {
                    set8(uc, p + o::PICKED, u8::from(p == cur));
                }
            } else if key == KEY_OK && style & MULTI != 0 && cur != 0 {
                let on = uc.r8(cur + o::PICKED) == 0;
                set8(uc, cur + o::PICKED, u8::from(on));
                code = if on { 2 } else { 3 };
            }
            list_fire(uc, b, code)
        }
        KEY_UP => {
            let (k, t) = if sel <= 0 { (n - 1, (n - rows).max(0)) } else { (sel - 1, top.min(sel - 1)) };
            list_goto(uc, b, k.max(0), t);
            Co::Done(1)
        }
        KEY_DOWN => {
            let (k, t) = if sel >= n - 1 { (0, 0) } else { (sel + 1, top.max(sel + 2 - rows)) };
            list_goto(uc, b, k, t);
            Co::Done(1)
        }

        k if k.is_power_of_two() && k < 1 << 10 => {
            if uc.r8(b + l::DIGITS) == 0 || style & NUMBERED == 0 {
                return Co::Done(0);
            }
            let want = if k == 1 { 10 } else { k.trailing_zeros() as i32 };
            if want <= n {
                let k = want - 1;
                let t = if rows >= want { 0 } else { k.min(n - rows) };
                list_goto(uc, b, k, t);
            }
            Co::Done(1)
        }
        _ => Co::Done(0),
    }
}

fn list_touch(uc: &mut Emu, b: u32, x: i32, y: i32) -> Co {
    let r = b + l::RECT;
    let (x0, y0, w, h) = (s16(uc, r), s16(uc, r + 2), s16(uc, r + 4), s16(uc, r + 6));
    let (n, rows) = (s16(uc, b + l::COUNT), s16(uc, b + l::SHOWN));
    let pass = |co: Co, uc: &mut Emu| co.then(uc, |_, _| Co::Done(1));
    if n > rows && hit([x0 + w - s16(uc, b + l::BAR_W), y0, x0 + w, y0 + h], x, y) {
        let s = b + l::BAR;
        let thumb = s16(uc, s + 12);
        let mid = thumb / 2 + (s16(uc, s + 6) - thumb) * s16(uc, s + 14) / s16(uc, s + 16).max(1) + s16(uc, s + 2);
        let co = match y.cmp(&mid) {
            std::cmp::Ordering::Less => list_key(uc, b, KEY_UP),
            std::cmp::Ordering::Equal => Co::Done(1),
            std::cmp::Ordering::Greater => list_key(uc, b, KEY_DOWN),
        };
        return pass(co, uc);
    }
    let img = uc.r32(b + l::SOFT_IMG);
    for (side, at, key) in [(0, l::LEFT, KEY_LEFT), (1, l::MID, KEY_OK), (2, l::RIGHT, KEY_RIGHT)] {
        let s = uc.r32(b + at);
        if pubui::softkey_hit(uc, false, img, s, x, y, side) {
            let co = list_key(uc, b, key);
            return pass(co, uc);
        }
    }
    let row = s16(uc, b + l::ROW_H);
    for k in 0..n.min(rows) {
        if hit([x0, y0 + row * k, x0 + w, y0 + row * (k + 1)], x, y) {
            let top = s16(uc, b + l::TOP);
            if top + k == s16(uc, b + l::SEL) {
                let co = list_key(uc, b, KEY_OK);
                return pass(co, uc);
            }
            list_goto(uc, b, top + k, top);
            return Co::Done(1);
        }
    }
    Co::Done(0)
}

fn list_event(uc: &mut Emu, b: u32, ev: u32, at: u32) -> Co {
    let v = uc.r32(at);
    match ev {
        0 => list_key(uc, b, v),
        3 => list_touch(uc, b, (v & 0xFFFF) as i32, (v >> 16) as i32),
        _ => Co::Done(0),
    }
}

fn list_send(uc: &mut Emu) {
    let co = list_event(uc, uc.arg(0), uc.arg(1), uc.arg(2));
    cocall(uc, co);
}

fn list_logic(uc: &mut Emu) {
    let (b, ev, at) = (uc.arg(0), uc.arg(1), uc.arg(2));
    if b == 0 {
        uc.ret(0);
        return;
    }

    let hold = ev < 9 && uc.r8(b + l::PASS) == 0;
    let co = list_event(uc, b, ev, at).then(uc, move |_, r| Co::Done(if hold { 1 } else { r }));
    cocall(uc, co);
}

fn list_tick(uc: &mut Emu) {
    let b = uc.arg(0);
    uc.w16(b + l::T_SCROLL, NO_TIMER);
    if uc.r8(b + l::SCROLLS) == 1 {
        let s = str_at(uc, uc.r32(b + l::HOT) + o::TEXT);
        advance(uc, b + l::OFF, &s);
        start(uc, b + l::T_SCROLL, 1000, "ListBox.scroll", list_tick, b);
    }
}

fn draw_selection(uc: &mut Emu, b: u32, w: i32) {
    let (x, y, row) = (s16(uc, b + l::RECT), s16(uc, b + l::RECT + 2), s16(uc, b + l::ROW_H));
    let y = y + (s16(uc, b + l::SEL) - s16(uc, b + l::TOP)) * row;
    match image(uc, b, l::I_SEL) {
        0 => gfx::fill_rect(uc, x, y, w, row, uc.r16(b + l::BG_SEL)),
        img => {
            let h = img_wh(uc, img).1;
            clip_blit(uc, img, 0, 0, x, y + (row - h).max(0) / 2, w, h.min(row), true);
        }
    }
}

fn draw_option(uc: &mut Emu, b: u32, p: u32, y0: i32, w: i32) {
    let (style, row) = (uc.r8(b + l::STYLE), s16(uc, b + l::ROW_H));
    let (mut x, mut w) = (s16(uc, b + l::RECT) + 10, w - 10);
    let icon = |uc: &mut Emu, img: u32, k: i32, x: &mut i32, w: &mut i32| {
        let s = img_wh(uc, img).1;
        clip_blit(uc, img, k * s, 0, *x, y0 + ((row - s) >> 1), s, s, true);
        *x += s + 10;
        *w -= s + 10;
    };
    let img = image(uc, b, l::I_OPT);
    if img != 0 && style & (RADIO | MULTI) != 0 {
        let on = i32::from(uc.r8(p + o::PICKED) != 0);
        icon(uc, img, if style & RADIO != 0 { on } else { 2 + on }, &mut x, &mut w);
    }
    let img = image(uc, b, l::I_EXT);
    if img != 0 && style & NUMBERED != 0 {
        let k = s16(uc, p + o::IMG);
        icon(uc, img, k, &mut x, &mut w);
    }
    draw_label(uc, b, p, x, y0 + 1, w);
}

fn draw_label(uc: &mut Emu, b: u32, p: u32, x: i32, y: i32, w: i32) {
    let s = uc.cstr(p + o::TEXT, 128).unwrap_or_default();
    let hot = uc.r32(b + l::HOT) == p;
    let c = uc.r16(b + if hot { l::FG_SEL } else { l::FG });
    let free = s16(uc, b + l::ROW_H) - font_h(uc);
    if let Some(i) = s.iter().position(|&c| c == b'\n') {
        text::draw_clip(uc, s[..i].to_vec(), x, y, w, 0, c);
        text::draw_clip(uc, s[i + 1..].to_vec(), x, y + free - 1, w, 0, c);
    } else if hot && text::text_width(uc, &s) as i32 > w {
        let s = tail(uc, b + l::OFF, &s);
        text::draw_clip(uc, s, x, y + (free >> 1), w, 0, c);
        set8(uc, b + l::SCROLLS, 1);
        if uc.r16(b + l::T_SCROLL) == NO_TIMER {
            start(uc, b + l::T_SCROLL, 1000, "ListBox.scroll", list_tick, b);
        }
    } else {
        text::draw_clip(uc, s, x, y + (free >> 1), w, 0, c);
    }
}

fn draw_bar(uc: &mut Emu, s: u32) {
    let (x, y, w, h) = (s16(uc, s), s16(uc, s + 2), s16(uc, s + 4), s16(uc, s + 6));
    let (len, pos, max) = (s16(uc, s + 12), s16(uc, s + 14), s16(uc, s + 16).max(1));
    let (body, thumb, arrow) = (uc.r32(s + 20), uc.r32(s + 24), uc.r32(s + 28));
    let screen = uc.get_data().rt.gfx.img;
    let (tw, th) = img_wh(uc, thumb);
    if body == 0 || thumb == 0 || arrow == 0 || th == 0 {
        let (fg, bg) = (uc.r16(s + 32), uc.r16(s + 34));
        gfx::fill_rect(uc, x, y - 1, w, h + 2, fg);
        gfx::fill_rect(uc, x + 1, y, w - 2, h, bg);
        gfx::fill_rect(uc, x + 1, y + (h - len) * pos / max, w - 2, len, fg);
        return;
    }
    let bw = img_wh(uc, body).0;
    gfx::tile(uc, body, screen, x, y, bw, h);

    let tw = tw / 3;
    let (aw, ah) = img_wh(uc, arrow);
    let aw = aw / 4;
    let at = y + ah + ((h - len - 2 * ah) * pos / max).min(h - len - ah);
    clip_blit(uc, thumb, 0, 0, x, at, tw, th, true);
    let mut from = th;
    while from < len - th {
        clip_blit(uc, thumb, tw, 0, x, at + from, tw, th.min(len - th - from), true);
        from += th;
    }
    clip_blit(uc, thumb, 2 * tw, 0, x, at + len - th - 1, tw, th, true);
    clip_blit(uc, arrow, 0, 0, x, y, aw, ah, true);
    clip_blit(uc, arrow, 2 * aw, 0, x, y + h - ah, aw, ah, true);
}

fn list_draw(uc: &mut Emu) {
    let b = uc.arg(0);
    if b == 0 {
        return;
    }
    let r = b + l::RECT;
    let (x, y, w, h) = (s16(uc, r), s16(uc, r + 2), s16(uc, r + 4), s16(uc, r + 6));
    match image(uc, b, l::I_BACK) {
        0 => {
            let c = uc.r16(b + l::BG);
            if c != CLEAR {
                gfx::fill_rect(uc, x, y, w, h, c);
            }
        }
        img => clip_blit(uc, img, 0, 0, x, y, w, h, false),
    }
    let all = options(uc, b);
    let (top, rows) = (s16(uc, b + l::TOP).max(0) as usize, s16(uc, b + l::SHOWN).max(0) as usize);
    let barred = all.len() > rows && uc.r8(b + l::NO_BAR) == 0;
    let w = w - 5 - if barred { s16(uc, b + l::BAR_W) } else { 0 };
    let hot = all.get(s16(uc, b + l::SEL).max(0) as usize).copied().unwrap_or(0);
    uc.w32(b + l::HOT, hot);

    let over = uc.r8(b + l::SEL_TOP) == 1;
    if !over {
        draw_selection(uc, b, w);
    }
    let row = s16(uc, b + l::ROW_H);
    for (i, &p) in all.iter().skip(top).take(rows).enumerate() {
        if over && p == hot {
            draw_selection(uc, b, w);
        }
        draw_option(uc, b, p, y + row * i as i32, w);
    }
    if barred {
        draw_bar(uc, b + l::BAR);
    }
    let (img, s) = (uc.r32(b + l::TITLE_IMG), uc.r32(b + l::TITLE));
    if uc.r8(b + l::HAS_STYLE) != 0 {
        let t = b + l::TITLE_STYLE;
        pubui::title_at(uc, false, img, s, uc.r16(t), s16(uc, t + 2), s16(uc, t + 4));
    } else {
        pubui::title(uc, false, img, s, 0);
    }
    let keys = [uc.r32(b + l::LEFT), uc.r32(b + l::MID), uc.r32(b + l::RIGHT)];
    pubui::softkeys(uc, false, uc.r32(b + l::SOFT_IMG), keys, uc.r16(b + l::SOFT_FG));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::tests::{blank_machine, heard, note, words};
    use crate::machine::{call, new_trap};
    use crate::runtime::frame;

    fn back(uc: &mut Emu) {
        let code = uc.arg(1);
        note(uc, format!("回调{code}"));
    }

    fn text(uc: &mut Emu, s: &[u8]) -> u32 {
        let mut s = s.to_vec();
        s.resize(s.len() + 4, 0);
        let p = uc.get_data_mut().heap.alloc(s.len() as u32, "test", false).unwrap();
        uc.write(p, &s);
        p
    }

    fn pixel(uc: &Emu, x: u32, y: u32) -> u16 {
        let g = &uc.get_data().rt.gfx;
        let i = (y * g.w + x) as usize * 2;
        let d = gfx::raw565(uc);
        u16::from_le_bytes([d[i], d[i + 1]])
    }

    fn widget_blocks(uc: &Emu) -> usize {
        let live = uc.get_data().heap.by_tag();
        live.iter().filter(|t| t.0 == "popbox" || t.0 == "listbox").map(|t| t.1).sum()
    }

    fn popup(uc: &mut Emu, ms: u32) -> u32 {
        let (msg, ok) = (text(uc, b"hello"), text(uc, b"ok"));
        let (pp, cb) = (words(uc, &[0]), new_trap(uc, "回调", Some(back)));

        let a = words(uc, &[120 << 16 | 20, 99 << 16 | 200, ms, ok, 0, msg, 0, 0, 0xFFFF_001F, 0, 0, 0, 0]);
        let f = new_trap(uc, "开", Some(pop_init_ex));
        call(uc, f, &[pp, a, cb]);
        pp
    }

    #[test]
    fn popup_shows_answers_and_goes_away() {
        let mut uc = blank_machine();
        let pp = popup(&mut uc, 0);
        frame(&mut uc, &[]);
        assert_eq!(pixel(&uc, 30, 130), 0x001F, "框要画出来");

        frame(&mut uc, &[(0, KEY_RIGHT)]);
        assert!(heard(&mut uc).is_empty());
        frame(&mut uc, &[(0, KEY_OK)]);
        assert_eq!(heard(&mut uc), ["回调0"]);
        assert_eq!((uc.r32(pp), widget_blocks(&uc), uc.get_data().rt.screens.count()), (0, 0, 0));
    }

    #[test]
    fn popup_times_out_by_itself() {
        let mut uc = blank_machine();
        let pp = popup(&mut uc, 600);
        for _ in 0..14 {
            frame(&mut uc, &[]);
        }
        assert_ne!(uc.r32(pp), 0);
        for _ in 0..4 {
            frame(&mut uc, &[]);
        }
        assert_eq!(heard(&mut uc), ["回调2"]);
        assert_eq!((uc.r32(pp), widget_blocks(&uc), uc.get_data().rt.timers.len()), (0, 0, 0));
    }

    #[test]
    fn reopening_replaces_the_old_popup() {
        let mut uc = blank_machine();
        let pp = popup(&mut uc, 5000);
        frame(&mut uc, &[]);
        let f = new_trap(&mut uc, "开", Some(pop_init));
        let msg = text(&mut uc, b"again");
        call(&mut uc, f, &[pp, 0, 0, msg, 0, 0]);
        frame(&mut uc, &[]);
        assert_eq!((widget_blocks(&uc), uc.get_data().rt.screens.count(), uc.get_data().rt.timers.len()), (1, 1, 1));

        runtime::app_stop(&mut uc);
        assert_eq!((uc.r32(pp), widget_blocks(&uc), uc.get_data().rt.timers.len()), (0, 0, 0));
    }

    #[test]
    fn list_moves_scrolls_and_picks() {
        let mut uc = blank_machine();
        let (pp, cb) = (words(&mut uc, &[0]), new_trap(&mut uc, "回调", Some(back)));
        let f = new_trap(&mut uc, "开", Some(list_init_ex));

        let r = call(&mut uc, f, &[pp, 5, 30 << 16, 58 << 16 | 240, u32::from(RADIO | NUMBERED), 1, cb]);
        assert_eq!(r, 1);
        let b = uc.r32(pp);
        let m = |uc: &Emu, k: u32| uc.r32(b + l::METHODS + 4 * k);
        let (add, colors, picked, hot, get_text, clear) = (m(&uc, 0), m(&uc, 6), m(&uc, 17), m(&uc, 19), m(&uc, 21), m(&uc, 23));
        call(&mut uc, colors, &[b, 0x1111, 0x2222]);
        for s in [b"a", b"b", b"c"] {
            let s = text(&mut uc, s);
            assert_eq!(call(&mut uc, add, &[b, s, u32::MAX]), 1);
        }
        frame(&mut uc, &[]);
        assert_eq!((pixel(&uc, 2, 32), pixel(&uc, 2, 62)), (0x2222, 0x1111), "第一行是当前项");

        frame(&mut uc, &[(0, KEY_DOWN), (0, KEY_DOWN)]);
        assert_eq!((call(&mut uc, hot, &[b]), s16(&uc, b + l::TOP)), (2, 1));
        assert_eq!(pixel(&uc, 2, 62), 0x2222);

        frame(&mut uc, &[(0, KEY_DOWN)]);
        assert_eq!((call(&mut uc, hot, &[b]), s16(&uc, b + l::TOP)), (0, 0));
        frame(&mut uc, &[(0, KEY_UP)]);
        assert_eq!((call(&mut uc, hot, &[b]), s16(&uc, b + l::TOP)), (2, 1));

        frame(&mut uc, &[(0, 1 << 2), (0, 1 << 9)]);
        assert_eq!(call(&mut uc, hot, &[b]), 1);
        assert_eq!(call(&mut uc, picked, &[b]), u32::MAX, "还没选");
        frame(&mut uc, &[(0, KEY_OK)]);
        assert_eq!((call(&mut uc, picked, &[b]), heard(&mut uc)), (1, vec!["回调4".to_string()]));
        let t = call(&mut uc, get_text, &[b, 2]);
        assert_eq!(uc.cstr(t, 8).unwrap(), b"c");
        call(&mut uc, clear, &[b]);
        assert_eq!(call(&mut uc, get_text, &[b, 0]), 0);
        frame(&mut uc, &[]);
        runtime::app_stop(&mut uc);
        assert_eq!((uc.r32(pp), widget_blocks(&uc)), (0, 0));
    }
}
