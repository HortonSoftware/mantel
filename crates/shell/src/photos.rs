//! Pictures of a panel with the page of a mail in it, with the real browser and a stand-in for Core, on a desktop that nobody sees.
//! They start a browser, so they do not run unasked:
//!
//! `cargo test -p smooth-shell -- --ignored --exact photos::pages_in_the_panel --nocapture`
//!
//! `MANTEL_WEB_OUT` names the folder for the pictures.
use crate::ext::{Client, Told};
use crate::overlay::{Overlay, Panel, Shown, Slot};
use crate::paper::{Pages, Stage};
use crate::state::{State, What};
use crate::surface::Place;
use crate::views::topic;
use crate::win;
use mantel_protocol::names::{MODULES, MODULE_MANIFEST};
use mantel_protocol::pipe::{Listener, PipeName};
use mantel_protocol::{json, Call, Connection, Handler, Hello, Hub, Outcome, Reply, Role, Server, Value};
use smooth_compose::{Bitmap, Gfx};
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Config, Theme};
use smooth_core::ext::at;
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Speed, Style};
use smooth_platform::util::{hwnd, Monitor, SystemLook};
use smooth_platform::webview::{Web, NOBODY};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PART: &str = "MANTEL_WEB_PART";

/// True on the hidden desktop. Called from elsewhere, it runs the test there in a process of its own, in a job that takes the browser with
/// it, and is false once that went well.
fn hidden(test: &str) -> bool {
    if std::env::var(PART).is_ok_and(|p| p == test) {
        // SAFETY: once, for the thread of the test, as the bar does it. The queue lives until the process ends.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let q = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA });
            std::mem::forget(q.unwrap());
            windows::Win32::System::Ole::OleInitialize(None).unwrap();
        }
        return true;
    }
    // SAFETY: every structure lives through its call, and the handles until the process ends.
    unsafe {
        let name = format!("mantel-photo-{}-{test}", std::process::id());
        let desktop = CreateDesktopW(&HSTRING::from(&name), None, None, Default::default(), GENERIC_ALL.0, None).unwrap();
        let job = CreateJobObjectW(None, None).unwrap();
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32).unwrap();
        let mut desk: Vec<u16> = format!("winsta0\\{name}\0").encode_utf16().collect();
        let mut line: Vec<u16> = format!("\"{}\" --exact photos::{test} --ignored --nocapture\0", std::env::current_exe().unwrap().display()).encode_utf16().collect();
        use windows::Win32::System::Console::*;
        let out = |h| {
            let h = GetStdHandle(h).unwrap();
            let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT);
            h
        };
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desk.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdOutput: out(STD_OUTPUT_HANDLE),
            hStdError: out(STD_ERROR_HANDLE),
            ..Default::default()
        };
        let mut p = PROCESS_INFORMATION::default();
        std::env::set_var(PART, test);
        let made = CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, CREATE_SUSPENDED | CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS, None, None, &start, &mut p);
        std::env::remove_var(PART);
        made.unwrap();
        AssignProcessToJobObject(job, p.hProcess).unwrap();
        ResumeThread(p.hThread);
        let ended = WaitForSingleObject(p.hProcess, 300_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(p.hProcess, &mut code);
        let left = || {
            let mut a = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            QueryInformationJobObject(Some(job), JobObjectBasicAccountingInformation, (&raw mut a).cast(), size_of_val(&a) as u32, None).unwrap();
            a.ActiveProcesses
        };
        let t = Instant::now();
        while left() > 0 && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let stayed = left();
        let _ = TerminateJobObject(job, 1);
        let _ = CloseDesktop(desktop);
        std::thread::sleep(Duration::from_millis(100));
        let _ = std::fs::remove_dir_all(scratch(p.dwProcessId));
        assert!(ended == WAIT_OBJECT_0 && code == 0, "{test} failed over there");
        assert_eq!(stayed, 0, "processes that did not end by themselves");
    }
    false
}
fn scratch(process: u32) -> PathBuf {
    std::env::temp_dir().join(format!("mantel-photo-{process}"))
}

// ---------------------------------------------------------------- pictures

