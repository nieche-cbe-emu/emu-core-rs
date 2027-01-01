
use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use emucore::session::{Event, Session, Touch};

fn emit(tag: &[u8; 4], payload: &[u8], extra: &[u8]) -> std::io::Result<()> {
    let so = std::io::stdout();
    let mut o = so.lock();
    o.write_all(tag)?;
    o.write_all(extra)?;
    o.write_all(&(payload.len() as u32).to_le_bytes())?;
    o.write_all(payload)?;
    o.flush()
}

#[derive(Debug)]
enum Cmd {
    Keys(u32),
    Touch(i32, i32, Touch),
    Soft(String),
    Fps(u32),
    Input(Option<String>),
    Cheat(String),
    Pause(bool),
    Quit,
}

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let at = line.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = line[at..].trim_start();
    Some(rest.strip_prefix(':')?.trim_start())
}

fn unquote(v: &str) -> Option<String> {
    let mut it = v.strip_prefix('"')?.chars();
    let hex = |it: &mut std::str::Chars| -> Option<u32> {
        let h: String = it.by_ref().take(4).collect();
        u32::from_str_radix(&h, 16).ok()
    };
    let mut out = String::new();
    loop {
        match it.next()? {
            '"' => return Some(out),
            '\\' => match it.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'b' | 'f' => {}

                'u' => out.extend(char::from_u32(hex(&mut it)?)),
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
}

fn parse(line: &str) -> Option<Cmd> {
    if let Some(v) = field(line, "input") {
        return Some(Cmd::Input(unquote(v)));
    }
    if let Some(v) = field(line, "cheat") {
        return unquote(v).map(Cmd::Cheat);
    }
    if let Some(v) = field(line, "pause") {
        return Some(Cmd::Pause(v.starts_with("true")));
    }
    if let Some(v) = field(line, "quit") {
        if v.starts_with("true") {
            return Some(Cmd::Quit);
        }
    }
    if let Some(v) = field(line, "keys") {
        let n: String = v.chars().take_while(|c| c.is_ascii_digit()).collect();
        return n.parse().ok().map(Cmd::Keys);
    }
    if let Some(v) = field(line, "fps") {
        let n: String = v.chars().take_while(|c| c.is_ascii_digit()).collect();
        return n.parse().ok().map(Cmd::Fps);
    }
    if let Some(v) = field(line, "soft") {
        let s = v.trim_start_matches('"');
        let s = &s[..s.find('"').unwrap_or(s.len())];
        return Some(Cmd::Soft(s.to_string()));
    }
    if let Some(v) = field(line, "touch") {
        let inner = v.trim_start_matches('[');
        let inner = &inner[..inner.find(']')?];
        let mut it = inner.split(',');
        let x: i32 = it.next()?.trim().parse().ok()?;
        let y: i32 = it.next()?.trim().parse().ok()?;
        let st = it.next()?.trim().trim_matches('"');
        let t = match st {
            "up" => Touch::Up,
            "move" => Touch::Move,
            _ => Touch::Down,
        };
        return Some(Cmd::Touch(x, y, t));
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("用法: engine <module.cbe> [--fps 30] [--vclock]");
        std::process::exit(2);
    }
    let fps0: u64 = args
        .iter()
        .position(|a| a == "--fps")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(30);

    let mut sess = match Session::open(&args[1]) {
        Ok(s) => s,
        Err(e) => {
            let _ = emit(b"LOG0", format!("打不开模块：{e}").as_bytes(), &[]);
            std::process::exit(1);
        }
    };
    let vclock = args.iter().any(|a| a == "--vclock");
    if !vclock {
        sess.use_wall_clock();
    }
    sess.boot();
    let _ = emit(
        b"LOG0",
        format!("{} 已引导，screens={}", sess.name(), sess.screens()).as_bytes(),
        &[],
    );

    let (tx, rx) = mpsc::channel::<Cmd>();

    std::thread::spawn(move || {
        let si = std::io::stdin();
        for line in si.lock().lines() {
            let Ok(line) = line else { break };
            if let Some(cmd) = parse(&line) {
                let quit = matches!(cmd, Cmd::Quit);
                if tx.send(cmd).is_err() || quit {
                    return;
                }
            }
        }
        let _ = tx.send(Cmd::Quit);
    });

    let mut fps = fps0.clamp(1, 240);
    let mut running = true;
    let mut paused = false;
    let mut next = Instant::now();
    while running {

        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                Cmd::Quit => running = false,
                Cmd::Fps(v) => fps = v.clamp(1, 240) as u64,
                Cmd::Keys(m) => sess.set_keys(m),
                Cmd::Touch(x, y, t) => sess.set_touch(x, y, t),
                Cmd::Soft(s) => sess.soft_key(&s, true),
                Cmd::Input(t) => {
                    sess.input_reply(t.as_deref());
                }
                Cmd::Cheat(c) => {
                    if emit(b"CHT0", sess.cheat_cmd(&c).as_bytes(), &[]).is_err() {
                        running = false;
                    }
                }
                Cmd::Pause(on) => paused = on,
            }
        }
        if !running {
            break;
        }
        if paused {
            std::thread::sleep(Duration::from_millis(10));
            next = Instant::now();
            continue;
        }
        let px = if vclock {
            let t = sess.frame_no as f64 / fps as f64;
            sess.step_at(t)
        } else {
            sess.step()
        };
        let (w, h) = sess.size();
        let no = sess.frame_no;
        let mut bye = false;
        for e in sess.take_events() {
            let r = match &e {
                Event::Audio(_) => emit(b"AUD0", e.to_json().as_bytes(), &[]),
                Event::Log(t) => emit(b"LOG0", t.as_bytes(), &[]),
                Event::Input { .. } => emit(b"INP0", e.to_json().as_bytes(), &[]),
                Event::Exit => {
                    bye = true;
                    emit(b"EXT0", b"module", &[])
                }
            };
            if r.is_err() {
                return;
            }
        }
        let mut extra = Vec::with_capacity(8);
        extra.extend_from_slice(&(no as u32).to_le_bytes());
        extra.extend_from_slice(&(w as u16).to_le_bytes());
        extra.extend_from_slice(&(h as u16).to_le_bytes());
        if emit(b"FRM0", &px, &extra).is_err() {
            return;
        }
        if bye {
            break;
        }
        let dt = Duration::from_secs_f64(1.0 / fps as f64);

        next += dt;
        let now = Instant::now();
        match next.checked_duration_since(now) {
            Some(rest) => std::thread::sleep(rest),
            None if now - next > dt * 2 => next = now,
            None => {}
        }
    }

    sess.stop();
}
