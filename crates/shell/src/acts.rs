//! Doing what was asked for.
use crate::app::{Again, App, Tick};
use crate::jobs;
use crate::overlay::{grows_from, panel_owner, Slot};
use crate::state::*;
use crate::surface::{Poke, STEP};
use crate::views::topic;
use mantel_protocol::message::ItemRef;
use mantel_protocol::{json, names};
use smooth_core::edit::TextBox;
use smooth_core::ext::Ask;
use smooth_core::i18n::tr;
use smooth_core::notices::Entry;
use smooth_core::removal::Remove;
use smooth_core::stash::StashKind;
use smooth_core::store::{OwnEvent, Todo};
use smooth_core::{quickadd, Rect};
use smooth_platform::{apps, audio, clipboard, media, net, notify, power, taskbar, tray, util, wallpaper, wins};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;

/// Where an action was started.
#[derive(Clone, Copy)]
pub struct At {
    pub monitor: isize,
    pub slot: Slot,
    pub from: Rect,
    pub x: f32,
    pub y: f32,
}

/// What the settings ask Core for.
pub use smooth_core::ext::{core, set as setting};
/// No keys at all are an empty text, and `None` are those the module came with.
pub fn shortcut(module: &str, title: &str, id: &str, keys: Option<&str>) -> Ask {
    core(title, names::SHORTCUT_SET, json!({ "module": module, "shortcut": id, "keys": keys }))
}