/// Not packed, so it needs no library. Three bytes for each dot.
fn png(w: u32, h: u32, rgb: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let crc = |b: &[u8]| !b.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
    let mut raw = vec![];
    for y in 0..h {
        raw.push(0);
        (0..w).for_each(|x| raw.extend(rgb(x, y)));
    }
    let mut z = vec![0x78, 1];
    for (i, c) in raw.chunks(65_535).enumerate() {
        z.push((i + 1 == raw.len().div_ceil(65_535)) as u8);
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(c);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), v| ((a + *v as u32) % 65_521, (b + (a + *v as u32) % 65_521) % 65_521));
    z.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let size = [w.to_be_bytes().as_slice(), &h.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    for (kind, data) in [(b"IHDR", size), (b"IDAT", z), (b"IEND", vec![])] {
        out.extend((data.len() as u32).to_be_bytes());
        let body = [kind.as_slice(), &data].concat();
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    out
}
fn base64(b: &[u8]) -> String {
    const ALL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = c.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - c.len()));
        (0..4).for_each(|i| out.push(if i > c.len() { '=' } else { ALL[(n >> (18 - 6 * i) & 63) as usize] as char }));
    }
    out
}

/// A harbour in the evening, or in other colours.
fn scene(w: u32, h: u32, sky: [f32; 3], sea: [f32; 3]) -> Vec<u8> {
    png(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        let wave = 0.62 + 0.03 * (u * 9.0).sin() + 0.015 * (u * 23.0).cos();
        let sun = ((u - 0.72) * w as f32).hypot((v - 0.36) * h as f32) < h as f32 * 0.13;
        let c = if v > wave {
            sea.map(|c| c * (1.25 - v * 0.5))
        } else if sun {
            [255.0, 236.0, 190.0]
        } else {
            sky.map(|c| c + (255.0 - c) * v * 0.7)
        };
        c.map(|c| c.clamp(0.0, 255.0) as u8)
    })
}

struct Shot {
    w: i32,
    h: i32,
    px: Vec<u8>,
    scale: f32,
}
impl Shot {
    fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let i = ((y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) * 4) as usize;
        [self.px[i + 2], self.px[i + 1], self.px[i]]
    }
    /// Is anything else than one colour in there?
    fn has_ink(&self, r: Rect) -> bool {
        let r = r.scale(self.scale);
        let first = self.at(r.x as i32 + 1, r.y as i32 + 1);
        let all = (r.y as i32..r.bottom() as i32).flat_map(|y| (r.x as i32..r.right() as i32).map(move |x| (x, y)));
        all.filter(|(x, y)| self.at(*x, *y).iter().zip(first).any(|(a, b)| a.abs_diff(b) > 60)).count() > 12
    }
    /// This part of it, with these places outlined.
    fn save(&self, name: &str, r: Rect, marks: &[Rect]) {
        let dir = std::env::var_os("MANTEL_WEB_OUT").map_or_else(|| std::env::temp_dir().join("mantel-web-out"), PathBuf::from);
        std::fs::create_dir_all(&dir).unwrap();
        let r = r.scale(self.scale);
        let marks: Vec<_> = marks.iter().map(|m| m.scale(self.scale)).map(|m| (m.x.round() as i32, m.y.round() as i32, m.right().round() as i32, m.bottom().round() as i32)).collect();
        let dots = png(r.w as u32, r.h as u32, |x, y| {
            let (x, y) = (r.x as i32 + x as i32, r.y as i32 + y as i32);
            let edge = |m: &(i32, i32, i32, i32)| x >= m.0 && x <= m.2 && y >= m.1 && y <= m.3 && (x == m.0 || x == m.2 || y == m.1 || y == m.3);
            if marks.iter().any(edge) {
                [255, 0, 80]
            } else {
                self.at(x, y)
            }
        });
        std::fs::write(dir.join(format!("{name}.png")), dots).unwrap();
    }
}

// ---------------------------------------------------------------- mails, all made up

