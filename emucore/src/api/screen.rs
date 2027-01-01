
use crate::machine::{Emu, Mach};
use crate::runtime::{cocall, Rt};
use crate::screens;

pub fn add_screen(uc: &mut Emu) {
    let co = screens::add(uc, uc.arg(0), 0, 1);
    cocall(uc, co);
}

pub fn add_screen_ex(uc: &mut Emu) {
    let co = screens::add(uc, uc.arg(0), uc.arg(1), uc.arg(2));
    cocall(uc, co);
}

pub fn delete_screen(uc: &mut Emu) {
    let co = screens::delete(uc, uc.arg(0));
    cocall(uc, co);
}

pub fn screen_load_res(uc: &mut Emu) {
    let co = screens::load(uc, uc.arg(0), 0);
    cocall(uc, co);
}

pub fn screen_load_res_ex(uc: &mut Emu) {
    let co = screens::load(uc, uc.arg(0), uc.arg(1));
    cocall(uc, co);
}

pub fn notify_load_res(uc: &mut Emu) {
    let co = screens::load_sub(uc, uc.arg(0));
    cocall(uc, co);
}

pub fn change_sub(uc: &mut Emu) {
    uc.get_data_mut().rt.screens.next_sub = uc.arg(0);
    uc.ret(0);
}

pub fn change_screen(uc: &mut Emu) {
    set_next(uc, 0, 1);
}

pub fn change_screen_ex(uc: &mut Emu) {
    set_next(uc, uc.arg(1), uc.arg(2) & 0xFF);
}

fn set_next(uc: &mut Emu, param: u32, flag: u32) {
    let scr = uc.arg(0);
    uc.get_data_mut().rt.screens.next = (scr != 0).then_some((scr, param, flag));
    uc.ret(0);
}

pub fn screen_logic(uc: &mut Emu) {
    let n = uc.get_data().rt.screens.stack.len();
    let co = screens::logic(uc, n, uc.arg(0), uc.arg(1));
    cocall(uc, co);
}

pub fn is_focus(uc: &mut Emu) {
    let top = uc.get_data().rt.screens.stack.last().map(|s| s.scr);
    uc.ret(u32::from(top == Some(uc.arg(0))));
}

pub fn is_bottom(uc: &mut Emu) {
    let bottom = uc.get_data().rt.screens.stack.first().map(|s| s.scr);
    uc.ret(u32::from(bottom == Some(uc.arg(0))));
}

const PAIRS: [(u32, u32); 5] = [(1 << 17, 1 << 2), (1 << 18, 1 << 8), (1 << 15, 1 << 4), (1 << 16, 1 << 6), (1 << 14, 1 << 5)];

pub fn plain(bits: u32) -> u32 {
    PAIRS.iter().fold(bits, |b, &(a, d)| if b & a != 0 { b & !d } else { b })
}

fn ask(uc: &mut Emu, bits: u32) {
    let mask = uc.arg(0);
    let rt = &mut uc.get_data_mut().rt;
    rt.keys_asked |= mask;
    let seen = plain(bits) | bits & rt.keys_digit;
    uc.ret(u32::from(seen & mask != 0));
}

pub fn learn_keys(rt: &mut Rt) {
    let asked = std::mem::take(&mut rt.keys_asked);
    if rt.keys_down | rt.keys_hold | rt.keys_up != 0 {
        return;
    }
    for (a, d) in PAIRS {
        if asked & d != 0 {
            rt.keys_digit = if asked & a == 0 { rt.keys_digit | d } else { rt.keys_digit & !d };
        }
    }
}

pub fn is_key_down(uc: &mut Emu) {
    ask(uc, uc.get_data().rt.keys_down);
}

pub fn is_key_hold(uc: &mut Emu) {
    ask(uc, uc.get_data().rt.keys_hold);
}

pub fn is_key_up(uc: &mut Emu) {
    ask(uc, uc.get_data().rt.keys_up);
}

pub fn cur_key_state(uc: &mut Emu) {
    let rt = &mut uc.get_data_mut().rt;
    rt.keys_asked = !0;
    let v = plain(rt.keys_down);
    uc.ret(v);
}

pub fn zero(uc: &mut Emu) {
    uc.ret(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::tests::blank_machine;

    #[test]
    fn arrows_lose_their_digit() {
        assert_eq!(plain(1 << 17 | 1 << 2), 1 << 17);
        assert_eq!(plain(1 << 14 | 1 << 5), 1 << 14);

        for b in [1 << 2, 1 << 0, 1 << 12, 1 << 11 | 1 << 10] {
            assert_eq!(plain(b), b);
        }
    }

    #[test]
    fn digit_only_modules_get_arrows_as_digits() {
        let mut uc = blank_machine();
        let rt = &mut uc.get_data_mut().rt;
        rt.keys_asked = 1 << 4 | 1 << 6 | 1 << 16;
        learn_keys(rt);
        assert_eq!(rt.keys_digit, 1 << 4, "左只问了数字位，右两样都问了");

        rt.keys_asked = 1 << 15 | 1 << 4;
        rt.keys_hold = 1 << 15;
        learn_keys(rt);
        assert_eq!(rt.keys_digit, 1 << 4);
        rt.keys_asked = 1 << 15 | 1 << 4;
        rt.keys_hold = 0;
        learn_keys(rt);
        assert_eq!(rt.keys_digit, 0);
    }
}
