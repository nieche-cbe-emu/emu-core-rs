
use crate::machine::{Emu, Mach};
use crate::runtime::NetReq;

pub const NETREQUEST_ERROR: u32 = 9;

pub const NET_OPENCHANNEL_ERROR: u32 = 6;

const WAIT: u64 = 300;

const MAX: usize = 6;

fn request(uc: &mut Emu, cb: u32, out: u32, code: u32, wide: bool) {
    let url = uc.arg(0);
    let rt = &mut uc.get_data_mut().rt;
    if url == 0 || rt.net.len() >= MAX {
        uc.ret(0);
        return;
    }
    rt.net_id += 1;
    let (id, due) = (rt.net_id, rt.tick + WAIT);
    rt.net.push(NetReq { id, due, cb, code, wide });
    if out != 0 {
        uc.w32(out, id);
    }
    uc.ret(1);
}

pub fn get_http(uc: &mut Emu) {
    request(uc, uc.arg(1), uc.arg(2), NETREQUEST_ERROR, false);
}

pub fn post_http(uc: &mut Emu) {
    request(uc, uc.arg(3), uc.arg(4), NETREQUEST_ERROR, false);
}

pub fn open_channel(uc: &mut Emu) {
    request(uc, uc.arg(2), uc.arg(3), NET_OPENCHANNEL_ERROR, false);
}

pub fn open_channel2(uc: &mut Emu) {
    request(uc, uc.arg(2), uc.arg(3), NET_OPENCHANNEL_ERROR, true);
}

pub fn cancel(uc: &mut Emu) {
    let id = uc.arg(0);
    let net = &mut uc.get_data_mut().rt.net;
    let n = net.len();
    net.retain(|r| r.id != id);
    let hit = net.len() != n;
    uc.ret(u32::from(hit));
}

pub fn send(uc: &mut Emu) {
    let (id, data) = (uc.arg(0), uc.arg(2));
    let ok = data != 0 && uc.get_data().rt.net.iter().any(|r| r.id == id);
    uc.ret(u32::from(ok));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::tests::{blank_machine, heard, note, words};
    use crate::machine::{call, new_trap, ApiFn};
    use crate::runtime::frame;

    fn back(uc: &mut Emu) {
        let (code, id) = (uc.arg(3), uc.arg(4));
        note(uc, format!("{code}/{id}"));
    }

    fn ask(uc: &mut Emu, f: ApiFn, url: u32, cb: u32) -> (u32, u32) {
        let (t, out) = (new_trap(uc, "联网", Some(f)), words(uc, &[0]));
        let r = call(uc, t, &[url, 1, cb, out]);
        (r, uc.r32(out))
    }

    #[test]
    fn failure_comes_later_and_can_be_cancelled() {
        let mut uc = blank_machine();
        let (url, cb) = (words(&mut uc, &[0x61]), new_trap(&mut uc, "回调", Some(back)));
        let (r, a) = ask(&mut uc, open_channel2, url, cb);
        let (_, b) = ask(&mut uc, open_channel2, url, cb);
        assert_eq!((r, a, b), (1, 1, 2));
        frame(&mut uc, &[]);
        assert!(heard(&mut uc).is_empty(), "不能当场就回");
        let stop = new_trap(&mut uc, "取消", Some(cancel));
        assert_eq!(call(&mut uc, stop, &[a]), 1);
        assert_eq!(call(&mut uc, stop, &[a]), 0, "已经没有这条连接了");
        for _ in 0..20 {
            frame(&mut uc, &[]);
        }
        assert_eq!(heard(&mut uc), [format!("{NET_OPENCHANNEL_ERROR}/{b}")]);
        assert!(uc.get_data().rt.net.is_empty());
    }

    #[test]
    fn six_at_a_time() {
        let mut uc = blank_machine();
        let (url, cb) = (words(&mut uc, &[0x61]), new_trap(&mut uc, "回调", Some(back)));
        let got: Vec<u32> = (0..8).map(|_| ask(&mut uc, open_channel, url, cb).0).collect();
        assert_eq!(got, [1, 1, 1, 1, 1, 1, 0, 0]);
        assert_eq!(ask(&mut uc, open_channel, 0, cb).0, 0);
    }
}