const NEWS: &str = r##"<!doctype html><html><head><meta name="color-scheme" content="light dark"><style>@media(prefers-color-scheme:dark){body,table{background:#000!important}}</style></head>
<body style="margin:0;background:#eef1f4"><table width="100%" cellpadding="0" cellspacing="0" bgcolor="#eef1f4"><tr><td align="center" style="padding:20px 0">
<table width="600" cellpadding="0" cellspacing="0" bgcolor="#ffffff" style="width:600px">
<tr><td style="padding:22px 32px;font:bold 20px Georgia;color:#17384d">Harbour News</td><td align="right" style="padding:22px 32px;font:13px Arial"><a href="https://harbour.example/online" style="color:#5b7486">Read online</a></td></tr>
<tr><td colspan="2"><a href="https://harbour.example/ferry"><img src="cid:head" width="600" height="240" alt="The harbour" style="display:block"></a></td></tr>
<tr><td colspan="2" style="padding:28px 32px 8px;font:16px/25px Arial;color:#2b3a44"><h1 style="margin:0 0 12px;font:bold 28px/34px Georgia;color:#17384d">The new ferry runs from Monday</h1>
It leaves every half hour from 7:00 AM and takes bicycles. Here is <a href="https://harbour.example/where?to=stand" style="color:#0a6ebd">where to stand on the pier</a>, and what is different for people who come by car.</td></tr>
<tr><td colspan="2" align="center" style="padding:20px 32px 30px"><a href="https://harbour.example/plan" style="display:inline-block;background:#0a6ebd;color:#ffffff;padding:14px 34px;border-radius:6px;text-decoration:none;font:bold 16px Arial">See the timetable</a></td></tr>
<tr><td colspan="2" style="padding:0 20px 26px"><table width="100%" cellpadding="0" cellspacing="0"><tr>
<td width="50%" valign="top" style="padding:0 12px;font:14px/21px Arial;color:#2b3a44"><img src="cid:left" width="256" height="130" alt="" style="display:block;border-radius:6px"><h3 style="margin:14px 0 4px;font:bold 17px Georgia;color:#17384d">Tide tables</h3>High water is at 4:00 PM on Saturday.<br><a href="https://harbour.example/tides" style="color:#0a6ebd">All of December</a></td>
<td width="50%" valign="top" style="padding:0 12px;font:14px/21px Arial;color:#2b3a44"><img src="cid:right" width="256" height="130" alt="" style="display:block;border-radius:6px"><h3 style="margin:14px 0 4px;font:bold 17px Georgia;color:#17384d">Lamps on the pier</h3>Two new ones, and the old ones are for sale.<br><a href="https://lamps.example/old" style="color:#0a6ebd">Have a look</a></td></tr></table></td></tr>
<tr><td colspan="2" align="center" style="padding:20px 32px;background:#17384d;font:12px/20px Arial;color:#b9c9d4">You get this because you signed up at the harbour.<br><a href="https://harbour.example/stop" style="color:#ffffff">Unsubscribe</a> &nbsp; <a href="https://harbour.example/set" style="color:#ffffff">Settings</a></td></tr>
</table></td></tr></table></body></html>"##;

/// Everything a newsletter has of pictures, all on the web, so none of them comes: a logo, a large one, two beside each other, small ones
/// that lead somewhere, one for space and one that counts who reads.
const OFF: &str = r##"<!doctype html><html><body style="margin:0;background:#eef1f4"><table width="100%" cellpadding="0" cellspacing="0" bgcolor="#eef1f4"><tr><td align="center" style="padding:20px 0">
<table width="600" cellpadding="0" cellspacing="0" bgcolor="#ffffff" style="width:600px">
<tr><td style="padding:22px 32px"><a href="https://harbour.example/"><img src="https://pics.example/logo.png" width="140" height="36" alt="Harbour News"></a></td></tr>
<tr><td><a href="https://harbour.example/ferry"><img src="https://pics.example/head.png" width="600" height="240" style="display:block"></a></td></tr>
<tr><td><img src="https://pics.example/space.gif" width="600" height="12" style="display:block"></td></tr>
<tr><td style="padding:16px 32px;font:16px/25px Arial;color:#2b3a44">It leaves every half hour from 7:00 AM and takes bicycles. <a href="https://harbour.example/where" style="color:#0a6ebd">Where to stand</a>.</td></tr>
<tr><td style="padding:0 20px 26px"><table width="100%" cellpadding="0" cellspacing="0"><tr>
<td width="50%" style="padding:0 12px;font:14px/21px Arial"><img src="https://pics.example/a.png" width="256" height="130" alt="A lamp on the pier, seen from the water in the evening"><br>Lamps</td>
<td width="50%" style="padding:0 12px;font:14px/21px Arial"><img src="https://pics.example/b.png" width="256" height="130" alt=""><br>Ropes</td></tr></table></td></tr>
<tr><td align="center" style="padding:20px 32px;background:#17384d"><a href="https://harbour.example/1"><img src="https://pics.example/1.png" width="28" height="28" alt="Photos"></a> <a href="https://harbour.example/2"><img src="https://pics.example/2.png" width="28" height="28" alt=""></a><br>
<a href="https://harbour.example/stop" style="color:#ffffff;font:12px Arial">Unsubscribe</a><img src="https://pics.example/count.gif" width="1" height="1"></td></tr>
</table></td></tr></table></body></html>"##;

