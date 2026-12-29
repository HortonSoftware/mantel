#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod acts;
mod app;
mod ask;
mod cards;
mod clips;
mod companion;
mod drop;
mod ext;
mod footing;
mod guard;
mod icons;
mod input;
mod install;
mod jobs;
mod layout;
mod overlay;
mod paper;
#[cfg(test)]
mod photos;
mod pick;
mod render;
mod search;
mod start;
mod state;
mod surface;
mod take;
mod ui;
mod uia;
mod versions;
mod views;
mod win;

use smooth_core::beside::{self, Stand};
use smooth_platform::util;
use std::time::{Duration, Instant};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::*;

const HELP: &str = "mantel [option]
  (nothing)     start, or open the settings of the running copy
  --try         start beside the Windows taskbar: nothing is hidden, no keys are taken
  --quit        end the running copy
  --restore     bring the Windows taskbar back
  --version";

/// How long to wait for Explorer where there is nothing else to do.
const PATIENCE: Duration = Duration::from_secs(2);

fn main() {
    guard::listen();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map_or("", |s| s.as_str());
    let first = arg(0);
    if matches!(first, "--render" | "--help" | "-h" | "/?" | "--version" | "--restore") {
        // A program without a console can still write to the one it was started from.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    // For `mantel-setup`, which says the rest itself.
    let end = |r: Result<(), String>| {
        if let Err(e) = r {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    smooth_core::i18n::set_language(util::system_look().language);
    match first {
        "" | "--try" => run(first == "--try"),
        "--render" => {
            if let Err(e) = render::run(&args[1..]) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        "--guard" => guard::detach(arg(1).parse().unwrap_or(0)),
        "--watch" => guard::watch(arg(1).parse().unwrap_or(0)),
        // What is hidden while Smooth runs, Smooth has hidden.
        "--restore" if win::smooth() => println!("{}", win::smooth_has_it()),
        "--restore" => guard::restore(),
        "--quit" => {
            if arg(1) == "whole" {
                guard::release();
            }
            // Come back only when it is gone, so that whatever follows can start a new one.
            if let Some(pid) = win::call(win::Call::Quit) {
                guard::ended(pid, Duration::from_secs(10));
            }
        }
        "--adopt" => end(install::adopt(std::path::Path::new(arg(1))).map(|said| said.iter().for_each(|s| println!("{s}")))),
        "--forget" => {
            // What it goes by is in the folder that may be deleted now.
            smooth_platform::banners::restore();
            end(install::forget(arg(1) == "all"))
        }
        "--mantel-statusline" => install::claude_line(),
        "--version" => println!("{} {}", smooth_core::APP, env!("CARGO_PKG_VERSION")),
        "--help" | "-h" | "/?" => println!("{HELP}"),
        other => {
            eprintln!("unknown option: {other}\n{HELP}");
            std::process::exit(2);
        }
    }
}

fn run(trial: bool) {
    // Before anything else: even giving back a taskbar that an earlier copy left hidden would be in its way.
    if beside::stand(win::smooth(), trial) == Stand::Refuse {
        install::say(win::smooth_has_it());
        std::process::exit(1);
    }
    // Out of our own folder. Data that is named from here has to be found from there as well, also by whoever we start.
    if let Some(home) = std::env::var_os("MANTEL_HOME").and_then(|h| std::path::absolute(h).ok()) {
        std::env::set_var("MANTEL_HOME", home);
    }
    let _ = std::env::set_current_dir(util::neutral());
    let since = Instant::now();
    while !guard::alone() {
        // One that is about to end no longer answers. Then this one takes its place.
        if win::call(win::Call::Show).is_some() || since.elapsed() > Duration::from_secs(5) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let var = |k: &str| std::env::var(k).ok();
    let screens = var("MANTEL_SCREEN").map_or(0, |s| s.split(',').filter_map(|n| n.trim().parse::<u32>().ok()).filter(|n| *n < 32).fold(0, |bits, n| bits | 1 << n));
    let how = app::Run { trial, hands_off: var("MANTEL_TEST").is_some(), screens };
    if !trial {
        // A copy that did not end properly may have left the taskbar hidden.
        guard::give_back(PATIENCE);
        guard::start();
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let text = format!("{} {}\n{p}\n{}\n", smooth_core::APP, env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        let _ = std::fs::write(util::data_dir().join("crash.txt"), text);
        before(p);
    }));
    // What was handed over is still written, and Windows gets its taskbar back. A trial copy has hidden nothing.
    let give_back = || {
        smooth_core::store::finish_writing();
        if !trial {
            guard::give_back(PATIENCE);
        }
    };
    match std::panic::catch_unwind(|| app::start(how)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            give_back();
            install::failed(&e);
            std::process::exit(1);
        }
        Err(_) => {
            give_back();
            std::process::exit(guard::PANIC as i32);
        }
    }
}
