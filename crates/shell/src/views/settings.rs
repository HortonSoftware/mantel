//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use super::welcome::mark;
use crate::acts;
use crate::state::*;
use crate::ui::*;
use mantel_protocol::manifest::Setting;
use mantel_protocol::names::{self, ModuleState, ShortcutState, ShortcutStatus};
use mantel_protocol::{json, Value};
use smooth_core::config::*;
use smooth_core::ext::{self, Control};
use smooth_core::i18n::{plural, tr};
use smooth_core::release::Version;
use smooth_core::usage::seats;
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
const NAV: f32 = 216.0;
const ROW_PAD: f32 = 16.0;
const ROW_RADIUS: f32 = 14.0;

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, tr("General")),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Bar => (g::APPS, tr("Bar")),
        Page::Home => (g::HOME, tr("Home panel")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, tr("AI limits")),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Modules => (g::PUZZLE, tr("Modules")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::About => (g::INFO, tr("About")),
    }
}

pub fn draw(ui: &mut Ui, p: Page) {
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text(smooth_core::APP, top, 15.0, 600, c.text);
    nav.cut_top(6.0);
    ui.field(nav.cut_top(34.0), Field::Settings, tr("Search"), Some(g::SEARCH), 13.0);
    nav.cut_top(8.0);
    let q = ui.st.draft(Field::Settings).trim().to_string();
    let found = looking(ui.st);
    let each = (nav.h / Page::ALL.len() as f32).min(40.0);
    for x in Page::ALL {
        let r = nav.cut_top(each).inset(0.0, 1.5);
        let on = x == p && !found;
        let (gl, name) = page(x);
        if on {
            ui.out.ring = Some((r, 12.0));
        }
        ui.spot(r, name, 12.0, Act::Open(What::Settings(x))).role = Role::Radio(on);
        let mut q = r.inset(11.0, 0.0);
        ui.p.icon(gl, q.cut_left(18.0), 15.0, if on { c.accent } else { c.dim });
        q.cut_left(11.0);
        ui.text(name, q, 13.0, if on { 600 } else { 400 }, c.text);
    }
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(if found { tr("Search") } else { page(p).1 }, head, 20.0, 600, c.text);
    a.cut_top(8.0);
    // Measure the page by laying it out without painting.
    let h = {
        let mut l = List { ui, a: rect(0.0, 0.0, a.w, 1e5), dry: true, aimed: false, also: String::new(), keep: false, seek: None };
        l.fill(p);
        1e5 - l.a.h
    };
    if found {
        if h == 0.0 {
            return ui.empty(a, g::SEARCH, tr("Nothing found"), &q);
        }
        // Other words, another list: it starts at the top.
        ui.out.list = q;
    }
    ui.out.body = Some((a, h + 12.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    let a = ui.p.area();
    List { ui, a, dry: false, aimed: false, also: String::new(), keep: false, seek: None }.fill(p);
}

/// Whether there is something to look for, instead of a page.
pub fn looking(st: &State) -> bool {
    !st.draft(Field::Settings).trim().is_empty()
}

/// What people also call things, by the title in English.
const ALSO: [(&str, &str); 27] = [
    ("Accent", "color"),
    ("App icon size", "bigger smaller"),
    ("Background", "blur transparent transparency"),
    ("Character", "animation bounce"),
    ("Clock", "time am pm"),
    ("Colour from the album cover", "color music"),
    ("Do not disturb", "silent quiet mute"),
    ("Hide by itself", "auto-hide autohide automatically taskbar"),
    ("Keep space for the bar", "reserve taskbar"),
    ("Look for new versions", "update automatically"),
    ("New version", "update"),
    ("New versions", "update"),
    ("On every screen", "monitor display multiple"),
    ("Open apps", "monitor taskbar"),
    ("Place on the screen", "position edge taskbar"),
    ("Remember what I copy", "clipboard history"),
    ("Replace the taskbar", "hide"),
    ("Show as cards", "popup toast banner"),
    ("Hide the popups of Windows", "banner toast twice double"),
    ("Show names while pointing", "label tooltip"),
    ("Size", "scale zoom bigger smaller"),
    ("Speed", "animation"),
    ("Start with Windows", "autostart startup boot"),
    ("Step aside for games", "fullscreen gaming"),
    ("Tint", "color transparency opacity"),
    ("Typeface", "font"),
    ("Units", "temperature celsius fahrenheit"),
];
/// Whether each of the words is somewhere in `text`: at the start of a word, or anywhere if it is not too short for that.
fn has(words: &str, text: &str) -> bool {
    // Both ways to write it, whichever the title has.
    let plain = |s: &str| s.chars().map(smooth_core::search::fold).collect::<String>().replace("colou", "colo");
    let text = plain(text);
    plain(words).split_whitespace().map(|w| w.trim_matches(',')).all(|w| {
        // One sign can be a whole word in Chinese or Japanese.
        let short = w.is_ascii() && w.len() < 3;
        if short {
            text.split(|c: char| !c.is_alphanumeric()).any(|t| t.starts_with(w))
        } else {
            text.contains(w)
        }
    })
}

/// Only the rows that fit are laid out, each under the name of its page and section.
struct Seek {
    words: String,
    /// The second time round: what is found only by where it stands.
    by_place: bool,
    page: &'static str,
    section: String,
    named: bool,
}
impl Seek {
    fn fits(&self, title: &str, rest: &str) -> bool {
        let known = ALSO.iter().filter(|a| tr(a.0) == title).map(|a| a.1);
        let own = known.fold(format!("{title} {rest}"), |s, a| s + " " + a);
        let direct = has(&self.words, &own);
        if self.by_place {
            !direct && has(&self.words, &format!("{own} {} {}", self.page, self.section))
        } else {
            direct
        }
    }
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
    dry: bool,
    aimed: bool,
    /// More that the next row can be found by.
    also: String,
    /// The next row stays whatever is looked for, because the person is in the middle of changing it.
    keep: bool,
    seek: Option<Seek>,
}

type Pick<'x> = (&'x str, bool, Change);

impl List<'_, '_, '_> {
    /// The rows of a page, or what is looked for on all of them.
    fn fill(&mut self, p: Page) {
        if !looking(self.ui.st) {
            return rows(self, p);
        }
        let words = self.ui.st.draft(Field::Settings).to_string();
        for by_place in [false, true] {
            for p in Page::ALL {
                self.seek = Some(Seek { words: words.clone(), by_place, page: page(p).1, section: String::new(), named: false });
                rows(self, p);
            }
        }
        self.seek = None;
    }
    fn section(&mut self, s: &str) {
        match &mut self.seek {
            Some(k) => (k.section, k.named) = (s.into(), false),
            None => self.heading(s),
        }
    }
    fn heading(&mut self, s: &str) {
        self.a.cut_top(8.0);
        let r = self.a.cut_top(28.0);
        if !self.dry {
            self.ui.text(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    /// The next row is what the page was opened for, if this is it.
    fn aim(&mut self, module: &str, key: Option<&str>) {
        if self.seek.is_none() && self.ui.st.at.as_ref().is_some_and(|(m, k)| m == module && k.as_deref() == key) {
            self.aimed = true;
        }
    }
    /// Whether the next row is to be there. While something is looked for, only if it fits, and under the name of its place.
    fn wanted(&mut self, title: &str, sub: &str) -> bool {
        let also = std::mem::take(&mut self.also);
        let keep = std::mem::take(&mut self.keep);
        let Some(k) = &mut self.seek else { return true };
        // Those that stay come in the first pass, and not again in the second.
        let wanted = if keep { !k.by_place } else { k.fits(title, &format!("{sub} {also}")) };
        if !wanted {
            return false;
        }
        if self.dry && self.ui.out.first.is_empty() {
            self.ui.out.first = title.into();
        }
        if !std::mem::replace(&mut k.named, true) {
            let at = if k.section.is_empty() || k.section == k.page { k.page.to_string() } else { format!("{} \u{b7} {}", k.page, k.section) };
            self.heading(&at);
        }
        true
    }
    /// Inline controls use the padded content area. A switch uses the entire card.
    fn row(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.card(title, sub, ctl).map(|r| r.inset(ROW_PAD, 0.0))
    }
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        if !self.wanted(title, sub) {
            return None;
        }
        let r = self.a.cut_top(if sub.is_empty() { 50.0 } else { 62.0 }).inset(0.0, 3.0);
        let aimed = std::mem::take(&mut self.aimed);
        if self.dry {
            return None;
        }
        let c = self.ui.c;
        self.ui.p.fill(r, ROW_RADIUS, c.card);
        if aimed {
            self.ui.out.goal = Some(r);
            self.ui.p.fill(r, ROW_RADIUS, c.accent.alpha(0.26));
        }
        let q = r.inset(ROW_PAD, 0.0);
        let w = q.w - ctl - 14.0;
        if sub.is_empty() {
            self.ui.text(title, rect(q.x, q.y, w, q.h), 13.5, 400, c.text);
        } else {
            self.ui.text(title, rect(q.x, q.y + 9.0, w, 20.0), 13.5, 400, c.text);
            self.ui.text(sub, rect(q.x, q.y + 29.0, w, 18.0), 12.0, 400, c.faint);
        }
        Some(r)
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 44.0) {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, act);
        }
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        self.choose(title, sub, &items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect::<Vec<_>>());
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        let w = items.iter().map(|i| self.ui.p.measure(&i.0, 12.5, 600)).fold(0.0, f32::max) + 26.0;
        let w = (w * items.len() as f32).min((self.a.w - 2.0 * ROW_PAD) * 0.62);
        self.also = items.iter().map(|i| i.0.as_str()).collect::<Vec<_>>().join(" ");
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 17.0, w, 34.0);
        let from = self.ui.out.spots.len();
        self.ui.segments(r, items);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    /// A choice among many, which opens as a menu under the pointer.
    fn select(&mut self, title: &str, sub: &str, label: &str, widest: f32, menu: Menu) {
        let w = (widest + 52.0).min((self.a.w - 2.0 * ROW_PAD) * 0.5);
        self.also = label.into();
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        self.ui.p.icon(g::DOWN, rect(r.right() - 30.0, r.y, 20.0, r.h), 12.0, self.ui.c.dim);
        self.ui.button(r.inset(0.0, 0.0), None, label, Kind::Normal, Act::Open(What::Menu(menu))).detail = title.into();
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        let w = self.ui.p.measure(label, 13.0, 600) + 32.0;
        self.also = format!("{} {label}", self.also);
        if let Some(q) = self.row(title, sub, w) {
            self.ui.button(rect(q.right() - w, q.cy() - 16.0, w, 32.0), None, label, Kind::Normal, act).detail =
                [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * 0.36;
        self.also = hint.into();
        if let Some(q) = self.row(title, sub, w) {
            self.ui.field(rect(q.right() - w, q.cy() - 17.0, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        }
    }
    fn note(&mut self, s: &str) {
        if self.seek.is_some() {
            return;
        }
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        let r = self.a.cut_top(h + 12.0);
        if !self.dry {
            self.ui.para(s, rect(r.x + 4.0, r.y + 4.0, w, h), 12.5, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::ShowDesktop => tr("Show desktop"),
        Island::Modules => tr("Modules"),
    }
}

fn rows(l: &mut List, p: Page) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    match p {
        Page::General => {
            l.section(tr("Basics"));
            let all = smooth_core::i18n::locales();
            let label = smooth_core::i18n::find(&cfg.general.language).map_or(tr("Auto"), |l| l.name());
            let widest = all.iter().map(|l| l.name()).chain([tr("Auto")]).map(|n| l.ui.p.measure(n, 13.0, 600)).fold(0.0, f32::max);
            l.select(tr("Language"), "", label, widest, Menu::Language);
            l.field(tr("What to call you"), "", Field::Name, st.user.split(' ').next().unwrap_or(""));
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, tr("24 h") => Clock::H24, tr("12 h") => Clock::H12));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section("Windows");
            if !st.tried {
                l.switch(tr("Start with Windows"), "", st.autostart, Act::Autostart(!st.autostart));
            }
            l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            l.toggle(tr("Step aside for games"), tr("Hides the bar in full-screen games. Win and Alt+Tab follow your shortcut settings"), cfg.games.step_aside, |c| c.games.step_aside ^= true);
        }
        Page::Look => {
            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            l.pick(
                tr("Background"),
                tr("Live blurs what is behind; wallpaper costs less"),
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            if let Some(q) = l.row(tr("Tint"), tr("How strongly the glass is coloured"), 230.0) {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                l.ui.slider(r, (cfg.look.tint - 0.3) / 0.65, None, tr("Tint"), Slide::Tint);
            }
            accent(l);
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Segoe UI");
            l.section(tr("Motion"));
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !st.look.animations {
                l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
            }
        }
        Page::Bar => {
            l.section(tr("Position"));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top));
            let bars = st.desk.iter().filter(|s| s.bar).count();
            let all = if st.desk.len() > 1 { bars == st.desk.len() } else { cfg.bar.all_screens };
            l.switch(
                tr("On every screen"),
                "",
                all,
                Act::Set(Rc::new(move |c| {
                    c.bar.all_screens = !all;
                    c.bar.screens.clear();
                })),
            );
            if st.desk.len() > 1 {
                screens(l);
            }
            if bars > 1 {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
            l.pick(
                tr("Hide by itself"),
                tr("Touch the screen edge to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            match cfg.bar.hide {
                Hide::Never => l.toggle(tr("Keep space for the bar"), tr("Maximised windows end above it"), cfg.bar.reserve_space, |c| c.bar.reserve_space ^= true),
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            l.section(tr("Islands"));
            l.note(tr("Drag islands along the bar to arrange them."));
            l.button(tr("Tray icons"), "", tr("Choose"), Act::Open(What::Quick(Quick::Tray)));
            for i in Island::ALL.iter().copied().filter(|i| !i.fixed() && !matches!(i, Island::Tray | Island::Modules)) {
                let on = cfg.bar.order.contains(&i);
                l.switch(island_name(i), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != i) } else { c.bar.order.push(i) })));
            }
            if cfg.bar.order.contains(&Island::Disk) {
                l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity));
            }
            l.section(tr("Apps"));
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            l.toggle(tr("Scroll over an app to change its volume"), "", cfg.bar.wheel_volume, |c| c.bar.wheel_volume ^= true);
            if let Some(q) = l.row(tr("App icon size"), "", 250.0) {
                let size = cfg.bar.icon_size;
                let slider = rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                l.ui.slider(slider, (size - Bar::ICON_SIZE_MIN) / range, None, tr("App icon size"), Slide::IconSize);
                let color = l.ui.c.text;
                l.ui.right(&format!("{} px", size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            }
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
        }
        Page::Home => {
            l.section(tr("What the pill opens"));
            l.toggle(tr("Music"), "", cfg.home.media, |c| c.home.media ^= true);
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Focus"));
            l.pick(tr("Length"), "", picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
        }
        Page::Search => {
            l.section(tr("Search"));
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            l.toggle(tr("Find files"), tr("Uses the index Windows already keeps"), cfg.search.files, |c| c.search.files ^= true);
            l.section(tr("Start"));
            l.toggle(tr("Show recent files"), "", cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
        }
        Page::Alerts => {
            l.section(tr("Notifications"));
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Show as cards"), "", cfg.alerts.cards, |c| c.alerts.cards ^= true);
            if cfg.alerts.cards {
                l.toggle(tr("Hide the popups of Windows"), "", cfg.alerts.only_ours, |c| c.alerts.only_ours ^= true);
            }
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; tr("4 s") => 4, tr("6 s") => 6, tr("10 s") => 10, tr("20 s") => 20));
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.section("T3 Code");
            l.pick(
                tr("Agents"),
                if st.found.t3.is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") },
                picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
            );
            l.section(tr("From other programs"));
            for id in &cfg.alerts.muted {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Muted"), tr("Unmute"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            if st.notes_denied {
                l.button(tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"), tr("Open settings"), Act::Url("ms-settings:privacy-notifications".into()));
            }
        }
        Page::Keys => {
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+N, Win+B, Win+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(
                "Win+V",
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.section(tr("All shortcuts"));
            for (k, t) in [
                ("Win", tr("Start and search")),
                ("Win + 1…9", tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9", tr("New window of that app")),
                ("Win + A", tr("Quick settings")),
                ("Win + N", tr("Notifications")),
                ("Win + B", tr("Apps in the background")),
                ("Win + V", tr("What you copied")),
                ("Win + Ctrl + V", tr("Sound")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ] {
                l.also = format!("{k} {}", k.replace(" + ", "+"));
                if let Some(q) = l.row(t, "", 190.0) {
                    let w = l.ui.p.measure(k, 12.5, 600) + 20.0;
                    let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
                    l.ui.p.fill(r, 8.0, l.ui.c.track);
                    l.ui.center(k, r, 12.5, 600, l.ui.c.dim);
                }
            }
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Ai => {
            l.section(tr("Where the numbers come from"));
            match st.found.t3 {
                Some(n) => {
                    let sub = format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits"));
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
                }
                None => {
                    l.row("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"), 0.0);
                }
            }
            let (now, sub) = match (cfg.ai.claude, st.claude_ready, st.found.claude) {
                (true, true, _) => (Claude::Code, tr("Connected: limits update while you use it")),
                (true, _, true) => (Claude::App, tr("Claude Code also tells when limits start over")),
                (false, _, true) => (Claude::Off, tr("Nothing is read")),
                _ => (Claude::Off, tr("Reads your limits from Claude Code, never your account")),
            };
            let mut ways = vec![(tr("Off"), Claude::Off), (tr("App"), Claude::App), ("Claude Code", Claude::Code)];
            ways.retain(|w| match w.1 {
                Claude::Off => true,
                Claude::App => st.found.claude,
                Claude::Code => !st.tried,
            });
            if ways.len() > 1 {
                l.choose("Claude", sub, &ways.into_iter().map(|(n, c)| (n.to_string(), now == c, Act::Claude(c))).collect::<Vec<_>>());
            }
            l.toggle("Codex", tr("Reads what it writes down on this PC"), cfg.ai.codex, |c| c.ai.codex ^= true);
            for (i, s) in cfg.ai.sources.iter().enumerate() {
                let name = if s.starts_with("https://") { short_url(s) } else { smooth_platform::util::file_stem(s) };
                let sub = match st.found.own.get(i) {
                    Some(0) => tr("No limits in there").to_string(),
                    Some(n) => plural(*n as u64, "account with limits", "accounts with limits"),
                    None => String::new(),
                };
                let gone = s.clone();
                l.button(&name, &sub, tr("Remove"), Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
            }
            l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "C:\\…\\limits.json");
            l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), Act::Copy(EXAMPLE.into()));
            if !st.accounts.is_empty() {
                l.section(tr("Accounts"));
                for (p, seat) in st.accounts.iter().zip(seats(&cfg.ai, &st.accounts)) {
                    let used = p.main(cfg.ai.number, utc(st)).map_or(String::new(), |w| limit(&cfg.ai, w.used));
                    let sub = if p.maker == p.name { used } else { format!("{}, {used}", p.maker) };
                    let to = |s: Seat| -> Change {
                        let id = p.id.clone();
                        Rc::new(move |c: &mut Config| {
                            c.ai.accounts.insert(id.clone(), s);
                        })
                    };
                    l.pick(&p.name, &sub, &[(tr("On the bar"), Seat::Bar), (tr("In the panel"), Seat::Panel), (tr("Hidden"), Seat::Hidden)].map(|(n, s)| (n, seat == s, to(s))));
                }
            }
            l.section(tr("On the bar"));
            l.pick(
                tr("How much to show"),
                tr("A click always shows everything"),
                picks!(cfg.ai.detail, ai.detail; tr("Only rings") => Detail::Rings, tr("Numbers") => Detail::Numbers, tr("Names too") => Detail::Names),
            );
            l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
            l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
            let on = cfg.bar.order.contains(&Island::Ai);
            l.switch(tr("Show this island"), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != Island::Ai) } else { c.bar.order.push(Island::Ai) })));
            l.section(tr("Notifications"));
            l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
        }
        Page::Feeds => {
            l.section(tr("Weather"));
            // The same row, whatever stands in it.
            let town = format!("{} {} {}", tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), tr("Search for a town"));
            match &cfg.weather.town {
                Some(t) => {
                    l.also = town;
                    l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None)));
                }
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    for t in st.towns.iter().take(6) {
                        // Found by whatever finds the field.
                        l.also = town.clone();
                        l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.section(tr("Calendars"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                l.button(
                    &short_url(u),
                    tr("Refreshes every half hour"),
                    tr("Remove"),
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    })),
                );
            }
            l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Modules => modules(l),
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.note(tr("Login codes are forgotten when Mantel closes, unless you pin one. Notifications are only read while the home panel, the pill or login codes need them."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            l.section(tr("What goes online"));
            l.note(tr("GitHub is asked for new versions, unless you switch that off. The rest only if you switch it on: weather (Open-Meteo), calendars at the addresses you add, public contributions from GitHub. Web searches open in your browser."));
            l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::About => {
            l.section(smooth_core::APP);
            l.row(&format!("{} {}", tr("Version"), Version::own()), tr("Made from Smooth, by fursonek and contributors"), 0.0);
            if st.installed {
                if let Some(v) = &st.newer {
                    if st.updating {
                        l.also = format!("{} update", tr("New versions"));
                        l.row(tr("Fetching the new version"), v, 0.0);
                    } else {
                        l.button(tr("New version"), v, &tr("Update to {}").replace("{}", v), Act::Update);
                    }
                } else {
                    use crate::versions::Answer;
                    let (title, sub) = match &st.looking_for_newer.answer {
                        Answer::Unasked => (tr("New versions"), ""),
                        Answer::Looking => (tr("Checking"), ""),
                        Answer::Newest => (tr("You have the newest version"), ""),
                        Answer::Failed(why) => (tr("That did not work"), why.as_str()),
                    };
                    // It is the same row, whatever it says by now.
                    l.also = format!("{} update", tr("New versions"));
                    l.button(title, sub, tr("Check now"), Act::CheckNow);
                }
                l.toggle(tr("Look for new versions"), "", cfg.general.updates, |c| c.general.updates ^= true);
            }
            l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), Act::Quit);
        }
    }
}