/// Text without any room around it, as from a machine.
const BARE: &str = r##"<!doctype html><html><body style="margin:0"><b>Hello Kim,</b><br>your berth on the north side is ready. High water is at 4:00 PM, so please be there before that and bring the papers with you.<br><br>Harbour office<br><a href="https://harbour.example/">harbour.example</a></body></html>"##;

fn wide() -> String {
    let row = |i: usize| {
        (0..10).map(|c| format!("<td style=\"width:120px;padding:6px;border:1px solid #ccc\">{}</td>", if c == 9 { format!("Total {i}") } else { format!("Row {i}, {c}") })).collect::<String>()
    };
    format!(
        "<!doctype html><html><body><div style=\"height:12px;background:#d02020\"></div><table cellspacing=\"0\" style=\"width:1200px;table-layout:fixed;font:13px Arial\">{}</table></body></html>",
        (0..14).map(|i| format!("<tr>{}</tr>", row(i))).collect::<String>()
    )
}

const RECEIPT: &str = r##"<!doctype html><html><body style="margin:0;background:#ffffff"><div style="max-width:480px;margin:0 auto;padding:28px 24px;font:15px/22px 'Helvetica Neue',Arial;color:#222">
<div style="font-size:13px;color:#777">Corner Bakery</div><div style="font:bold 34px Arial;margin:4px 0 2px">$18.40</div><div style="color:#777">Paid on December 28 at 9:12 AM</div>
<table width="100%" cellpadding="0" cellspacing="0" style="margin:24px 0;border-top:1px solid #e4e4e4;font:15px Arial">
<tr><td style="padding:12px 0;border-bottom:1px solid #eee">2 &times; Rye bread</td><td align="right" style="border-bottom:1px solid #eee">$11.00</td></tr>
<tr><td style="padding:12px 0;border-bottom:1px solid #eee">1 &times; Apple cake</td><td align="right" style="border-bottom:1px solid #eee">$4.90</td></tr>
<tr><td style="padding:12px 0;border-bottom:1px solid #eee">1 &times; Coffee</td><td align="right" style="border-bottom:1px solid #eee">$2.50</td></tr>
<tr><td style="padding:14px 0;font-weight:bold">Total</td><td align="right" style="font-weight:bold">$18.40</td></tr></table>
<a href="https://bakery.example/receipt" style="color:#a3541a">Download the receipt</a> or <a href="https://bakery.example/help" style="color:#a3541a">ask about it</a>.</div></body></html>"##;

fn long() -> String {
    let mut s = String::from(
        r##"<!doctype html><html><body style="margin:0;padding:24px 28px;font:16px/25px Georgia;color:#222;background:#fff"><h1 style="font:bold 26px Georgia">Minutes of the harbour meeting</h1>"##,
    );
    for i in 1..=60 {
        s += &format!("<h2 style=\"font:bold 18px Georgia;margin:26px 0 6px\">{i}. Point of the evening</h2><p style=\"margin:0\">The boats go out at four and come back with the tide. Whoever has a berth on the north side moves it before Friday, and the <a href=\"https://harbour.example/point/{i}\">notes on point {i}</a> say how. Nobody was against it.</p>");
    }
    s + "<p style=\"margin:30px 0 0;padding:16px;background:#f3efe6\">That was the last line of the minutes.</p></body></html>"
}
fn plain(colour: &str) -> String {
    format!("<!doctype html><html><body style=\"margin:0;background:{colour}\"><div style=\"height:900px\"></div></body></html>")
}

fn page(id: &str) -> Option<String> {
    match id {
        "news" => Some(NEWS.into()),
        "receipt" => Some(RECEIPT.into()),
        "long" => Some(long()),
        "off" => Some(OFF.into()),
        "bare" => Some(BARE.into()),
        "wide" => Some(wide()),
        "red" | "green" | "blue" => Some(plain(match id {
            "red" => "#d02020",
            "green" => "#20a040",
            _ => "#2040d0",
        })),
        _ => None,
    }
}

