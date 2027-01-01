//! Doing what was asked for.
use crate::app::{Again, App, Tick};
use crate::jobs;
use crate::overlay::{floats, grows_from, Slot};
use crate::state::*;
use crate::surface::{Poke, STEP};
use crate::views::topic;
use crate::win;
use mantel_protocol::message::ItemRef;
use mantel_protocol::{json, names};
use smooth_core::agents::Maker;
use smooth_core::config::{Island, Several, Tool, Tools};
use smooth_core::edit::TextBox;
use smooth_core::ext::Ask;
use smooth_core::i18n::tr;
use smooth_core::layout::Seat;
use smooth_core::notices::Entry;
use smooth_core::removal::Remove;
use smooth_core::start::{StartPins, Tile};
use smooth_core::stash::StashKind;
use smooth_core::store::{OwnEvent, Todo};
use smooth_core::toast::Click;
use smooth_core::{feeds, quickadd, rect, Rect};
use smooth_platform::{apps, audio, clipboard, desks, media, net, notify, power, stats, taskbar, tray, util, vault, wallpaper, wins};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;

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

/// Open an address, a file or a program, or what stands in for it. Takes a while, so call it on its own thread.
pub fn launch(tools: &Tools, target: &str) -> bool {
    vault::lend(target);
    // Only Explorer knows the names Windows has for its folders.
    let place = Some(target).filter(|t| t.starts_with("shell:") && tools.chosen(Tool::Files).is_some()).and_then(util::place);
    let at = place.as_deref().unwrap_or(target);
    if let Some((t, words)) = Tool::of(at, std::path::Path::new(at).is_dir()) {
        // One that is gone leaves the work to Windows again.
        if let Some(p) = tools.chosen(t).filter(|p| std::path::Path::new(p).is_file()) {
            return util::run(p, &words, false);
        }
    }
    util::open(target)
}
/// Say that something was not opened. Without the rights of an administrator it may only be that somebody has said no
/// when Windows asked.
pub fn tell(link: &jobs::Link, opened: bool, name: &str) {
    if !opened && wins::raised() {
        link.send(jobs::Msg::NotOpened(name.into()));
    }
}
/// A file without its folders. Of a link only where it leads: the rest may hold a password, as that of a meeting does.
pub fn named(what: &str) -> &str {
    match what.split_once(':') {
        Some((kind, rest)) if kind.len() > 1 && !kind.contains([' ', '\\']) => {
            let web = ["http", "https"].iter().any(|k| kind.eq_ignore_ascii_case(k));
            let host = rest.strip_prefix("//").filter(|_| web).and_then(|r| r.split(['/', '?', '#', '\\']).next()).and_then(|h| h.rsplit('@').next());
            host.filter(|h| !h.is_empty()).unwrap_or(kind)
        }
        _ => what.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(what),
    }
}

/// Whether an entry of a menu is done at once, without a window or a panel that would want the keyboard.
fn brings_nothing(a: &Act) -> bool {
    matches!(
        a,
        Act::None
            | Act::Pin(_)
            | Act::Unpin(_)
            | Act::StartPin(..)
            | Act::ResetIcon(_)
            | Act::HideApp(_)
            | Act::CloseApp(_)
            | Act::EndTask(..)
            | Act::EndProcess(_)
            | Act::EndProgram(_)
            | Act::Set(_)
            | Act::Hush(..)
            | Act::Only(_)
            | Act::RestartExplorer
            | Act::Keyboard(_)
    )
}

/// The window of an app that comes after the one in use: the one at the very back, so that clicking again goes through all of them.
/// The one in use can be at the back itself, when another window was put above it without getting the keyboard.
fn after(windows: &[isize], active: isize) -> isize {
    windows.iter().rev().copied().find(|h| *h != active).unwrap_or(active)
}