/// The screens as they stand on the desk, each a switch for its bar.
fn screens(l: &mut List) {
    const TALL: f32 = 132.0;
    let st = l.ui.st;
    l.also = st.desk.iter().map(|s| s.model.as_str()).collect::<Vec<_>>().join(" ");
    if !l.wanted(tr("On every screen"), "") {
        return;
    }
    let r = l.a.cut_top(TALL).inset(0.0, 3.0);
    if l.dry {
        return;
    }
    let c = l.ui.c;
    l.ui.p.fill(r, ROW_RADIUS, c.card);
    let all = &st.desk;
    let (x, y) = all.iter().fold((f32::MAX, f32::MAX), |a, s| (a.0.min(s.at.x), a.1.min(s.at.y)));
    let (right, bottom) = all.iter().fold((f32::MIN, f32::MIN), |a, s| (a.0.max(s.at.right()), a.1.max(s.at.bottom())));
    let room = r.inset(ROW_PAD, 12.0);
    let k = (room.w / (right - x)).min(room.h / (bottom - y));
    let from = room.center((right - x) * k, (bottom - y) * k);
    let only = all.iter().filter(|s| s.bar).count() == 1;
    for (n, s) in all.iter().enumerate() {
        let q = rect(from.x + (s.at.x - x) * k, from.y + (s.at.y - y) * k, s.at.w * k, s.at.h * k).inset(1.5, 1.5);
        l.ui.p.fill(q, 7.0, if s.bar { c.accent.alpha(0.3) } else { c.well });
        if s.bar {
            // Where the bar is on it.
            let w = q.w * 0.5;
            let y = if st.cfg.bar.edge == Edge::Bottom { q.bottom() - 7.0 } else { q.y + 4.0 };
            l.ui.p.fill(rect(q.cx() - w / 2.0, y, w, 3.0), 1.5, c.accent);
        }
        let name = match all.iter().filter(|x| x.model == s.model).count() {
            _ if s.model.is_empty() => format!("{}", n + 1),
            1 => s.model.clone(),
            _ => format!("{} {}", s.model, n + 1),
        };
        l.ui.center(&name, q.inset(5.0, 8.0), 11.0, 600, if s.bar { c.text } else { c.dim });
        let (key, on) = (s.key.clone(), !s.bar);
        // The last bar stays.
        let act = if s.bar && only {
            Act::None
        } else {
            {
                // Those that have one only because none of the chosen is plugged in keep it.
                let kept: Vec<_> = all.iter().filter(|x| on && x.bar && st.cfg.bar.screens.get(&x.key) == Some(&false)).map(|x| (x.key.clone(), true)).collect();
                Act::Set(Rc::new(move |c| c.bar.screens.extend(kept.iter().cloned().chain([(key.clone(), on)]))))
            }
        };
        let spot = l.ui.spot(q, &name, 7.0, act);
        spot.role = Role::Toggle(s.bar);
        spot.detail = format!("{} \u{d7} {}", s.at.w, s.at.h);
    }
}