/// As much of Core and of the module for mails as the bar can tell from the real ones.
struct Mails {
    hub: Hub,
    /// How long the red one takes.
    slow: Duration,
    /// Painted once, for each is asked for in pieces.
    pictures: [Vec<u8>; 3],
}
impl Handler for Mails {
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, "unknown_topic", "There is no such topic here.");
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        let (id, from) = (call.input["id"].as_str().unwrap_or_default().to_string(), call.input["from"].as_u64().unwrap_or(0) as usize);
        let answer = match (call.command.as_str(), call.input["part"].as_str()) {
            (MODULE_MANIFEST, _) => Outcome::ok(json!({
                "id": "demo", "name": "Google", "version": "1.0.0", "protocol": { "major": 1, "minor": 3 }, "program": "demo.exe", "data_version": 1,
                "commands": [{ "name": "read_page", "about": "Reads." }], "events": [{ "name": "items", "about": "Shows." }]
            })),
            ("read_page", None) => match page(&id) {
                // In pieces, as a long one would come.
                Some(html) => {
                    let end = (from + 1500).min(html.len());
                    let mut v = json!({ "html": html[from..end] });
                    if end < html.len() {
                        v["next"] = json!(end);
                    }
                    if id == "red" {
                        let slow = self.slow;
                        return drop(std::thread::spawn(move || {
                            std::thread::sleep(slow);
                            reply.finish(Outcome::ok(v));
                        }));
                    }
                    Outcome::ok(v)
                }
                None => Outcome::failed("not_there", "There is no page."),
            },
            ("read_page", Some(part)) => {
                let bytes = match part {
                    "cid:head" => &self.pictures[0],
                    "cid:left" => &self.pictures[1],
                    _ => &self.pictures[2],
                };
                let end = (from + 300_000).min(bytes.len());
                let mut v = json!({ "type": "image/png", "data": base64(&bytes[from..end]) });
                if end < bytes.len() {
                    v["next"] = json!(end);
                }
                Outcome::ok(v)
            }
            _ => Outcome::ok(Value::Null),
        };
        reply.finish(answer);
    }
}

/// The panel as the module for Google sends it, with these mails of one conversation, of which one is unfolded.
fn panel(title: &str, all: &[(&str, &str)], open: &str) -> Value {
    let sign = |label: &str, glyph: &str| json!({ "part": "button", "label": label, "icon": { "glyph": glyph }, "action": { "command": "x", "input": { "a": label } } });
    let mut parts = vec![sign("Archive", "archive"), sign("Mark unread", "mail"), sign("Open in Gmail", "open")];
    for (id, from) in all {
        let mut row = json!({ "part": "row", "id": format!("letter-{id}"), "title": from, "detail": "post@harbour.example", "aside": "4:00 PM" });
        if all.len() > 1 {
            row["action"] = json!({ "command": "unfold", "input": { "id": id } });
        }
        parts.push(row);
        if *id == open {
            parts.push(json!({ "part": "prose", "text": "The words of this mail.", "page": { "command": "read_page", "input": { "id": id } } }));
            parts.push(json!({ "part": "prose", "text": "And the rest of them." }));
        }
    }
    let mail = json!({ "part": "section", "id": "mail-1", "title": title, "main": true, "back": { "command": "close_letter" }, "parts": parts });
    let day = json!({ "part": "section", "id": "day", "title": "Today", "parts": [
        { "part": "row", "id": "e1", "title": "Harbour walk", "detail": "4:00 PM to 5:00 PM", "icon": { "glyph": "calendar" } },
        { "part": "row", "id": "e2", "title": "Dinner", "detail": "7:30 PM to 9:00 PM", "icon": { "glyph": "calendar" } }
    ] });
    json!({ "panel": { "item": "panel", "title": "Google", "parts": [mail, day] } })
}

// ---------------------------------------------------------------- the bar without what reaches the computer