impl App {
    pub fn show_desktop(&mut self) {
        self.close(false);
        if !taskbar::toggle_desktop() {
            self.say(tr("Show desktop"), tr("That did not work"));
        }
    }
    pub fn act(&mut self, a: Act, at: At) {
        // A menu is gone once something was chosen from it.
        if at.slot == Slot::Menu {
            self.close_menu();
        }
        // Whoever does something else has thought better of it.
        if self.st.hearing.take().is_some() {
            self.dirty |= topic::VIEW;
        }
        // Found; the next thing is about something else.
        if self.st.at.take().is_some() {
            self.dirty |= topic::VIEW;
        }
        // The month is there for one choice.
        if let Some(p) = self.st.picking.take_if(|_| !matches!(a, Act::Pick(_))) {
            self.keep_place(Again::Day(p.day));
            self.dirty |= topic::VIEW;
        }
        match self.st.for_both(a) {
            Act::None | Act::Slide(_) => {}
            Act::Open(What::Menu(m)) => {
                // A menu of the bar has nothing to do with the panel that is open next to it.
                if matches!(at.slot, Slot::Bar(i) if self.panel().is_some_and(|p| grows_from(&self.st, p) != Some(i))) {
                    self.close(false);
                }
                self.open_menu(What::Menu(m), at.monitor, at.x, at.y)
            }
            // It must not take the keyboard from whatever the screenshot is for.
            Act::Open(What::Shot) => self.open_soft(What::Shot, at.monitor, at.from),
            Act::Open(w) => {
                let from = matches!(w, What::Windows(_)).then_some(at.from);
                self.open(w, Some(at.monitor), from)
            }
            // A panel of a module opens above whatever leads to it; from inside another panel, in its place.
            Act::Toggle(w @ What::Module(_)) if !self.is_open(&w, at.monitor) => {
                let from = self.shown.panel.as_ref().filter(|p| !matches!(at.slot, Slot::Bar(_)) && p.monitor == at.monitor).map_or(at.from, |p| p.from);
                self.open(w, Some(at.monitor), Some(from))
            }
            Act::Toggle(w) => {
                if self.is_open(&w, at.monitor) && !self.soft {
                    self.close(true)
                } else {
                    let from = (self.st.cfg.bar.floating_panels && panel_owner(&w).is_some() || matches!(w, What::Widget(smooth_core::config::Island::Apps))).then_some(at.from);
                    self.open(w, Some(at.monitor), from)
                }
            }
            Act::Close => self.close(true),

            Act::App(id) => self.app(&id, at.monitor),
            Act::Windows(id) => self.open(What::Windows(id), Some(at.monitor), Some(at.from)),
            Act::Launch(id) => self.launch(id, false),
            Act::Admin(id) => self.launch(id, true),
            Act::NewWindow(id) => self.launch(id, false),
            Act::Pin(id) => {
                let mut v = self.st.pins().to_vec();
                if !v.contains(&id) {
                    v.push(id);
                }
                self.set(|c| c.bar.pins = Some(v));
            }
            Act::Unpin(id) => {
                let mut v = self.st.pins().to_vec();
                v.retain(|p| *p != id);
                self.set(|c| c.bar.pins = Some(v));
            }
            Act::StartPin(id, on) => {
                let mut v = crate::views::start::pinned(&self.st);
                v.retain(|p| *p != id);
                if on {
                    v.push(id);
                }
                self.set(|c| c.bar.start_pins = Some(v));
            }
            Act::Uninstall(id) => {
                self.expect();
                self.close(false);
                if let Some(a) = self.st.app(&id).cloned() {
                    if matches!(a.remove, Remove::Package(_)) {
                        self.say(&tr("Uninstalling {}").replace("{}", &a.name), "");
                    }
                    jobs::uninstall(&self.link, a);
                }
            }
            Act::HideApp(id) => self.set(|c| c.bar.hidden_apps.push(id)),
            Act::ChooseIcon(id) => {
                self.close(false);
                jobs::choose_icon(&self.link, id);
            }
            Act::ResetIcon(id) => self.set(|c| {
                c.bar.icons.remove(&id);
            }),
            Act::CloseApp(id) => {
                for h in self.windows_of(&id, at.monitor) {
                    wins::close(h);
                }
            }
            Act::EndTask(id) => {
                let mut pids: Vec<u32> = self.st.wins.iter().filter(|w| self.st.owner.get(&w.hwnd) == Some(&id)).map(|w| w.pid).collect();
                pids.sort_unstable();
                pids.dedup();
                let failed = pids.into_iter().filter(|p| !wins::end_task(*p)).count();
                if failed > 0 {
                    self.say(tr("Windows did not allow it"), &self.st.app_name(&id));
                }
            }
            Act::EndProcess(pid) => {
                if !wins::end_task(pid) {
                    self.say(tr("Windows did not allow it"), "");
                }
            }
            Act::Window(h) => {
                self.close(false);
                wins::activate(h);
            }
            Act::ShowDesktop => self.show_desktop(),
            Act::CloseWindow(h) => {
                wins::close(h);
                self.st.wins.retain(|x| x.hwnd != h);
                self.st.switch.retain(|x| *x != h);
                self.switch_all.retain(|x| *x != h);
                self.st.selected = self.st.selected.min(self.st.switch.len().saturating_sub(1));
                self.dirty |= topic::ALL;
                // One that asks something first is still there.
                self.after(Tick::Windows, 200);
            }

            Act::Media(c) => {
                if c == media::Cmd::Toggle {
                    // Do not wait for the player to answer.
                    if let Some(t) = &mut self.st.track {
                        (t.position, t.at, t.playing) = (t.now(), Instant::now(), !t.playing);
                        self.dirty |= topic::MEDIA;
                    }
                }
                let _ = self.to.media.send(c);
            }
            Act::Timer(s) => self.timer(s, false),
            Act::Focus => self.timer(self.st.cfg.home.focus_minutes * 60, true),
            Act::TimerPause => {
                if let Some(t) = &mut self.st.timer {
                    match t.paused.take() {
                        Some(left) => t.ends = Instant::now() + left,
                        None => t.paused = Some(t.left()),
                    }
                }
                self.cancel(Tick::Second);
                self.dirty |= topic::TIMER;
            }
            Act::TimerStop => {
                self.st.timer = None;
                self.cancel(Tick::Second);
                self.dirty |= topic::TIMER;
            }

            Act::Ask(a) => {
                // It may open a window that wants the keyboard, and only who was clicked on can allow that.
                wins::let_forward();
                if self.panel() == Some(&What::Start) {
                    self.close(false);
                }
                if self.st.ext.destroys(&a) {
                    self.open_menu(What::Menu(Menu::Sure(a)), at.monitor, at.x, at.y);
                } else {
                    self.save_before(&a);
                    self.modules.ask(a, false);
                }
            }
            Act::Press(a) => {
                wins::let_forward();
                self.close(true);
                self.pressing = Some((a, at));
                self.after(Tick::Press, 120);
            }
            Act::Find(module, key) => {
                self.open(What::Settings(Page::Modules), Some(at.monitor), None);
                self.st.at = Some((module, key));
                self.reveal = true;
                self.dirty |= topic::VIEW;
            }
            Act::StartCore => self.core.start(),
            Act::EditSetting(module, key) => {
                self.set_field(None);
                let now = self.st.ext.installed().get(&module).and_then(|m| m.setting(&key)).map(|s| smooth_core::ext::value(s.1));
                self.st.drafts.insert(Field::Module, TextBox::new(&now.unwrap_or_default()));
                self.show_focus(None);
                (self.st.editing, self.st.hearing) = (Some((module, key)), None);
                self.set_field(Some(Field::Module));
                self.dirty |= topic::VIEW;
            }
            Act::Hear(module, id) => {
                self.set_field(None);
                self.st.hearing = Some(Hearing { module, id, unfit: false });
                self.dirty |= topic::VIEW;
            }
            Act::Sure(a) => {
                wins::let_forward();
                self.save_before(&a);
                self.modules.ask(a, true);
            }
            Act::Tab(t) => {
                self.set_field(None);
                self.st.tab = t;
                self.dirty |= topic::VIEW;
            }
            Act::Paste(id) => self.paste(id),
            Act::StashCopy(id) => self.copy_item(id),
            Act::Sort(s) => self.sort_clips(s),
            Act::Edit(p) => self.draw_on(p),
            Act::StashPin(id) => {
                if let Some(i) = self.st.stash.items.iter_mut().find(|i| i.id == id) {
                    i.pinned ^= true;
                }
                self.forget_pictures(vec![]);
            }
            Act::StashDelete(id) => {
                let gone = self.st.stash.remove(id);
                self.forget_pictures(gone);
            }
            Act::StashClear => {
                let gone = self.st.stash.clear();
                self.forget_pictures(gone);
            }
            Act::TodoDone(i) => {
                if let Some(t) = self.st.todos.get_mut(i) {
                    t.done ^= true;
                }
                self.todos_changed();
            }
            Act::TodoDelete(i) => {
                if i < self.st.todos.len() {
                    self.st.todos.remove(i);
                }
                self.todos_changed();
            }
            Act::Agent(id) => {
                self.st.cards.retain(|c| c.to != To::Thread(id.clone()));
                if let Some(link) = smooth_platform::agents::root().and_then(|r| smooth_platform::agents::link(&r, &id)) {
                    self.act(Act::Url(link), at);
                }
            }
            Act::NoteOpen(id) => {
                let note = self.st.notes.iter().find(|n| n.id == id).cloned();
                // Nothing opens, so it is not dealt with either.
                if note.as_ref().is_some_and(|n| !self.st.note_leads(n)) {
                    return self.unfold(Entry::Windows(id), at);
                }
                self.dismiss(id);
                match note {
                    Some(notify::Note { link: Some(l), .. }) => self.act(Act::Url(l), at),
                    Some(n) if !n.aumid.is_empty() => self.show(&self.st.sender(&n)),
                    _ => {}
                }
            }
            Act::NoteDismiss(id) => self.dismiss(id),
            Act::Card(no, p) => {
                if let Some(c) = self.st.card(no).cloned() {
                    self.pressed(&c, p, at);
                }
            }
            Act::NotesClear => {
                self.to.notes(notify::Cmd::Clear);
                self.st.notes.clear();
                let ours: Vec<_> = self.st.history.iter().filter_map(|e| if let Entry::Module { at, .. } = e { Some(at.clone()) } else { None }).collect();
                self.st.gather();
                for at in ours {
                    self.dismiss_notice(&at);
                }
                self.st.cards.clear();
                self.dirty |= topic::NOTES;
            }
            // It stays in the list: only the module knows whether that settles it.
            Act::Notice(to, ask) => {
                let first = ask.as_ref().and_then(|a| self.st.asks_first(&to, a));
                self.st.drop_card(&to);
                if let Some(f) = first {
                    self.st.tab = Tab::Notes;
                    // One that opened by itself has no keyboard yet.
                    if self.panel() != Some(&What::Home) || self.soft {
                        self.act(Act::Open(What::Home), at);
                    }
                    self.set_field(Some(f));
                    self.reveal = true;
                    self.dirty |= topic::VIEW;
                    return;
                }
                let twin = self.st.twin(&to).and_then(|id| self.st.notes.iter().find(|n| n.id == id)).cloned();
                match (ask, twin) {
                    (Some(a), _) => self.act(Act::Ask(a), at),
                    (None, Some(notify::Note { link: Some(l), .. })) => self.act(Act::Url(l), at),
                    (None, Some(n)) if self.st.note_leads(&n) => self.show(&self.st.sender(&n)),
                    _ => self.unfold(Entry::Module { at: to, twin: None }, at),
                }
            }
            Act::NoticeDismiss(to) => self.dismiss_notice(&to),
            Act::Lead(to, lead, settles) => {
                self.st.drop_card(&to);
                self.dirty |= topic::NOTES;
                if let Lead::App(id) = &lead {
                    if self.st.owner.values().any(|o| o == id) {
                        self.show(id);
                        return self.led(&to, settles, true);
                    }
                    self.starts(id);
                }
                self.expect();
                self.close(false);
                let link = self.link.clone();
                util::thread("open", move || {
                    let done = match &lead {
                        Lead::App(id) => apps::launch(id, false),
                        Lead::Link(l) => util::open(l),
                    };
                    link.send(jobs::Msg::Led(to, settles, done));
                });
            }
            Act::Unfold(e) => {
                if self.st.is_whole(&e) {
                    self.st.whole = None;
                    self.dirty |= topic::VIEW | topic::NOTES;
                } else {
                    self.unfold(e, at);
                }
            }
            Act::CopyCode => {
                if let Some(c) = self.st.code.clone() {
                    if self.copy(&c.digits) {
                        self.st.code = Some(Code { copied: true, until: Instant::now() + Duration::from_millis(1800), ..c });
                        self.dirty |= topic::PILL;
                    }
                }
            }

            Act::Day(d) => {
                (self.st.day, self.st.further) = (d, 0);
                self.dirty |= topic::VIEW;
                self.look_days();
            }
            Act::Month => self.set(|c| c.home.month ^= true),
            Act::Further(n) => {
                self.st.further = n;
                self.dirty |= topic::VIEW;
            }
            Act::EventDelete(i) => {
                if i < self.st.own.len() {
                    self.st.own.remove(i);
                }
                self.events_changed();
            }
            Act::Field(f) => self.set_field(Some(f)),
            Act::Submit(f) => self.submit(f),
            Act::Write(f) => {
                self.by_keys = self.focus.is_some();
                self.show_focus(None);
                self.st.write(f);
                self.set_field(Some(f));
                self.reveal = true;
            }
            Act::Pick(p) => {
                if let (None, Some(was)) = (p, self.st.picking) {
                    self.keep_place(Again::Day(was.day));
                }
                self.st.picking = p;
                self.reveal |= p.is_some();
                self.dirty |= topic::VIEW;
            }
            Act::Result(i) => {
                if let Some(h) = self.st.results.get(i).cloned() {
                    self.act(h.act, at);
                }
            }

            Act::Session(s) => {
                self.close(false);
                self.save();
                match s {
                    Session::Lock => util::session::lock(),
                    Session::Sleep => util::session::sleep(),
                    Session::SignOut => util::session::sign_out(),
                    Session::Restart => util::session::restart(),
                    Session::ShutDown => util::session::shut_down(),
                }
            }

            Act::Wifi(on) => {
                self.st.net.wifi = Some(on);
                let _ = self.to.net.send(net::Cmd::WifiPower(on));
                if on {
                    self.after(Tick::Rescan, 0);
                }
                self.dirty |= topic::NET;
            }
            Act::RefreshWifi => self.after(Tick::Rescan, 0),
            Act::Bluetooth(on) => {
                self.st.net.bluetooth = Some(on);
                let _ = self.to.net.send(net::Cmd::BluetoothPower(on));
                self.dirty |= topic::NET;
            }
            Act::Connect(ssid, ask) => {
                if ask {
                    self.st.drafts.insert(Field::WifiPassword, TextBox::default());
                    self.st.wifi_ask = Some(ssid);
                    self.set_field(Some(Field::WifiPassword));
                    self.dirty |= topic::VIEW;
                } else {
                    self.st.wifi_ask = None;
                    let _ = self.to.net.send(net::Cmd::Connect(ssid, None));
                }
            }
            Act::Disconnect => {
                let _ = self.to.net.send(net::Cmd::Disconnect);
            }
            Act::Output(id) => {
                self.st.sound.device.clone_from(&id);
                let _ = self.to.audio.send(audio::Cmd::Device(id));
                self.dirty |= topic::SOUND;
            }
            Act::Mixer => {
                self.st.mixer ^= true;
                let _ = self.to.audio.send(audio::Cmd::Watch(self.st.mixer));
                self.dirty |= topic::SOUND;
            }
            Act::Mute => {
                self.st.sound.muted ^= true;
                let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                self.dirty |= topic::SOUND;
            }
            Act::MuteApp(exe, on) => {
                for s in self.st.sound.sessions.iter_mut().filter(|s| s.exe == exe) {
                    s.muted = on;
                }
                let _ = self.to.audio.send(audio::Cmd::SessionMute(exe, on));
                self.dirty |= topic::SOUND;
            }
            Act::Mode(m) => {
                self.st.mode = Some(m);
                let _ = self.to.power.send(power::Pick::Mode(m));
                self.dirty |= topic::POWER;
            }
            Act::Plan(id) => {
                self.st.plans.iter_mut().for_each(|p| p.active = p.id == id);
                let _ = self.to.power.send(power::Pick::Plan(id));
                self.dirty |= topic::POWER;
            }

            Act::Tray(i) => {
                let again = self.tray_click.take().is_some_and(|(k, t)| k == i && t.elapsed() < tray::double_click_time());
                if !again {
                    self.tray_click = Some((i, Instant::now()));
                    self.later(Tick::TrayClick, tray::double_click_time().as_millis() as u64);
                }
                self.tray_icon(i, at, if again { tray::Click::Double } else { tray::Click::Left });
            }
            Act::TrayMenu(i) => self.tray_icon(i, at, tray::Click::Right),

            Act::Wallpaper(p) => util::thread("set wallpaper", move || {
                wallpaper::set(&p);
            }),
            Act::ScreenDay(d) => {
                self.st.screen_day = d.clamp(-59, 0);
                self.dirty |= topic::VIEW | topic::SCREEN;
            }
            Act::Url(u) => {
                self.expect();
                self.close(false);
                let shot = u.starts_with("ms-screenclip:");
                util::thread("open", move || {
                    if shot {
                        // Our own panel should not be in the picture.
                        std::thread::sleep(Duration::from_millis(350));
                    }
                    util::open(&u);
                });
            }
            Act::Reveal(p) => {
                self.expect();
                self.close(false);
                util::thread("open", move || util::reveal(&p));
            }
            Act::Copy(t) => {
                if self.copy(&t) {
                    self.close(true);
                    self.say(tr("Copied"), &t);
                }
            }
            Act::Town(t) => {
                self.st.drafts.insert(Field::Town, TextBox::default());
                self.set_field(None);
                self.set(|c| c.weather.town = Some(t));
            }
            Act::Set(f) => self.set(|c| f(c)),
            Act::Autostart(on) => {
                if let Err(e) = crate::install::set_autostart(on) {
                    self.say(tr("That did not work"), &e.message());
                }
                self.st.autostart = crate::install::autostart();
                self.dirty |= topic::VIEW;
            }
            Act::Claude(to) => {
                let done = if to == Claude::Code { crate::install::claude_setup() } else { crate::install::claude_undo() };
                match &done {
                    Ok(()) if to == Claude::Code => self.say("Claude Code", tr("Connected. The limits appear after its next answer.")),
                    Ok(()) => {}
                    Err(e) => self.say(tr("That did not work"), e),
                }
                if done.is_ok() || to == Claude::Off {
                    self.set(|c| c.ai.claude = to != Claude::Off);
                }
                self.after(Tick::Limits, 0);
                self.st.claude_ready = crate::install::claude_ready();
                self.dirty |= topic::VIEW | topic::LIMITS;
            }
            Act::ColorPicker => {
                self.close(false);
                crate::pick::colour(&self.link);
            }
            Act::CheckNow => self.check(true),
            Act::Update => self.update(),
            Act::Quit => self.quit(),
            Act::RestartExplorer => util::thread("explorer", || {
                let mut pids: Vec<u32> = taskbar::explorer_bars().into_iter().map(wins::pid).collect();
                pids.dedup();
                for p in pids {
                    wins::end(p);
                }
                // Windows usually starts it again by itself.
                std::thread::sleep(Duration::from_secs(3));
                if taskbar::explorer_bars().is_empty() {
                    util::run("explorer.exe", "", false);
                }
            }),
        }
    }