impl App {
    /// Switch something of the network on or off. Answers from before that do not count.
    fn switch(&mut self, c: net::Cmd) {
        self.switched += 1;
        let _ = self.to.net.send(c);
    }
    pub fn run_dialog(&mut self) {
        self.close(false);
        util::thread("run", || {
            taskbar::run_dialog();
        });
    }
    pub fn show_desktop(&mut self) {
        self.close(false);
        if !taskbar::toggle_desktop() {
            self.say(tr("Show desktop"), tr("That did not work"));
        }
    }
    /// Does something with the virtual desktops, or says that Windows did not take it.
    fn at_desks(&mut self, done: impl FnOnce() -> bool) {
        self.close(false);
        if !self.only_looks() && !self.run.hands_off && !done() {
            self.say(tr("Virtual desktops"), tr("That did not work"));
        }
    }
    /// So many desktops further, but not past the last or the first one.
    pub fn next_desk(&mut self, by: isize) {
        let now = self.st.desks.shown as isize;
        // Nobody may have said yet which ones there are.
        let last = self.st.desks.all.len().saturating_sub(1) as isize;
        let to = (now + by).clamp(0, last);
        if to != now {
            self.at_desks(|| desks::go(to - now));
        }
    }
    pub fn act(&mut self, a: Act, at: At) {
        // A menu is gone once something was chosen from it.
        let chosen = at.slot == Slot::Menu;
        if chosen {
            self.close_menu();
        }
        let done = chosen && brings_nothing(&a);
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
                let mut point = (at.x, at.y);
                // A menu of the bar has nothing to do with the panel that is open next to it.
                if let Slot::Bar(i) = at.slot {
                    if self.panel().is_some_and(|p| grows_from(&self.st, p) != Some(i)) {
                        let was = self.screen(at.monitor).and_then(|s| s.island(i));
                        // The keyboard goes back to the same window, only later.
                        let before = self.before;
                        self.close(false);
                        self.before = before;
                        if let Some((was, is)) = was.zip(self.screen(at.monitor).and_then(|s| s.resting_island(&self.st, i))) {
                            point = crate::layout::follow_island(self.st.cfg.bar.edge, point, was, is);
                        }
                    }
                }
                self.open_menu(What::Menu(m), at.monitor, point.0, point.1)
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
            Act::Toggle(What::Start) if self.st.cfg.search.windows_start => {
                self.close(false);
                taskbar::open_start();
            }
            Act::Toggle(w) => {
                if self.is_open(&w, at.monitor) && !self.soft {
                    self.close(true)
                } else {
                    let from = (floats(&self.st, &w) || matches!(w, What::Widget(smooth_core::config::Island::Apps))).then_some(at.from);
                    self.open(w, Some(at.monitor), from)
                }
            }
            Act::Close => self.close(true),
            // The menu has the keyboard at the moment.
            Act::Keyboard(id) => self.type_with(if self.before != 0 { self.before } else { wins::foreground() }, id),

            Act::App(id) if at.slot == Slot::Bar(Island::Apps) && self.st.cfg.bar.several == Several::Show && self.windows_of(&id, at.monitor).len() > 1 => {
                let w = What::Windows(id);
                // Those that pointing has brought stay with the first click.
                if self.is_open(&w, at.monitor) && !self.soft {
                    self.close(true)
                } else {
                    self.open(w, Some(at.monitor), Some(at.from))
                }
            }
            Act::App(id) => self.app(&id, at.monitor),
            Act::Seek(to) => {
                if let Some(t) = self.st.track.as_mut().filter(|t| t.can_seek) {
                    (t.position, t.at) = (to, Instant::now());
                    let _ = self.to.media.send(media::Cmd::Seek(to));
                    self.dirty |= topic::MEDIA;
                }
            }
            Act::Playing(id) => {
                let own: Vec<(isize, &str)> = self.st.wins.iter().filter(|w| self.st.owner.get(&w.hwnd) == Some(&id)).map(|w| (w.hwnd, w.title.as_str())).collect();
                let song = self.st.track.as_ref().map_or("", |t| &t.title);
                self.bring(&id, smooth_core::tasks::playing(song, &own, self.st.active));
            }
            Act::One(id, w) => self.turn_to(&self.st.icon_of(&id, w), &[w]),
            Act::Windows(id) => self.open(What::Windows(id), Some(at.monitor), Some(at.from)),
            Act::Launch(id) => self.launch(id, false),
            Act::Admin(id) => self.launch(id, true),
            Act::Jump(exe, args) => {
                self.expect();
                self.close(false);
                let link = self.link.clone();
                util::thread("launch", move || tell(&link, util::run(&exe, &args, false), named(&exe)));
            }
            Act::Document(id, file) => self.open_files(id, vec![file]),
            Act::NewWindow(id) => self.launch(id, false),
            Act::Pin(id) => {
                let mut v = self.st.pins().to_vec();
                if !v.contains(&id) {
                    v.push(id.clone());
                }
                let profile = self.st.profile(&id).cloned();
                self.set(|c| {
                    c.bar.pins = Some(v);
                    c.bar.hidden_apps.retain(|h| *h != id);
                    c.bar.profiles.extend(profile.map(|p| (id, p)));
                });
            }
            Act::Unpin(id) => {
                let mut v = self.st.pins().to_vec();
                v.retain(|p| *p != id);
                self.set(|c| c.bar.pins = Some(v));
            }
            Act::StartPin(id, on) => {
                self.arrange(|p| p.set_pin(&id, on));
            }
            Act::StartTile(Tile::App(id)) => self.launch(id, false),
            Act::StartTile(Tile::Folder(id)) => self.show_folder(Some(id)),
            Act::EditFolder(id) => {
                self.show_folder(Some(id));
                let Some(f) = self.st.start_folder() else { return };
                let mut name = TextBox::new(&f.name);
                name.select_all();
                self.st.drafts.insert(Field::FolderName, name);
                self.set_field(Some(Field::FolderName));
            }
            Act::TakePins => jobs::start_pins(&self.link),
            Act::AppFolder(name) => {
                if !self.st.open_folders.remove(&name) {
                    self.st.open_folders.insert(name);
                }
                self.dirty |= topic::VIEW;
            }
            Act::Letter(l) => self.go_to_letter(at.monitor, l, false),
            Act::Ungroup(id) => self.arrange(|p| p.ungroup(id)),
            Act::Group(app, with) => self.arrange(|p| {
                p.group(&Tile::App(app), &with, tr("New folder"));
            }),
            Act::MoveOut(id, app) => self.arrange(|p| {
                p.move_out(id, &app);
            }),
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
            Act::HideApp(id) => {
                let profile = self.st.profile(&id).cloned();
                self.set(|c| {
                    if !c.bar.hidden_apps.contains(&id) {
                        c.bar.hidden_apps.push(id.clone());
                    }
                    c.bar.profiles.extend(profile.map(|p| (id, p)));
                });
            }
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
            Act::EndTask(id, window) => {
                let pids = self.st.programs(&id, window);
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
            Act::EndProgram(p) => {
                if !stats::end(&p) {
                    self.say(tr("Windows did not allow it"), &self.st.app_name(&p.exe));
                }
                self.later(Tick::Stats, 200);
            }
            Act::Window(h) => self.pick_window(h),
            Act::ShowDesktop => self.show_desktop(),
            Act::Desktop(n) if n == self.st.desks.shown => self.at_desks(desks::task_view),
            Act::Desktop(n) => self.next_desk(n as isize - self.st.desks.shown as isize),
            Act::NewDesktop => self.at_desks(desks::add),
            Act::CloseDesktop => self.at_desks(desks::close),
            Act::TaskView => self.at_desks(desks::task_view),
            Act::EmptyRecycleBin => {
                self.expect();
                self.close(false);
                util::thread("empty bin", util::empty_recycle_bin);
            }
            Act::Hush(id, flash) => {
                let theirs: Vec<u64> = self.st.cards.iter().filter(|c| matches!(c.to, To::Sender | To::Flash) && self.st.sender(&c.note) == id).map(|c| c.no).collect();
                if !theirs.is_empty() {
                    self.st.cards.retain(|c| !theirs.contains(&c.no));
                    self.dirty |= topic::NOTES;
                }
                self.set(|c| {
                    let list = if flash { &mut c.alerts.no_flash } else { &mut c.alerts.muted };
                    if list.contains(&id) {
                        list.retain(|x| *x != id);
                    } else {
                        list.push(id);
                    }
                });
            }
            Act::Eject(n) => {
                if let Some(d) = self.st.drives.iter().find(|d| d.number == n && !self.st.ejecting.contains(&n)).cloned() {
                    self.st.ejecting.push(n);
                    self.dirty |= topic::POWER;
                    jobs::eject(&self.link, d);
                }
            }
            Act::CloseWindow(h) => self.close_window(h),

            Act::Media(c) => {
                if c == media::Cmd::Toggle {
                    // Do not wait for the player to answer.
                    if let Some(t) = &mut self.st.track {
                        (t.position, t.at, t.playing) = (t.now(), Instant::now(), !t.playing);
                        if let Some(k) = &mut self.st.keys {
                            k.hold = true;
                        }
                        self.dirty |= topic::MEDIA;
                    }
                }
                let _ = self.to.media.send(c);
            }
            Act::Timer(s) => self.timer(Timer::new(s, false)),
            Act::Focus => self.timer(Timer::new(self.st.cfg.home.focus_minutes * 60, true)),
            Act::Stopwatch => self.timer(Timer::up(Duration::ZERO)),
            Act::TimerPause => {
                if let Some(t) = &mut self.st.timer {
                    if t.paused.is_some() {
                        t.go_on();
                    } else {
                        t.paused = Some(t.left());
                    }
                }
                self.timer_changed();
            }
            Act::TimerStop => {
                self.st.timer = None;
                self.timer_changed();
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
            Act::Join(link) => {
                self.st.cards.retain(|c| !matches!(c.to, To::Event(_)));
                self.dirty |= topic::NOTES;
                self.act(Act::Url(link), at);
            }
            Act::Snooze(focus) => {
                self.st.cards.retain(|c| !matches!(c.to, To::Timer(_)));
                self.dirty |= topic::NOTES;
                audio::ring(false);
                self.timer(Timer::new(5 * 60, focus));
            }
            Act::Tab(t) => {
                self.set_field(None);
                self.st.tab = t;
                self.dirty |= topic::VIEW;
            }
            Act::Only(key) => {
                self.st.only = key;
                self.dirty |= topic::VIEW;
            }
            Act::Paste(id) => self.paste(id),
            Act::StashCopy(id) => self.copy_item(id),
            Act::Words(path) => {
                self.close(true);
                jobs::words(&self.link, path);
            }
            Act::Peek => self.peek(),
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
            Act::ClipsClear => {
                let gone = self.st.stash.clear_those(&self.st.clips);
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
                self.dirty |= topic::NOTES;
                let session = self.st.agents.iter().flatten().find(|a| a.id == id && a.by != Maker::T3);
                let shows = self.st.app_by(Maker::OpenCode).filter(|_| session.is_some_and(|a| a.by == Maker::OpenCode));
                if let Some(app) = shows {
                    self.act(Act::Url(smooth_platform::opencode::link(&app.name, &id)), at);
                } else if let Some(a) = session {
                    let (window, title) = (self.st.window(a).map(|w| w.hwnd), a.title.clone());
                    match window {
                        Some(h) => self.act(Act::Window(h), at),
                        None => self.say(tr("Its window was not found"), &title),
                    }
                } else if let Some(link) = smooth_platform::agents::root().and_then(|r| smooth_platform::agents::link(&r, &id)) {
                    self.act(Act::Url(link), at);
                }
            }
            Act::NoteOpen(id) => {
                let note = self.st.note(id).cloned();
                // Nothing opens, so it is not dealt with either.
                if note.as_ref().is_some_and(|n| !self.st.note_leads(n)) {
                    return self.unfold(Entry::Windows(id), at);
                }
                self.dismiss(id);
                if let Some(n) = note {
                    self.follow(n, at);
                }
            }
            Act::NoteDismiss(id) => self.dismiss(id),
            Act::Card(no, p) => {
                if let Some(c) = self.st.card(no).cloned() {
                    self.pressed(&c, p, at);
                }
            }
            Act::NotesDismiss(all) => {
                for e in all {
                    match e {
                        Entry::Windows(id) => self.dismiss(id),
                        Entry::Module { at, .. } => self.dismiss_notice(&at),
                    }
                }
            }
            Act::NoteGroup(from) => {
                self.st.unfolded = Some(from).filter(|f| self.st.unfolded.as_ref() != Some(f));
                self.dirty |= topic::NOTES;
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
                    (None, Some(n)) if self.st.note_leads(&n) => self.follow(n, at),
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
                    if self.copy_code(&c.digits) {
                        self.st.code = Some(Code { copied: true, until: Instant::now() + Duration::from_millis(1800), ..c });
                        self.dirty |= topic::PILL;
                    }
                }
            }

            Act::Day(d) => {
                self.st.day = d;
                self.dirty |= topic::VIEW;
                self.look_days();
            }
            Act::Forecast(n) => {
                self.st.forecast = n;
                self.dirty |= topic::VIEW;
            }
            Act::Month => {
                // The one for a to-do may have to leave.
                self.set_field(None);
                self.set(|c| c.home.month ^= true);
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
                    self.chose(&h);
                    self.act(h.act, at);
                }
            }

            Act::Session(s) => {
                // As in Windows, Shift with Restart leads to the recovery options.
                let shift = win::held(VK_SHIFT);
                self.close(false);
                self.save_now();
                match s {
                    Session::Lock => util::session::lock(),
                    Session::Sleep => util::session::sleep(),
                    Session::Hibernate => util::session::hibernate(),
                    Session::SignOut => util::session::sign_out(),
                    Session::Restart => util::session::restart(shift),
                    Session::ShutDown => util::session::shut_down(),
                }
            }

            Act::Wifi(on) => {
                self.st.net.wifi = Some(on);
                self.switch(net::Cmd::WifiPower(on));
                if on {
                    self.after(Tick::Rescan, 0);
                }
                self.dirty |= topic::NET;
            }
            Act::RefreshWifi => self.after(Tick::Rescan, 0),
            Act::Airplane(on) => self.switch(net::Cmd::Airplane(on)),
            Act::Hotspot(on) => {
                self.st.net.hotspot = Some(on);
                self.switch(net::Cmd::Hotspot(on));
                self.dirty |= topic::NET;
            }
            Act::Vpn(name, on) => {
                let _ = self.to.net.send(net::Cmd::Vpn(name, on));
            }
            Act::Night(on) => {
                self.st.night = Some(on);
                // Windows may miss one of two changes made at the same time.
                self.later(Tick::Night, 150);
                self.dirty |= topic::POWER;
            }
            Act::AllDark(on) => {
                self.st.all_dark = on;
                util::thread("dark mode", move || util::set_all_dark(on));
                self.dirty |= topic::POWER;
            }
            Act::Bluetooth(on) => {
                self.st.net.bluetooth = Some(on);
                self.switch(net::Cmd::BluetoothPower(on));
                self.dirty |= topic::NET;
            }
            Act::Device(id, connect) => {
                let _ = self.to.net.send(net::Cmd::Ask(id, connect));
            }
            Act::Connect(ssid, ask) => {
                (self.st.wifi_open, self.st.wifi_forget, self.st.wifi_show) = (None, None, false);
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
            Act::Network(ssid) => {
                let open = (self.st.wifi_open.as_ref() != Some(&ssid)).then_some(ssid);
                self.set_field(None);
                self.forget_password();
                self.st.wifi_open = open;
                self.dirty |= topic::VIEW;
            }
            Act::Disconnect => {
                self.st.wifi_open = None;
                self.dirty |= topic::VIEW;
                let _ = self.to.net.send(net::Cmd::Disconnect);
            }
            Act::ShowPassword => {
                self.st.wifi_show ^= true;
                self.dirty |= topic::VIEW | topic::EDIT;
            }
            Act::AskForget(ssid) => {
                self.st.wifi_forget = ssid;
                self.dirty |= topic::VIEW;
            }
            Act::Forget(ssid) => {
                (self.st.wifi_open, self.st.wifi_forget) = (None, None);
                self.dirty |= topic::VIEW;
                let _ = self.to.net.send(net::Cmd::Forget(ssid));
            }
            Act::Output(id) => {
                self.st.sound.device.clone_from(&id);
                let _ = self.to.audio.send(audio::Cmd::Device(id));
                self.dirty |= topic::SOUND;
            }
            Act::Mixer => {
                self.st.mixer ^= true;
                self.dirty |= topic::SOUND;
            }
            Act::Mute => {
                self.st.sound.muted ^= true;
                let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                self.dirty |= topic::SOUND;
            }
            // Shown only once it is true: somebody relies on not being heard.
            Act::Quiet(on) => {
                let _ = self.to.audio.send(audio::Cmd::MuteMicrophones(on));
            }
            Act::MuteApp(exe, on) => {
                for s in self.st.sound.sessions.iter_mut().filter(|s| s.exe.eq_ignore_ascii_case(&exe)) {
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

            Act::Wallpaper(p) => {
                let (x, y) = self.screen(at.monitor).map_or((0, 0), |s| (s.m.x + s.m.w / 2, s.m.y + s.m.h / 2));
                util::thread("set wallpaper", move || {
                    wallpaper::set(&p, x, y);
                })
            }
            Act::ScreenDay(d) => {
                self.st.screen_day = d.clamp(-59, 0);
                self.dirty |= topic::VIEW | topic::SCREEN;
            }
            Act::RunDialog => self.run_dialog(),
            Act::Terminal(admin) => {
                self.expect();
                self.close(false);
                let link = self.link.clone();
                util::thread("terminal", move || {
                    // Where Windows has no terminal of its own, there is PowerShell.
                    let own = std::env::var("LOCALAPPDATA").map(|d| d + r"\Microsoft\WindowsApps\wt.exe").ok().filter(|p| std::fs::symlink_metadata(p).is_ok());
                    tell(&link, util::run(&own.unwrap_or_else(|| util::system(r"WindowsPowerShell\v1.0\powershell.exe")), "", admin), tr("Terminal"));
                });
            }
            Act::Url(u) => {
                self.expect();
                self.close(false);
                let shot = u.starts_with("ms-screenclip:");
                let (link, tools) = (self.link.clone(), self.st.cfg.tools.clone());
                util::thread("open", move || {
                    if shot {
                        // Our own panel should not be in the picture.
                        std::thread::sleep(Duration::from_millis(350));
                    }
                    tell(&link, launch(&tools, &u), named(&u));
                });
            }
            Act::Unlist(p) => {
                self.st.recent.retain(|r| !r.1.eq_ignore_ascii_case(&p));
                self.dirty |= topic::SEARCH;
                jobs::forget_recent(&self.link, p);
            }
            Act::Reveal(p) => {
                self.expect();
                self.close(false);
                let (link, tools) = (self.link.clone(), self.st.cfg.tools.clone());
                // How to select a file is different in every program, so another one shows the folder.
                util::thread("open", move || {
                    vault::lend(&p);
                    let opened = match std::path::Path::new(&p).parent().and_then(|d| d.to_str()) {
                        Some(d) if tools.chosen(Tool::Files).is_some() => launch(&tools, d),
                        _ => util::reveal(&p),
                    };
                    tell(&link, opened, named(&p));
                });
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
            Act::Here => jobs::here(&self.link),
            Act::Set(f) => self.set(|c| f(c)),
            Act::Autostart(on) => {
                if let Err(e) = crate::install::set_autostart(on) {
                    self.say(tr("That did not work"), &e.message());
                }
                self.st.autostart = crate::install::autostart();
                self.dirty |= topic::VIEW;
            }
            Act::ChooseTool(t) => {
                self.close(false);
                jobs::choose_tool(&self.link, t);
            }
            Act::KeepSettings => {
                self.close(false);
                jobs::keep_settings(&self.link, self.st.cfg.clone());
            }
            Act::LoadSettings => {
                self.close(false);
                jobs::load_settings(&self.link);
            }
            Act::Claude(to) => {
                let done = if to == Claude::Code { crate::install::claude_setup() } else { crate::install::claude_undo() };
                match &done {
                    Ok(()) if to == Claude::Code => self.say("Claude Code", tr("Connected. The limits appear after its next answer.")),
                    Ok(()) => {}
                    Err(e) => self.say(tr("That did not work"), e),
                }
                if done.is_ok() || to == Claude::Off {
                    self.set(|c| {
                        c.ai.claude = to != Claude::Off;
                        // Off is off: nothing is started either.
                        c.ai.ask_claude &= c.ai.claude;
                    });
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
                    util::run(&util::explorer(), "", false);
                }
            }),
        }
        if done {
            self.leave_menu();
        }
    }

    pub fn windows_of(&self, id: &str, monitor: isize) -> Vec<isize> {
        self.st.windows_on(id, monitor).iter().map(|w| w.hwnd).collect()
    }
    /// A click on an app: start it, bring it forward, put it away, or go to its next window.
    fn app(&mut self, id: &str, monitor: isize) {
        let w = self.windows_of(id, monitor);
        if w.is_empty() {
            let own = self.st.cfg.bar.by_tray.iter().any(|x| x == id);
            let icon = self.st.blinking.get(id).cloned().or_else(|| own.then(|| self.icon_behind(id)).flatten());
            return match icon {
                Some(i) if self.windows_behind(id).is_empty() => self.call_back(id, &i),
                _ => self.launch(id.to_string(), false),
            };
        }
        self.turn_to(id, &w);
    }
    /// The same for some windows, front to back, and the picture they share.
    fn turn_to(&mut self, id: &str, w: &[isize]) {
        let front = w.iter().position(|h| *h == self.st.active);
        let away = front.is_some_and(|i| wins::minimized(w[i]));
        match front.filter(|_| !away) {
            Some(i) if w.len() == 1 => {
                self.close(false);
                self.poke(id, Poke::Dip);
                wins::minimize(w[i]);
            }
            Some(i) => {
                self.pick_window(after(w, w[i]));
                self.poke(id, Poke::Hop(STEP));
            }
            None => {
                self.pick_window(w[0]);
                self.poke(id, Poke::Hop(STEP));
            }
        }
    }
    /// A click on a notification whose program finds the right place by itself, and comes to the front there.
    fn hand_over(&mut self, aumid: String, app: &str, click: Click) {
        let id = self.st.sender_of(&aumid, app);
        let front = wins::foreground();
        self.expect();
        self.close(false);
        // A window that stays where it is has to be brought. A program that is only starting would open two.
        if !self.windows_behind(&id).is_empty() {
            self.unanswered = Some((id.clone(), front));
            self.later(Tick::Answer, 1000);
        }
        let link = self.link.clone();
        util::thread("click", move || {
            if !notify::clicked(&aumid, &click) {
                link.send(crate::jobs::Msg::Unheard(id));
            }
        });
    }
    /// A click on something an app said: bring it forward. Unlike a click on its icon, this never puts it away.
    pub fn show(&mut self, id: &str) {
        match self.st.blinking.get(id).cloned() {
            Some(i) if self.windows_behind(id).is_empty() => self.call_back(id, &i),
            _ => self.bring_any(id),
        }
    }
    /// The window of it that comes first, or a new one.
    pub fn bring_any(&mut self, id: &str) {
        self.bring(id, smooth_core::tasks::to_show(&self.windows_behind(id), self.st.active));
    }
    /// Bring back a program that runs without a window: a click on its icon in the notification area. If nothing comes of
    /// it, it is started like any other.
    fn call_back(&mut self, id: &str, i: &tray::Icon) {
        let front = wins::foreground();
        self.expect();
        self.close(false);
        self.starts(id);
        let (x, y) = self.pointer();
        tray::click(i, tray::Click::Left, x, y, windows::Win32::Foundation::RECT { left: x, top: y, right: x + 1, bottom: y + 1 });
        self.unanswered = Some((id.into(), front));
        self.later(Tick::Answer, 1000);
    }
    /// The windows of whoever said something, on whatever screen they are.
    pub fn windows_behind(&self, id: &str) -> Vec<isize> {
        // A program that is not in the app list goes by its path, but its messages have the name it gives itself.
        let of = |mine: &dyn Fn(&str) -> bool| self.st.wins.iter().filter(|w| mine(&w.aumid) || self.st.owner.get(&w.hwnd).is_some_and(|o| mine(o))).map(|w| w.hwnd).collect::<Vec<_>>();
        let all = of(&|o| o == id);
        if all.is_empty() {
            // A browser does not say which of its profiles it was.
            return of(&|o| smooth_core::tasks::is_profile(o, id));
        }
        all
    }
    fn bring(&mut self, id: &str, window: Option<isize>) {
        let Some(w) = window else {
            return self.launch(id.to_string(), false);
        };
        self.pick_window(w);
        self.poke(&self.st.icon_of(id, w), Poke::Hop(STEP));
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
        let (link, name, profile) = (self.link.clone(), self.st.app_name(&id), self.st.profile(&id).cloned());
        util::thread("launch", move || {
            let opened = if let Some(p) = profile {
                let (program, args) = p.start();
                util::run(&program, &args, admin)
            } else {
                apps::launch(&id, admin)
            };
            tell(&link, opened, &name);
        });
    }
    /// Files were dropped on an app: it opens them.
    pub fn open_files(&mut self, id: String, files: Vec<String>) {
        self.expect();
        self.close(false);
        self.starts(&id);
        let exe = self.st.wins.iter().find(|w| self.st.owner.get(&w.hwnd) == Some(&id)).map(|w| w.exe.clone()).unwrap_or_default();
        let (link, name, profile) = (self.link.clone(), self.st.app_name(&id), self.st.profile(&id).cloned());
        util::thread("open", move || {
            let opened =
                if let Some((program, own)) = profile.map(|p| p.start()) { util::run(&program, &smooth_core::tasks::arguments(&own, &files), false) } else { apps::open_files(&id, &exe, &files) };
            if !opened {
                link.send(crate::jobs::Msg::NotOpened(name));
            }
        });
    }
    fn timer(&mut self, t: Timer) {
        self.st.timer = Some(t);
        self.timer_changed();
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
        if matches!(c.to, To::Timer(_)) {
            audio::ring(false);
        }
        // A balloon has no number, but Windows may have filed what it says under one of its own.
        if c.to == To::Sender && c.note.id == 0 {
            if let Some(filed) = self.st.notes.iter().find(|n| self.st.same_message(&c.note, n)).map(|n| n.id) {
                self.dismiss(filed);
            }
        }
        match self.st.pressed(c, p) {
            Some(a) => self.act(a, at),
            // A balloon of a program is in no list, but the program is there.
            None if p == Tap::Open && c.to == To::Sender => self.follow(c.note.clone(), at),
            None => {}
        }
    }
    /// Where a notification of Windows leads: to the place it names itself, or else to the program that said it.
    fn follow(&mut self, n: notify::Note, at: At) {
        match n {
            notify::Note { click: Some(Click::Open(l)), .. } => self.act(Act::Url(l), at),
            notify::Note { click: Some(c @ Click::Tell(_)), aumid, app, .. } if !aumid.is_empty() => self.hand_over(aumid, &app, c),
            n if n.tray.as_ref().is_some_and(tray::balloon_clicked) => {
                // Not every program listens. Then its window has to do.
                let front = wins::foreground();
                let there = n.tray.as_ref().is_some_and(|i| tray::owner_pid(i) == tray::window_pid(front));
                if !n.aumid.is_empty() && !there {
                    self.unanswered = Some((self.st.sender(&n), front));
                    self.later(Tick::Answer, 1000);
                }
            }
            notify::Note { click: Some(c), aumid, app, .. } if !aumid.is_empty() => self.hand_over(aumid, &app, c),
            n if !n.aumid.is_empty() => self.show(&self.st.sender(&n)),
            _ => {}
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
            let mut point = (at.x, at.y);
            if screen.edge.upright() && matches!(at.slot, Slot::Bar(_)) {
                // Programs open their menus at that point, above or below it. This way it is beside the bar.
                let s = Seat { off: crate::layout::strip(&self.st), ..screen.seat(rect(at.x, at.y, 0.0, 0.0)) };
                let r = screen.edge.place((screen.ctx.w, screen.ctx.h), s);
                point = (r.x, r.y);
            }
            let (x, y, place) = screen.on_desktop(point, at.from);
            // Some programs open their menu with the left button too.
            if c == tray::Click::Right || self.shown.panel.is_none() {
                self.begin_tray_menu(screen.input, t.hwnd, tray::owner_pid(&t));
            }
            tray::click(&t, c, x, y, place);
        }
    }
    pub fn copy(&self, t: &str) -> bool {
        // Automatic checks leave the user's clipboard alone.
        if self.run.hands_off {
            return true;
        }
        clipboard::write(self.link_host(), &clipboard::Clip::Text(t.into()))
    }
    fn copy_code(&self, t: &str) -> bool {
        self.run.hands_off || clipboard::write_secret(self.link_host(), t)
    }
    /// Remember what was picked for what was typed.
    pub fn chose(&mut self, h: &Hit) {
        if let Some(what) = crate::search::habit(h) {
            let typed = self.st.query(Field::Search).into_owned();
            self.st.habits.learn(&typed, what, util::now());
            self.unsaved.habits = true;
            self.after(Tick::Save, 500);
        }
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

    /// Change what is pinned in Start. From the first change on it has pins of its own.
    pub fn arrange(&mut self, f: impl FnOnce(&mut StartPins)) {
        let mut pins = self.st.start_pins();
        f(&mut pins);
        self.set(|c| c.bar.start_pins = Some(pins));
        if self.st.start_folder.is_some() && self.st.start_folder().is_none() {
            self.show_folder(None);
        }
    }
    pub fn show_folder(&mut self, id: Option<u32>) {
        self.show_focus(None);
        self.set_field(id.is_none().then_some(Field::Search));
        self.st.start_folder = id;
        self.shown.tip = None;
        self.cancel(Tick::Tip);
        self.dirty |= topic::VIEW;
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
            Field::FolderName => self.set_field(None),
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
                        self.st.own.push(OwnEvent { title: e.title, start: day.at(m.unwrap_or(0)), all_day: Some(m.is_none()) });
                        self.events_changed();
                        if f == Field::Todo {
                            self.st.day = day;
                            self.look_days();
                        }
                        self.written = Some(self.st.own.len() - 1);
                    }
                }
                clear(self);
            }
            Field::Timer => {
                if let Some(s) = quickadd::duration(&text) {
                    clear(self);
                    self.set_field(None);
                    self.timer(Timer::new(s, false));
                }
            }
            Field::WifiPassword => {
                if let Some(ssid) = self.st.wifi_ask.take() {
                    let _ = self.to.net.send(net::Cmd::Connect(ssid, Some(self.st.draft(f).to_string())));
                }
                clear(self);
                self.st.wifi_show = false;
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
                let from = text.trim().trim_matches('"').to_string();
                if let Some(url) = smooth_core::feeds::calendar(&from).or_else(|| smooth_core::feeds::calendar_file(&from)) {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| {
                        if !c.feeds.calendars.contains(&url) {
                            c.feeds.calendars.push(url)
                        }
                    });
                } else if !from.is_empty() {
                    let path = from.contains('\\') || from.starts_with("file://") || (!from.contains("://") && from.contains('/'));
                    self.say(tr(if path { "There is no such file" } else { "Only addresses that start with https:// work" }), "");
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
            Field::Name | Field::Words | Field::Engine | Field::Github | Field::Module => self.set_field(None),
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
            Field::FolderName => {
                if let Some(id) = self.st.start_folder().map(|f| f.id) {
                    self.arrange(|p| p.rename(id, &t));
                }
            }
            Field::Name => self.set(|c| c.general.name = t),
            Field::Words => self.set(|c| c.pill.words = t),
            Field::Engine => {
                let own = if t.is_empty() || t.contains("://") { t } else { format!("https://{t}") };
                self.set(|c| c.search.own = own)
            }
            Field::Github => {
                let name = feeds::github_user(&t).to_string();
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
            // Our own copies do not come by like those of others.
            if self.st.cfg.feeds.clipboard {
                self.keep(StashKind::Text(hex.clone()));
            }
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

#[cfg(test)]
mod tests {
    use super::{after, named};
    #[test]
    fn a_click_goes_to_another_window() {
        assert_eq!(after(&[1, 2, 3], 1), 3, "the one at the back");
        assert_eq!(after(&[3, 1, 2], 2), 1, "not the one in use, wherever it is");
        assert_eq!(after(&[1], 1), 1);
    }
    #[test]
    fn a_link_is_named_without_what_it_may_hide() {
        assert_eq!(named("https://zoom.example/j/123?pwd=secret"), "zoom.example");
        assert_eq!(named("https://me:secret@example.com/a"), "example.com");
        assert_eq!(named("mailto:me@example.com?body=x"), "mailto");
        assert_eq!(named("someapp://secret"), "someapp", "it need not be a host there");
        assert_eq!(named("ms-settings:display"), "ms-settings");
        assert_eq!(named(r"C:\Users\me\a.txt"), "a.txt");
        assert_eq!((named(r"D:\"), named(r"\\server\share\")), ("D:", "share"));
        assert_eq!((named("C:/me/a.txt"), named("notepad")), ("a.txt", "notepad"));
    }
}