/// One screen with its panel, turned as `App` does it. The whole `App` would look at the installed bar, at sound and at what is copied.
struct Desk {
    gfx: Rc<Gfx>,
    core: Arc<Mails>,
    _server: Server,
    modules: Client,
    told: Receiver<Told>,
    pages: Pages,
    screen: Overlay,
    st: State,
    shown: Shown,
    dirty: u64,
    host: isize,
}
const MOTION: Motion = Motion { style: Style::Calm, speed: Speed::Normal, reduced: true };
impl Desk {
    fn new(dark: bool, scale: f32) -> Desk {
        static NO: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let no = NO.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if no == 0 {
            win::register().unwrap();
        }
        let host = win::host().unwrap();
        let name = PipeName::for_test(&format!("bar-photo-{no}"));
        let core = Arc::new(Mails {
            hub: Hub::new(),
            slow: Duration::from_millis(900),
            pictures: [
                scene(1200, 480, [70.0, 130.0, 180.0], [20.0, 70.0, 100.0]),
                scene(512, 260, [230.0, 140.0, 90.0], [120.0, 60.0, 70.0]),
                scene(512, 260, [40.0, 50.0, 90.0], [15.0, 25.0, 45.0]),
            ],
        });
        core.hub.set(MODULES, json!({ "demo": { "state": "on", "name": "Google", "version": "1.0.0" } })).unwrap();
        core.hub.set("demo/items", json!({})).unwrap();
        let give = core.clone();
        let server = Server::start(Listener::bind(&name).unwrap(), Hello::new("test", "1", Role::Core), Arc::new(move |_, _| Ok(give.clone()))).unwrap();
        let (tx, told) = channel();
        let tx = Mutex::new(tx);
        let modules = Client::start(Some(name), move |t| {
            let _ = tx.lock().unwrap().send(t);
            win::nudge(host);
        });
        let gfx: Rc<Gfx> = Gfx::new().unwrap();
        let mut cfg = Config::default();
        cfg.look.theme = if dark { Theme::Dark } else { Theme::Light };
        let mut st = State::new(cfg, SystemLook { dark, transparency: false, animations: false, h24: false, language: "en", accent: None });
        st.pal = Palette::new(dark, Color::parse("#7aa2f7").unwrap(), st.cfg.look.tint);
        let px = |v: f32| (v * scale) as i32;
        let m = Monitor { id: 7, name: "test".into(), x: 0, y: 0, w: px(1280.0), h: px(800.0), scale, primary: true };
        let mut screen = Overlay::new(&gfx, &st, &m, false, false).unwrap();
        // Something behind it, or the picture has holes where the glass lets through.
        screen.restyle(&st, MOTION, true, None::<&Rc<Bitmap>>).unwrap();
        let web = Web::with(scratch(std::process::id()).join(format!("web{no}")), move || win::nudge(host), &format!("{NOBODY} --mute-audio"));
        Desk { gfx, core, _server: server, modules, told, pages: Pages::new(web), screen, st, shown: Shown::default(), dirty: topic::ALL, host }
    }
    fn items(&self, v: Value) {
        self.core.hub.set("demo/items", v).unwrap();
    }
    fn open(&mut self, yes: bool) {
        self.shown.panel = yes.then(|| Panel { what: What::Module(at("demo", "panel")), monitor: 7, from: rect(640.0, 740.0, 10.0, 40.0) });
        self.dirty |= topic::VIEW;
    }
    /// One turn: paint, ask for what is seen, sleep, hear.
    fn turn(&mut self) {
        for _ in 0..2 {
            if self.dirty == 0 {
                break;
            }
            let dirty = std::mem::take(&mut self.dirty);
            self.screen.refresh(&self.st, MOTION, &self.shown, dirty).unwrap();
            let page = self.screen.page();
            if self.pages.want(&mut self.st.paper, &self.modules, &self.gfx.compositor, page, MOTION.popover()) {
                self.dirty = topic::ALL;
            }
        }
        self.screen.tick(Instant::now());
        // SAFETY: a message on the stack, and a timer of our own window.
        unsafe {
            SetTimer(Some(hwnd(self.host)), 1, 10, None);
            let mut m = MSG::default();
            if GetMessageW(&mut m, None, 0, 0).0 > 0 {
                DispatchMessageW(&m);
            }
        }
        while win::next().is_some() {}
        while let Ok(t) = self.told.try_recv() {
            match t {
                Told::News(n) => {
                    self.st.ext.hear(n);
                    self.dirty = topic::ALL;
                }
                Told::Page(asking, picture, o) => {
                    if self.pages.hear(&mut self.st.paper, &self.modules, asking, picture, o) {
                        self.dirty = topic::ALL;
                    }
                }
                _ => {}
            }
        }
        if self.pages.turn(&mut self.st.paper, &self.modules, Duration::ZERO) {
            self.dirty = topic::ALL;
        }
    }
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Desk) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !done(self) {
            assert!(Instant::now() < end, "{what} did not happen: {:?}", self.st.paper.as_ref().map(|p| (&p.key, &p.stage)));
            self.turn();
        }
    }
    fn rest(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.turn();
        }
    }
    fn there(&self, id: &str) -> bool {
        self.st.paper.as_ref().is_some_and(|p| p.key.page.input["id"] == id && matches!(p.stage, Stage::There(_)))
    }
    fn mail(&mut self, title: &str, all: &[(&str, &str)], open: &str) {
        self.items(panel(title, all, open));
        self.open(true);
        self.until(open, |d| d.there(open));
        // Pictures come after the first look.
        self.rest(300);
        self.until("its pictures", |d| !d.pages.waits());
        self.rest(700);
    }
    fn scroll(&mut self, by: f32) {
        self.screen.with(&self.st, MOTION, Slot::Pop, |cx, s| {
            let what = s.what.clone();
            s.page.leaf(cx, &what, None, |_| by).unwrap()
        });
        self.rest(300);
    }
    /// The first of these links has the keyboard.
    fn focus(&mut self, label: &str) {
        self.screen.with(&self.st, MOTION, Slot::Pop, |cx, s| {
            let what = s.what.clone();
            let p = s.page.order().into_iter().find(|p| s.page.spot(*p).is_some_and(|s| s.label == label)).unwrap();
            s.page.focus(cx, &what, Some(p)).unwrap();
            s.page.hover(cx, Some(p)).unwrap();
        });
        self.rest(300);
    }
    fn glass(&self) -> Rect {
        self.screen.surface(Slot::Pop).unwrap().rect
    }
    /// Where the links are that can be seen, on the screen.
    fn links(&self) -> Vec<Rect> {
        let s = self.screen.surface(Slot::Pop).unwrap();
        let on = |p: &Place| s.page.in_view(*p) && s.page.spot(*p).is_some_and(|s| s.paper);
        s.page.order().into_iter().filter(on).filter_map(|p| s.page.place(p)).map(|r| r.offset(s.rect.x, s.rect.y)).collect()
    }
    fn shot(&self) -> Shot {
        let (w, h) = (self.screen.m.w, self.screen.m.h);
        let mut px = vec![0u8; (w * h * 4) as usize];
        // SAFETY: the bitmap is as large as the buffer, and everything made here is given back.
        unsafe {
            let screen = GetDC(None);
            let (dc, bm) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, w, h));
            let was = SelectObject(dc, bm.into());
            // 2: PW_RENDERFULLCONTENT.
            assert!(PrintWindow(hwnd(self.screen.show), dc, PRINT_WINDOW_FLAGS(2)).as_bool());
            let mut i = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            GetDIBits(dc, bm, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut i, DIB_RGB_COLORS);
            SelectObject(dc, was);
            let _ = (DeleteObject(bm.into()), DeleteDC(dc), ReleaseDC(None, screen));
        }
        Shot { w, h, px, scale: self.screen.scale }
    }
    /// The panel, and every link has to be on something that is painted.
    fn save(&self, name: &str) {
        let shot = self.shot();
        let links = self.links();
        shot.save(name, self.glass().inset(-12.0, -12.0), &[]);
        shot.save(&format!("{name}-links"), self.glass().inset(-12.0, -12.0), &links);
        let clip = self.glass();
        for l in links.iter().filter(|l| l.y > clip.y + 130.0 && l.bottom() < clip.bottom() - 40.0) {
            // A picture that did not come is a grey place.
            assert!(shot.has_ink(*l) || name.starts_with("off"), "{name}: nothing at {l:?}");
        }
    }
    fn end(mut self) {
        self.pages.end(&mut self.st.paper, &self.modules);
    }
}