/// What is installed, and what can be set in it. All of it belongs to Core, which also says what does not fit.
fn modules(l: &mut List) {
    let st = l.ui.st;
    if !st.ext.core() {
        if st.core_beside {
            l.button(tr("Modules are not running"), "", tr("Start now"), Act::StartCore);
        } else {
            l.note(tr("Modules are not running"));
        }
        return;
    }
    let all = st.ext.installed();
    if all.is_empty() {
        return l.note(tr("There are no modules here"));
    }
    for (id, m) in all {
        let command = if m.wanted() { names::MODULE_OFF } else { names::MODULE_ON };
        let state = match m.why.as_ref().filter(|_| m.state == ModuleState::Held) {
            Some(why) => format!("{}: {why}", m.state()),
            None => m.state().into(),
        };
        // What it was opened for is only there while the module is on.
        let key = st.at.as_ref().filter(|a| a.0 == *id).and_then(|a| a.1.as_deref());
        l.aim(id, key.filter(|k| !m.wanted() || m.setting(k).is_none()));
        l.switch(&m.name, &state, m.wanted(), Act::Ask(acts::core(&m.name, command, json!({ "module": id }))));
        if let Some(s) = st.ext.setup(id) {
            l.button(&s.title, "", tr("Set up"), Act::Ask(ext::Ask::new(id, &s.title, &s.action)));
        }
    }
    for (id, m) in all.iter().filter(|(_, m)| m.wanted()) {
        if m.settings().next().is_none() && m.shortcuts.is_empty() {
            continue;
        }
        l.section(&m.name);
        for (s, now, control) in m.settings() {
            l.aim(id, Some(&s.key));
            setting(l, id, s, now, control);
        }
        for (key, s) in &m.shortcuts {
            shortcut(l, id, key, s);
        }
    }
}

