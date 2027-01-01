
use emucore::machine::{Emu, Mach};
use emucore::session::{Session, Touch};
use emucore::{gfx, machine, runtime};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("用法: framecmp <file.cbe> [帧数]");
        return ExitCode::from(2);
    }
    let frames: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(300);
    let m = match cbelib::load(&args[1]) {
        Ok(m) => m,
        Err(e) => {
            println!("ERROR load {e}");
            return ExitCode::from(1);
        }
    };

    if std::env::var("SESSION").is_ok() {
        let mut ss = match Session::open(&args[1]) {
            Ok(s) => s,
            Err(e) => {
                println!("ERROR build {e}");
                return ExitCode::from(1);
            }
        };
        prepare(&mut ss.uc);

        if let Ok(c) = std::env::var("CLOCK") {
            let v: Vec<u64> = c.split(':').filter_map(|s| s.parse().ok()).collect();
            match v[..] {
                [s, up, seed] => ss.set_clock(s, up, seed as u32),
                _ => ss.use_wall_clock(),
            }
            let rt = &ss.uc.get_data().rt;
            eprintln!("CLOCK\t{}:{}:{}", rt.epoch + rt.tick / 1000, rt.tick, rt.rand_state);
        }
        ss.boot();
        return run(&mut Drive::Shell(Box::new(ss)), &m, frames);
    }
    let mut uc = match machine::build(&m) {
        Ok(u) => u,
        Err(e) => {
            println!("ERROR build {e}");
            return ExitCode::from(1);
        }
    };
    runtime::setup(&mut uc, &m);
    runtime::boot(&mut uc);
    prepare(&mut uc);
    runtime::app_start(&mut uc);
    run(&mut Drive::Raw(Box::new(uc)), &m, frames)
}

thread_local! {
    static HOT: std::cell::RefCell<std::collections::HashMap<u64, (u64, u32)>> = Default::default();
}

fn report_hot() {
    HOT.with_borrow(|h| {
        let mut v: Vec<_> = h.iter().map(|(&at, &(n, size))| (n * size as u64, n, size, at)).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        let all: u64 = v.iter().map(|x| x.0).sum();
        for (b, n, size, at) in v.iter().take(40) {
            eprintln!("HOT\t{at:#x}\t{size}\t{n}\t{:.1}%", *b as f64 * 100.0 / all.max(1) as f64);
        }
    });
}

enum Drive {
    Raw(Box<Emu<'static>>),
    Shell(Box<Session>),
}

impl Drive {
    fn uc(&mut self) -> &mut Emu<'static> {
        match self {
            Drive::Raw(u) => u,
            Drive::Shell(s) => &mut s.uc,
        }
    }
}

fn prepare(uc: &mut Emu) {

    uc.get_data_mut().log_calls = std::env::var("NOLOG").is_err();
    uc.get_data_mut().call_log_cap = 1 << 20;
    uc.get_data_mut().call_log.clear();

    if let Ok(path) = std::env::var("RODUMP") {
        let d = uc.get_data();
        let (ro, n, rw, rn) = (d.ro_base, d.ro_size, d.rw_base, d.rw_size);
        let mut out = format!("{ro:x} {n:x} {rw:x} {rn:x}\n").into_bytes();
        out.extend(uc.mem_read_as_vec(ro as u64, n as usize).unwrap_or_default());
        let _ = std::fs::write(path, out);
    }

    if std::env::var("HOT").is_ok() {
        let _ = uc.add_block_hook(0, u64::MAX, |_, at, size| {
            HOT.with_borrow_mut(|h| {
                let e = h.entry(at).or_insert((0u64, size));
                e.0 += 1;
            });
        });
    }

    if let Some((a, n)) = std::env::var("WATCH").ok().and_then(|s| {
        let (a, n) = s.split_once(':')?;
        Some((u64::from_str_radix(a, 16).ok()?, u64::from_str_radix(n, 16).ok()?))
    }) {
        let _ = uc.add_mem_hook(unicorn_engine::HookType::MEM_WRITE, a, a + n - 1, |uc, _, at, size, v| {
            let n = uc.get_data().call_log.len();
            eprintln!("WATCH #{n} pc={:#x} lr={:#x} [{at:#x}:{size}] = {v:#x}", uc.pc_read().unwrap_or(0), uc.lr());
            true
        });
    }
}