#[test]
#[ignore = "starts a browser"]
fn pages_in_the_panel() {
    if !hidden("pages_in_the_panel") {
        return;
    }
    let two = [("news", "Harbour News"), ("late", "Ola")];
    for (dark, scale) in [(true, 1.0), (false, 1.0), (true, 1.5), (false, 1.5)] {
        let mut d = Desk::new(dark, scale);
        let name = |what: &str| format!("{what}-{}-{scale}", if dark { "dark" } else { "light" });
        // The red one takes a while.
        d.items(panel("The new ferry runs from Monday", &[("red", "Harbour News"), ("late", "Ola")], "red"));
        d.open(true);
        d.until("asking", |d| d.st.paper.is_some());
        d.rest(300);
        d.save(&name("loading"));
        d.mail("The new ferry runs from Monday", &two, "news");
        d.save(&name("news"));
        d.focus("See the timetable");
        d.save(&name("news-focus"));
        d.scroll(5000.0);
        d.focus("Unsubscribe");
        d.save(&name("news-end"));
        for (id, title) in [("off", "Without its pictures"), ("bare", "Your berth"), ("wide", "The numbers")] {
            d.mail(title, &[(id, "Harbour office")], id);
            d.save(&name(id));
            if id == "wide" {
                // It has moved down for the note above it, with all that is painted on it: the red line is at its top.
                let (shot, g) = (d.shot(), d.glass().scale(scale));
                let red = |y: i32| shot.at((g.x + 80.0 * scale) as i32, y) == [0xd0, 0x20, 0x20];
                assert!((g.y as i32..g.bottom() as i32).any(red), "its top is not to be seen");
            }
        }
        d.mail("Your receipt", &[("receipt", "Corner Bakery")], "receipt");
        d.save(&name("receipt"));
        d.mail("Minutes", &[("long", "Harbour office")], "long");
        d.scroll(3000.0);
        d.save(&name("long-middle"));
        d.scroll(20000.0);
        d.save(&name("long-end"));
        d.end();
    }
}