fn setting(l: &mut List, module: &str, s: &Setting, now: &Value, control: Control) {
    let about = s.about.as_deref().unwrap_or("");
    let to = |v: Value| Act::Ask(acts::setting(module, &s.title, &s.key, v));
    let here = || (module.to_string(), s.key.clone());
    match control {
        Control::Switch => {
            let on = now.as_bool().unwrap_or(false);
            l.switch(&s.title, about, on, to(json!(!on)));
        }
        Control::Choice => {
            let options: Vec<(String, &Value)> = s.value.options.iter().flatten().map(|v| (ext::value(v), v)).collect();
            if options.len() <= 4 && options.iter().map(|o| o.0.chars().count()).sum::<usize>() <= 36 {
                l.choose(&s.title, about, &options.into_iter().map(|(n, v)| (n, v == now, to(v.clone()))).collect::<Vec<_>>());
            } else {
                let widest = options.iter().map(|o| l.ui.p.measure(&o.0, 13.0, 600)).fold(0.0, f32::max);
                let (module, key) = here();
                l.select(&s.title, about, &ext::value(now), widest, Menu::Setting(module, key));
            }
        }
        Control::Number | Control::Text => {
            if l.ui.st.editing == Some(here()) {
                l.keep = true;
                return l.field(&s.title, about, Field::Module, "");
            }
            let (module, key) = here();
            let mut label = ext::value(now);
            if label.chars().count() > 28 {
                label = label.chars().take(27).chain(['…']).collect();
            }
            l.button(&s.title, about, if label.is_empty() { tr("Choose") } else { &label }, Act::EditSetting(module, key));
        }
    }
}