fn run(dr: &mut Drive, m: &cbelib::CbeModule, frames: usize) -> ExitCode {
    let uc = dr.uc();

    if let Ok(path) = std::env::var("MEMDUMP") {
        let (hb, hn) = {
            let d = uc.get_data();
            (d.heap.base, d.heap.used())
        };
        if let Ok(v) = uc.mem_read_as_vec(hb as u64, hn as usize) {
            let _ = std::fs::write(&path, v);
        }
        eprintln!("HEAP\t{hb:#x}\t{hn}");
    }
    if std::env::var("TRACE").as_deref() == Ok("-1") {
        for n in uc.get_data().call_log.iter() {
            eprintln!("{n}");
        }
    }

    if std::env::var("DIAG").is_ok() {
        let d = uc.get_data();
        eprintln!(
            "  cb0={:#x} 屏幕栈={} 待办={} 退出={:?}",
            d.rt.mod_cb0,
            d.rt.screens.count(),
            d.rt.pending.len(),
            d.exit_reason
        );
        let mut v: Vec<_> = d.rt.unimpl.iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        for ((tag, off), n) in v.iter().take(12) {
            let nm = emucore::vmspec::field(tag, *off)
                .map(|f| f.name)
                .unwrap_or("?");
            eprintln!("  未实现 {tag}+{off:#05x} {nm}  x{n}");
        }
        let mut t: Vec<_> = d.trap_hits.iter().collect();
        t.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        for (idx, n) in t.iter().take(8) {
            eprintln!("  热点 {}  x{n}", d.slots[**idx as usize].name);
        }
    }

    let mut rows: Vec<String> = Vec::with_capacity(frames);

    let (mut crashes, mut kinds) = (0u64, 0usize);
    for i in 0..frames {
        let uc = dr.uc();
        uc.get_data_mut().call_log.clear();
        let shell = std::env::var("SESSION").is_ok();
        let mut keys = None;
        let mut pen = Vec::new();

        if let Ok(ks) = std::env::var("KEYSCRIPT") {
            for it in ks.split(',') {
                if let Some((f, m)) = it.split_once(':') {
                    if f.parse::<usize>().ok() == Some(i) {
                        let m = u32::from_str_radix(m.trim_start_matches("0x"), 16).unwrap_or(0);
                        keys = Some(m);
                        runtime::release_all(uc);
                        if m != 0 {
                            runtime::press(uc, m);
                        }
                    }
                }
            }
        } else if i % 37 == 0 {
            keys = Some(1 << ((i / 37) % 12));
            runtime::press(uc, 1 << ((i / 37) % 12));
        } else if i % 37 == 4 {
            keys = Some(0);
            runtime::release_all(uc);
        }

        if let Ok(es) = std::env::var("EVENTS") {
            for it in es.split(',') {
                let p: Vec<&str> = it.split(':').collect();
                if p.len() == 3 && p[0].parse::<usize>().ok() == Some(i) {
                    let v = u32::from_str_radix(p[2].trim_start_matches("0x"), 16).unwrap_or(0);
                    pen.push((p[1].parse::<u32>().unwrap_or(0), v));
                }
            }
        }
        match dr {
            Drive::Shell(ss) if shell => {
                if let Some(k) = keys {
                    ss.set_keys(k);
                }
                for (e, v) in pen {
                    let st = match e {
                        3 => Touch::Down,
                        4 => Touch::Up,
                        5 => Touch::Move,
                        _ => continue,
                    };
                    ss.set_touch(v as u16 as i16 as i32, (v >> 16) as i32, st);
                }
                ss.step_at(i as f64 * 0.1);

                if ss.uc.get_data().rt.input.is_some() {
                    ss.input_reply(Some("12"));
                }
            }
            _ => runtime::frame(dr.uc(), &pen),
        }
        let uc = dr.uc();
        let faults = &uc.get_data().faults;
        let n: u64 = faults.iter().map(|f| f.1).sum();
        if n > crashes {
            if std::env::var("ENDDIAG").is_ok() {
                for f in &faults[kinds..] {
                    eprintln!("  崩溃 第 {i} 帧：{}", f.0);
                }
            }
            (crashes, kinds) = (n, faults.len());
        }

        if std::env::var("HEAPAT").ok().and_then(|v| v.parse::<usize>().ok()) == Some(i) {
            eprintln!("堆用途 {i} {:?}", uc.get_data().heap.by_tag());
        }

        if std::env::var("TRACE").ok().and_then(|v| v.parse::<usize>().ok()) == Some(i) || std::env::var("TRACEALL").is_ok() {
            if std::env::var("TRACEALL").is_ok() { eprintln!("== frame {i}"); }
            for n in uc.get_data().call_log.iter() {
                eprintln!("{n}");
            }
        }

        if let Ok(spec) = std::env::var("FBDUMP") {
            if let Some((f, path)) = spec.split_once(':') {
                if f.parse::<usize>().ok() == Some(i) {
                    let _ = std::fs::write(path, gfx::raw565(uc));
                }
            }
        }

        if let Ok(spec) = std::env::var("RWDUMP") {
            if let Some((f, path)) = spec.split_once(':') {
                if f.parse::<usize>().ok() == Some(i) {
                    let (b, n) = {
                        let d = uc.get_data();
                        (d.rw_base, d.rw_size)
                    };
                    if let Ok(v) = uc.mem_read_as_vec(b as u64, n as usize) {
                        let _ = std::fs::write(path, v);
                    }

                    let (hb, hn) = {
                        let d = uc.get_data();
                        (d.heap.base, d.heap.used())
                    };
                    if let Ok(v) = uc.mem_read_as_vec(hb as u64, hn as usize) {
                        let _ = std::fs::write(format!("{path}.heap"), v);
                    }

                    if let Ok(v) = uc.mem_read_as_vec(0x300f_0000, 0x10000) {
                        let _ = std::fs::write(format!("{path}.stack"), v);
                    }

                    let n = uc.get_data().data.used();
                    if let Ok(v) = uc.mem_read_as_vec(emucore::mem::layout::DATA_BASE as u64, n as usize) {
                        let _ = std::fs::write(format!("{path}.data"), v);
                    }
                    let names: Vec<String> = uc.get_data().slots.iter().map(|s| format!("{}\t{:?}\t{}", s.name, s.tag, runtime::implemented(s))).collect();
                    let _ = std::fs::write(format!("{path}.slots"), names.join("\n"));
                    eprintln!("HEAPN\t{hn}");
                }
            }
        }
        let fb = cbelib::crc32(&gfx::raw565(uc));
        let names: Vec<&str> = uc.get_data().call_log.iter().map(|s| s.as_str()).collect();
        let cl = cbelib::crc32(names.join("\n").as_bytes());
        rows.push(format!("{i} {fb:08x} {cl:08x} {}", names.len()));
    }
    report_hot();
    let uc = dr.uc();

    if std::env::var("STOP").is_ok() {
        let t = std::time::Instant::now();
        let before = uc.get_data().faults.clone();
        uc.get_data_mut().call_log.clear();
        runtime::app_stop(uc);
        if std::env::var("TRACEALL").is_ok() {
            eprintln!("== stop");
            for n in uc.get_data().call_log.iter() {
                eprintln!("{n}");
            }
        }
        let new = uc.get_data().faults.iter().find(|f| !before.contains(f)).map(|f| &f.0);
        eprintln!("STOP\t{}\t{new:?}", t.elapsed().as_millis());
    }

    if std::env::var("ENDDIAG").is_ok() {
        let (screens, sub, npend, exit) = {
            let d = uc.get_data();
            (d.rt.screens.stack.clone(), d.rt.screens.sub, d.rt.pending.len(), d.exit_reason.clone())
        };
        eprintln!("  屏幕栈 {} 个，子屏 {sub:#x}，待办 {npend}，退出 {exit:?}", screens.len());
        for emucore::screens::Screen { scr, param, flag, .. } in screens {
            let slots: Vec<String> = (0..8).map(|k| format!("{:#x}", uc.r32(scr + 4 * k))).collect();
            eprintln!("    屏幕 {scr:#x} param={param:#x} flag={flag} 槽 {}", slots.join(" "));
        }
        eprintln!("  定时器 {} 个", uc.get_data().rt.timers.len());
        let d = uc.get_data();
        eprintln!(
            "  堆 {} 字节 {} 块，空闲 {} 段，陷阱槽 {}，宿主区 {}，崩溃 {crashes} 次，宿主错误 {:?}",
            d.heap.used(),
            d.heap.live_blocks(),
            d.heap.free_blocks(),
            d.slots.len(),
            d.data.used(),
            d.host_errors
        );
    }

    for a in std::env::var("SLOTS").unwrap_or_default().split(',').filter_map(|a| u32::from_str_radix(a.trim_start_matches("0x"), 16).ok()) {
        let d = uc.get_data();
        let i = (a.wrapping_sub(emucore::mem::layout::TRAP_BASE) & !1) / 4;
        let s = d.slots.get(i as usize).map(|s| format!("{} {:?}+{:#x}", s.name, s.tag, s.off));
        eprintln!("SLOT\t{a:#x}\t{}", s.unwrap_or_default());
    }
    if std::env::var("UNIMPL").is_ok() {
        let d = uc.get_data();
        let mut v: Vec<_> = d.rt.unimpl.iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        for ((tag, off), n) in v.iter().take(40) {
            let nm = emucore::vmspec::field(tag, *off).map(|f| f.name.to_string()).unwrap_or(format!("{tag}{off}"));
            eprintln!("UNIMPL\t{nm}\t{n}");
        }
    }
    let (w, h) = (uc.get_data().rt.gfx.w, uc.get_data().rt.gfx.h);
    println!("# nieche-baseline 1");
    println!("module {}", m.name);
    println!("endian {}", m.endian.as_str());
    println!("screen {w} {h}");
    println!("input default-v1");
    println!("frames {frames}");
    println!("# idx fb call ncalls");
    for r in rows {
        println!("{r}");
    }
    ExitCode::SUCCESS
}