    fn windows_of(&self, id: &str, monitor: isize) -> Vec<isize> {
        self.st.windows_on(id, monitor).iter().map(|w| w.hwnd).collect()
    }
    /// A click on an app: start it, bring it forward, put it away, or go to its next window.
    fn app(&mut self, id: &str, monitor: isize) {
        let w = self.windows_of(id, monitor);
        let front = w.iter().position(|h| *h == self.st.active);
        let away = front.is_some_and(|i| self.st.wins.iter().any(|x| x.hwnd == w[i] && x.minimized));
        let Some(first) = w.first().copied() else {
            return self.launch(id.to_string(), false);
        };
        match front.filter(|_| !away) {
            Some(i) if w.len() == 1 => {
                self.close(false);
                self.poke(id, Poke::Dip);
                wins::minimize(w[i]);
            }
            Some(_) => {
                self.close(false);
                self.poke(id, Poke::Hop(STEP));
                // The one at the very back comes next, so clicking again goes through all of them.
                wins::activate(*w.last().unwrap());
            }
            None => {
                self.close(false);
                self.poke(id, Poke::Hop(STEP));
                wins::activate(first);
            }
        }
    }
    /// A click on something an app said: bring it forward. Unlike a click on its icon, this never puts it away.
    fn show(&mut self, id: &str) {
        // On whatever screen it is.
        let all: Vec<isize> = self.st.wins.iter().filter(|w| self.st.owner.get(&w.hwnd).is_some_and(|o| o == id)).map(|w| w.hwnd).collect();
        let Some(w) = smooth_core::tasks::to_show(&all, self.st.active) else {
            return self.launch(id.to_string(), false);
        };
        self.close(false);
        self.poke(id, Poke::Hop(STEP));
        wins::activate(w);
    }
    fn launch(&mut self, id: String, admin: bool) {
        if let Some(module) = id.strip_prefix(smooth_core::ext::APP) {
            let Some(ask) = self.st.ext.opens(module) else {
                // It is off, or there is no Core. The settings have the switch and say what is wrong.
                let at = self.keyboard();
                return self.act(Act::Find(module.into(), None), at);
            };
            wins::let_forward();
            self.expect();
            self.close(false);
            self.starts(&id);
            return self.modules.ask(ask, false);
        }
        self.expect();
        self.close(false);
        self.starts(&id);
        util::thread("launch", move || {
            apps::launch(&id, admin);
        });
    }
    fn timer(&mut self, secs: i64, focus: bool) {
        self.st.timer = Some(Timer { total: secs, ends: Instant::now() + Duration::from_secs(secs.max(1) as u64), paused: None, focus });
        self.cancel(Tick::Second);
        self.dirty |= topic::TIMER;
        if self.panel() == Some(&What::Start) {
            self.close(true);
        }
    }
    /// It says all that it has to say in the list, which opens for that.
    fn unfold(&mut self, e: Entry, at: At) {
        if self.panel() != Some(&What::Home) || self.soft {
            self.act(Act::Open(What::Home), at);
        }
        self.st.tab = Tab::Notes;
        self.st.whole = Some(e);
        self.reveal = true;
        self.dirty |= topic::VIEW | topic::NOTES;
    }
    /// Where a notice leads was opened, or was not. Only then it is dealt with, as after a tap on the phone.
    pub fn led(&mut self, at: &ItemRef, settles: Option<Version>, done: bool) {
        if !done {
            self.say(tr("That did not work"), "");
        } else if settles.is_some_and(|v| self.st.settles(at, &v)) {
            self.dismiss_notice(at);
        }
    }
    fn dismiss_notice(&mut self, at: &ItemRef) {
        // What Windows has of it would only take its place.
        if let Some(id) = self.st.twin(at) {
            self.dismiss(id);
        }
        // The keyboard goes with it, or it would type into nothing.
        let here = self.st.notice(at).and_then(|n| self.st.answering(at, n)).map(|a| a.0);
        if here.is_some() && self.st.field == here {
            self.set_field(None);
        }
        if let Some((ask, time)) = self.st.dismiss_notice(at) {
            self.modules.dismiss(at.clone(), time, &ask);
        }
        self.dirty |= topic::NOTES;
    }
    /// Something was clicked on this card. What it says may have changed since, but this is what was clicked.
    pub fn pressed(&mut self, c: &Card, p: Tap, at: At) {
        if self.st.take_card(c.no).is_none() {
            return;
        }
        match self.st.pressed(c, p) {
            Some(a) => self.act(a, at),
            // A balloon of a program is in no list, but the program is there.
            None if p == Tap::Open && c.to == To::Sender && !c.note.aumid.is_empty() => self.show(&self.st.sender(&c.note)),
            None => {}
        }
    }
    fn dismiss(&mut self, id: u32) {
        self.to.notes(notify::Cmd::Remove(id));
        self.st.notes.retain(|n| n.id != id);
        self.st.gather();
        self.dirty |= topic::NOTES;
    }
    fn tray_icon(&mut self, i: usize, at: At, c: tray::Click) {
        // Keyboard users can have their pointer on an entirely different monitor.
        if let (Some(t), Some(screen)) = (self.st.tray.get(i).cloned(), self.screen(at.monitor)) {
            let point = |x: f32, y: f32| (screen.m.x + (x * screen.scale).round() as i32, screen.m.y + (y * screen.scale).round() as i32);
            let (x, y) = point(at.x, at.y);
            let ((left, top), (right, bottom)) = (point(at.from.x, at.from.y), point(at.from.right(), at.from.bottom()));
            // Some programs open their menu with the left button too.
            if c == tray::Click::Right || self.shown.panel.is_none() {
                self.begin_tray_menu(screen.input, t.hwnd, tray::owner_pid(&t));
            }
            tray::click(&t, c, x, y, RECT { left, top, right, bottom });
        }
    }
    pub fn copy(&self, t: &str) -> bool {
        // Automatic checks leave the user's clipboard alone.
        if self.run.hands_off {
            return true;
        }
        clipboard::write(self.link_host(), &clipboard::Clip::Text(t.into()))
    }
    fn todos_changed(&mut self) {
        self.unsaved.todos = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::LISTS;
    }
    fn events_changed(&mut self) {
        self.unsaved.own = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::AGENDA;
    }