fn shortcut(l: &mut List, module: &str, id: &str, s: &ShortcutStatus) {
    let hearing = l.ui.st.hearing.as_ref().filter(|h| h.module == module && h.id == id);
    let taken = match &s.by {
        Some(name) => tr("{} has these keys").replace("{}", name),
        None => tr("Another program has these keys").into(),
    };
    let (sub, label) = match hearing {
        Some(h) => (if h.unfit { tr("These keys cannot be used").to_string() } else { String::new() }, tr("Press the keys…")),
        None => (if s.state == ShortcutState::Taken { taken } else { String::new() }, s.keys.as_deref().unwrap_or(tr("No keys"))),
    };
    l.keep = hearing.is_some();
    l.button(&s.title, &sub, label, Act::Open(What::Menu(Menu::Shortcut(module.into(), id.into()))));
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

fn accent(l: &mut List) {
    let st = l.ui.st;
    let cur = st.cfg.look.accent.clone();
    l.also = format!("{} {}", tr("Automatic"), tr("As in Windows"));
    let Some(q) = l.row(tr("Accent"), tr("Automatic follows the wallpaper"), 321.0) else { return };
    let c = l.ui.c;
    let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
    let mut x = q.right();
    for hex in choices.iter().rev() {
        let r = rect(x - 28.0, q.cy() - 13.0, 26.0, 26.0);
        x -= 31.0;
        let letter = match *hex {
            "" => "A",
            "windows" => "W",
            _ => "",
        };
        let own = st.look.accent.filter(|_| *hex == "windows").map(|c| smooth_core::color::readable(smooth_core::color::rgb(c)));
        let col = own.or(smooth_core::color::Color::parse(hex)).unwrap_or(st.accent);
        l.ui.p.circle(r.cx(), r.cy(), 10.0, col);
        if !letter.is_empty() {
            l.ui.center(letter, r, 11.0, 600, smooth_core::color::rgb(0x101014));
        }
        if *hex == cur {
            l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1.0, c.text, c.text);
        }
        let v = hex.to_string();
        let name = match *hex {
            "" => tr("Automatic"),
            "windows" => tr("As in Windows"),
            _ => hex,
        };
        l.ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
    }
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}