#[test]
#[ignore = "starts a browser"]
fn mails_opened_in_a_hurry_show_the_right_one() {
    if !hidden("mails_opened_in_a_hurry_show_the_right_one") {
        return;
    }
    let mut d = Desk::new(true, 1.0);
    let all = [("red", "Red"), ("green", "Green"), ("blue", "Blue")];
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 12);
    let (red, green, blue) = ([0xd0, 0x20, 0x20], [0x20, 0xa0, 0x40], [0x20, 0x40, 0xd0]);
    let seen = |d: &Desk| {
        let (s, g) = (d.shot(), d.screen.surface(Slot::Pop).map(|s| s.rect));
        let at = g.map(|g| s.at((g.x + 300.0) as i32, (g.y + 450.0) as i32));
        [red, green, blue].map(|c| at.is_some_and(|a| near(a, c)))
    };
    // The red one takes a while. Whatever is opened meanwhile, it is never on the screen.
    d.items(panel("Colours", &all, "red"));
    d.open(true);
    d.until("red being asked for", |d| d.st.paper.is_some());
    d.items(panel("Colours", &all, "green"));
    d.until("green", |d| d.there("green"));
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        d.turn();
        assert!(!seen(&d)[0]);
    }
    assert!(seen(&d)[1], "green is there");
    // Back and forth without waiting, with other items in between, and closed right after.
    for (i, id) in ["blue", "red", "green", "blue", "red", "blue"].into_iter().enumerate() {
        d.items(panel(&format!("Colours {i}"), &all, id));
        d.rest(40 * i as u64);
        d.open(i % 2 == 0);
        d.rest(20);
    }
    d.rest(1200);
    assert!(d.st.paper.is_none() || !d.there("red"), "closed");
    d.open(true);
    d.until("blue", |d| d.there("blue"));
    d.rest(300);
    assert_eq!(seen(&d), [false, false, true]);
    // Closed and opened again soon: the same page, not asked for again.
    let was = d.st.paper.as_ref().unwrap().visual.clone();
    d.open(false);
    d.rest(100);
    d.open(true);
    d.rest(500);
    assert!(d.st.paper.as_ref().unwrap().visual == was);
    assert_eq!(seen(&d), [false, false, true]);
    // One that the module does not have shows its text.
    d.items(panel("Colours", &[("gone", "Nobody")], "gone"));
    d.until("the text", |d| d.st.paper.as_ref().is_some_and(|p| p.stage == Stage::Failed));
    d.rest(300);
    assert_eq!(seen(&d), [false; 3]);
    d.save("failed-dark-1");
    d.end();
}