    /// Enter in a field, or the button next to it.
    pub fn submit(&mut self, f: Field) {
        let text = self.st.draft(f).trim().to_string();
        let clear = |a: &mut App| {
            a.st.drafts.insert(f, TextBox::default());
            a.dirty |= topic::EDIT;
        };
        match f {
            Field::Search | Field::Filter | Field::Clips | Field::Settings => {}
            // Where the other events are, if there is such a place.
            Field::Agenda if self.st.adds_to_module() => {
                if let Some(a) = self.st.send_event() {
                    self.modules.ask(a, false);
                    self.dirty |= topic::EDIT;
                }
            }
            Field::Todo | Field::Agenda => {
                let today = self.st.today();
                // On another day's page a day has to be named only to mean a different one.
                let page = if f == Field::Agenda { self.st.day } else { today };
                let Some(e) = quickadd::parse(&text, today, page) else { return };
                let day = e.day;
                match (f, e.minutes) {
                    (Field::Todo, None) => {
                        self.st.todos.push(Todo { text: e.title, done: false, day });
                        self.todos_changed();
                    }
                    (_, m) => {
                        self.st.own.push(OwnEvent { title: e.title, start: day.at(m.unwrap_or(0)) });
                        self.events_changed();
                        if f == Field::Todo {
                            (self.st.day, self.st.further) = (day, 0);
                            self.look_days();
                        }
                    }
                }
                clear(self);
            }
            Field::Timer => {
                if let Some(s) = quickadd::duration(&text) {
                    clear(self);
                    self.set_field(None);
                    self.timer(s, false);
                }
            }
            Field::WifiPassword => {
                if let Some(ssid) = self.st.wifi_ask.take() {
                    let _ = self.to.net.send(net::Cmd::Connect(ssid, Some(self.st.draft(f).to_string())));
                }
                clear(self);
                self.set_field(None);
                self.dirty |= topic::VIEW;
            }
            Field::Town => {
                if let Some(t) = self.st.towns.first().cloned() {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| c.weather.town = Some(t));
                }
            }
            Field::Calendar => {
                let url = text.replacen("webcal://", "https://", 1);
                if url.starts_with("http://") {
                    self.say(tr("Only addresses that start with https:// work"), "");
                } else if url.starts_with("https://") {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| {
                        if !c.feeds.calendars.contains(&url) {
                            c.feeds.calendars.push(url)
                        }
                    });
                }
            }
            Field::Limits => {
                // Explorer copies paths in quotes.
                let from = text.trim().trim_matches('"').to_string();
                if from.starts_with("http://") {
                    self.say(tr("Only addresses that start with https:// work"), "");
                } else if from.starts_with("https://") || std::path::Path::new(&from).is_file() {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| {
                        if !c.ai.sources.contains(&from) {
                            c.ai.sources.push(from)
                        }
                    });
                } else if !from.is_empty() {
                    self.say(tr("There is no such file"), &from);
                }
            }
            Field::Typed(_) => {
                if let Some(a) = self.st.send_typed(f) {
                    self.modules.ask(a, false);
                    self.dirty |= topic::EDIT;
                }
            }
            Field::Part(_) if self.st.written(f).is_some_and(|w| w.was.is_some()) => {
                self.save_title(f);
                // Until it is saved, or once more if that fails, it stays open.
                if self.st.sent.get(&f).is_none() {
                    self.leave_title(f);
                }
            }
            Field::Part(_) => {
                if let Some(a) = self.st.send_typed(f) {
                    self.modules.ask(a, false);
                    self.dirty |= topic::EDIT;
                }
            }
            Field::Name | Field::Font | Field::Github | Field::Module => self.set_field(None),
        }
    }
    fn save_title(&mut self, f: Field) {
        if let Some(a) = self.st.written_anew(f) {
            self.modules.ask(a, false);
        }
        self.dirty |= topic::EDIT;
    }
    /// The box of a row stands beside its open title. That is saved before the row is done and has nothing to write in any more.
    fn save_before(&mut self, a: &Ask) {
        if self.st.ticks_open(a) {
            if let Some(s) = self.footing {
                self.keep_place(Again::Box(s.row()));
            }
            self.set_field(None);
        }
    }
    /// The title of a row is a title again. Whoever came by the keyboard goes on from there.
    pub fn leave_title(&mut self, f: Field) {
        if self.st.field == Some(f) {
            self.set_field(None);
        }
        if self.by_keys {
            self.again = Some(Again::Title(f));
        }
        self.dirty |= topic::EDIT;
    }
    /// What is about to change moves the places around, so the keyboard looks for its own afterwards.
    fn keep_place(&mut self, a: Again) {
        if self.focus.is_some() {
            self.again = Some(a);
        }
    }
    /// Fields that hold a setting take effect when they are left.
    pub fn commit_field(&mut self) {
        let Some(f) = self.st.field else { return };
        let t = self.st.draft(f).trim().to_string();
        match f {
            Field::Name => self.set(|c| c.general.name = t),
            Field::Font => self.set(|c| c.look.font = t),
            Field::Github => {
                // A pasted address of the profile is fine too.
                let name = t.trim_end_matches('/').rsplit(['/', '@']).next().unwrap_or("").to_string();
                self.set(|c| c.feeds.github = name)
            }
            Field::Module => {
                let Some((module, key)) = self.st.editing.take() else { return };
                self.dirty |= topic::VIEW;
                let Some((s, now, control)) = self.st.ext.installed().get(&module).and_then(|m| m.setting(&key)) else { return };
                // Core looks whether it fits, and what it says about it is shown.
                if t != smooth_core::ext::value(now).trim() {
                    let ask = setting(&module, &s.title, &key, smooth_core::ext::typed(control, &t));
                    self.modules.ask(ask, false);
                }
            }
            // Only a title: a line for something new waits for Enter.
            Field::Part(_) => self.save_title(f),
            _ => {}
        }
    }

    /// The colour under the pointer, and the click that takes it.
    pub fn picked(&mut self, p: Option<(smooth_core::color::Color, i32, i32, bool)>) {
        self.shown.picker = None;
        self.dirty |= topic::VIEW;
        let Some((c, x, y, taken)) = p else { return };
        let hex = c.hex();
        if taken {
            self.copy(&hex);
            self.keep(StashKind::Text(hex.clone()));
            self.say(tr("Copied"), &hex);
        } else {
            self.cursor_tip(hex, x, y);
        }
    }

    /// To-dos ticked off before today have done their duty.
    pub fn tidy(&mut self) {
        let today = self.st.today();
        self.st.todos.retain(|t| !(t.done && t.day < today));
        let old = self.st.now - 90 * 86400;
        self.st.own.retain(|e| e.start > old);
    }
}
