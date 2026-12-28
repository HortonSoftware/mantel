//! What each piece of glass shows. Views only read the state; clicking returns an `Act`.
pub mod bar;
pub mod cards;
pub mod clips;
pub mod home;
pub mod menu;
pub mod module;
pub mod quick;
pub mod settings;
pub mod start;
pub mod switcher;
pub mod welcome;
pub mod widgets;

use crate::state::*;
use crate::ui::{Ctx, Ui};
use smooth_compose::painter::Shared;

/// Parts of the state. A view is painted again only when one of its parts changed.
pub mod topic {
    pub const CLOCK: u32 = 1;
    pub const MEDIA: u32 = 1 << 1;
    pub const SOUND: u32 = 1 << 2;
    pub const NET: u32 = 1 << 3;
    pub const POWER: u32 = 1 << 4;
    pub const STATS: u32 = 1 << 5;
    pub const APPS: u32 = 1 << 6;
    pub const ICONS: u32 = 1 << 7;
    pub const NOTES: u32 = 1 << 8;
    pub const TRAY: u32 = 1 << 9;
    pub const WEATHER: u32 = 1 << 10;
    pub const AGENDA: u32 = 1 << 11;
    pub const LISTS: u32 = 1 << 12;
    pub const TIMER: u32 = 1 << 13;
    pub const SEARCH: u32 = 1 << 14;
    pub const LIMITS: u32 = 1 << 15;
    pub const GITHUB: u32 = 1 << 16;
    pub const SCREEN: u32 = 1 << 17;
    pub const WALL: u32 = 1 << 18;
    pub const EDIT: u32 = 1 << 19;
    pub const PRIVACY: u32 = 1 << 20;
    pub const PILL: u32 = 1 << 21;
    pub const VIEW: u32 = 1 << 22;
    pub const PLAYERS: u32 = 1 << 24;
    /// Which cards are out. No view shows that, but the window has to be there for them.
    pub const CARDS: u32 = 1 << 30;
    // What modules show, by where it is.
    pub const EXT_ISLANDS: u32 = 1 << 23;
    pub const EXT_PILL: u32 = 1 << 25;
    pub const EXT_PANELS: u32 = 1 << 26;
    pub const EXT_TABS: u32 = 1 << 27;
    pub const EXT_MENU: u32 = 1 << 28;
    pub const EXT_SETTINGS: u32 = 1 << 29;
    pub const ALL: u32 = u32::MAX;
}

/// What a surface is called, for those who cannot see it.
pub fn title(st: &State, w: &What) -> String {
    use smooth_core::i18n::tr;
    match w {
        What::Home => tr("Home").into(),
        What::Start => tr("Start").into(),
        What::Code => tr("Login code").into(),
        What::Clips => tr("Clipboard").into(),
        What::Shot => tr("Screenshot").into(),
        What::Quick(_) => tr("Quick settings").into(),
        What::Weather => tr("Weather").into(),
        What::Windows(id) => st.app_name(id),
        What::Carried(w) => st.wins.iter().find(|x| x.hwnd == *w).map_or(String::new(), |x| x.title.clone()),
        What::Settings(_) => tr("Settings").into(),
        What::Welcome(_) => smooth_core::APP.into(),
        What::Switcher => tr("Switch windows").into(),
        What::Menu(Menu::Uninstall(id)) => menu::question(st, id),
        What::Menu(_) => tr("Menu").into(),
        What::Module(_) | What::Grown => module::title(st, w),
        What::Tip(t) => t.clone(),
        What::Card(_) | What::ClearCards => tr("Notifications").into(),
        What::Island(i) | What::Widget(i) => settings::island_name(*i).into(),
    }
}

pub fn topics(w: &What) -> u32 {
    use smooth_core::config::Island as I;
    use topic::*;
    match w {
        What::Island(I::Pill) => PILL | MEDIA | TIMER | NOTES | ICONS | AGENDA | CLOCK | SOUND | LISTS | EXT_PILL,
        What::Island(I::Modules) | What::Widget(I::Modules) => EXT_ISLANDS | EXT_PANELS | ICONS,
        What::Module(_) => EXT_PANELS | ICONS | VIEW | EDIT,
        What::Grown => EXT_PILL | EXT_PANELS | ICONS | VIEW | EDIT,
        What::Island(I::Status) => CLOCK | NET | SOUND | POWER | WEATHER | PRIVACY,
        What::Island(I::Tray) => TRAY | ICONS,
        What::Island(I::ShowDesktop) => 0,
        What::Island(I::Apps) | What::Widget(I::Apps) => APPS | ICONS,
        What::Island(I::Memory | I::Cpu | I::Disk | I::Network) => STATS,
        What::Widget(I::Memory | I::Cpu | I::Disk | I::Network) => STATS | ICONS,
        What::Island(I::Ai) | What::Widget(I::Ai) => LIMITS | CLOCK,
        What::Island(I::Github) | What::Widget(I::Github) => GITHUB,
        What::Island(I::ScreenTime) | What::Widget(I::ScreenTime) => SCREEN | ICONS | VIEW,
        What::Island(I::Wallpaper) | What::Widget(I::Wallpaper) => WALL | ICONS,
        What::Widget(_) => VIEW,
        What::Home => MEDIA | TIMER | NOTES | ICONS | AGENDA | CLOCK | LISTS | EDIT | VIEW | EXT_TABS | EXT_MENU,
        What::Start => SEARCH | ICONS | APPS | EDIT | VIEW,
        What::Code => PILL | VIEW,
        What::Clips => LISTS | ICONS | EDIT | VIEW | CLOCK,
        What::Shot => PILL | LISTS | ICONS | VIEW,
        What::Switcher => VIEW | ICONS | EDIT,
        What::Quick(_) => SOUND | NET | POWER | TRAY | ICONS | VIEW | EDIT | TIMER,
        What::Weather => WEATHER,
        What::Windows(_) => APPS | ICONS | PLAYERS | MEDIA,
        What::Carried(_) => APPS | ICONS,
        What::Menu(Menu::Setting(..) | Menu::Shortcut(..)) => VIEW | EXT_SETTINGS,
        What::Menu(_) => VIEW | EXT_MENU | ICONS,
        What::Tip(_) | What::ClearCards => 0,
        What::Card(_) => ICONS,
        // The search finds what belongs to modules on every page.
        What::Settings(_) => VIEW | EDIT | ICONS | EXT_SETTINGS | EXT_MENU,
        What::Welcome(_) => VIEW | EDIT | ICONS,
    }
}

/// What a surface is, in two parts: the panel around the list, and the list in it. The month
/// in Home is in neither: opening it only makes the panel taller, painted in place.
pub struct Key {
    shell: String,
    content: String,
}

/// How much of a surface a change replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The same list: paint in place.
    InPlace,
    /// The same panel, another list in it: the chrome stays, only the list cross-fades.
    Content,
    /// Another panel: the whole page cross-fades.
    Page,
}

pub fn change(old: &Key, new: &Key) -> Change {
    if old.shell != new.shell {
        Change::Page
    } else if old.content != new.content {
        Change::Content
    } else {
        Change::InPlace
    }
}

pub fn key(st: &State, w: &What) -> Key {
    use smooth_core::config::Island as I;
    let (shell, content) = match w {
        What::Island(I::Pill) => (
            match st.pill() {
                Pill::Media => format!("m{}", st.track.as_ref().map_or("", |t| t.title.as_str())),
                Pill::Shot => format!("s{}", st.shot.map_or(0, |s| s.id)),
                p => format!("{p:?}"),
            },
            String::new(),
        ),
        What::Island(i) => (format!("{i:?}"), String::new()),
        What::Home => ("home".into(), format!("{:?}", st.tab)),
        What::Clips => ("clips".into(), format!("{:?}", st.sort)),
        // The results are chrome, not a list, and the panel changes size: a page change.
        What::Start => (format!("start{}", st.draft(Field::Search).is_empty()), String::new()),
        What::Settings(_) if settings::looking(st) => ("settings".into(), "found".into()),
        What::Settings(p) => ("settings".into(), format!("{p:?}")),
        What::Card(no) => (st.card(*no).map_or(String::new(), |c| format!("card{}{}{:?}", c.note.title, c.note.body, c.buttons())), String::new()),
        w => (format!("{w:?}"), String::new()),
    };
    Key { shell, content }
}

/// Size in units of the interface, before scaling.
pub fn size(st: &State, sh: &Shared, ctx: Ctx, w: &What) -> (f32, f32) {
    match w {
        What::Island(i) => bar::size(st, sh, ctx, *i),
        What::Home => home::size(st, ctx),
        What::Start => start::size(st, ctx),
        What::Code => bar::CODE_SIZE,
        What::Clips => clips::size(ctx),
        What::Shot => clips::shot_size(st),
        What::Switcher => switcher::size(st, ctx),
        What::Quick(q) => quick::size(st, ctx, *q),
        What::Widget(_) | What::Weather | What::Windows(_) => widgets::size(st, ctx, w),
        What::Module(_) | What::Grown => module::size(st, sh, ctx, w),
        What::Carried(_) => widgets::PREVIEW,
        What::Menu(m) => menu::size(st, sh, ctx, m),
        What::Tip(t) => (sh.measure(t, 12.5, 400, None).0.min(420.0).ceil() + 22.0 + if swatch(t).is_some() { 22.0 } else { 0.0 }, 30.0),
        What::Settings(_) => (settings::W.min(ctx.w - 24.0), settings::H.min(ctx.h - 90.0)),
        What::Welcome(_) => welcome::SIZE,
        What::Card(no) => cards::size(st, sh, *no),
        What::ClearCards => cards::clear_size(sh),
    }
}

/// Whether one simply takes the place of the other, as colours under a moving pointer do.
pub fn flows(a: &What, b: &What) -> bool {
    matches!((a, b), (What::Tip(a), What::Tip(b)) if swatch(a).is_some() && swatch(b).is_some())
}
/// A tip that names a colour shows it too.
fn swatch(t: &str) -> Option<smooth_core::color::Color> {
    t.starts_with('#').then(|| smooth_core::color::Color::parse(t)).flatten()
}

/// Corner radius of the glass.
pub fn radius(w: &What, h: f32) -> f32 {
    match w {
        What::Island(_) => (h / 2.0).min(24.0),
        What::Menu(_) => 18.0,
        What::Carried(_) => 15.0,
        What::Tip(_) => 11.0,
        What::ClearCards => h / 2.0,
        What::Widget(_) | What::Weather | What::Windows(_) | What::Module(_) | What::Grown | What::Card(_) => 24.0,
        _ => 28.0,
    }
}

pub fn draw(ui: &mut Ui, w: &What) {
    match w {
        What::Island(i) => bar::draw(ui, *i),
        What::Home => home::draw(ui),
        What::Start => start::draw(ui),
        What::Code => bar::code(ui),
        What::Clips => clips::draw(ui),
        What::Shot => clips::shot(ui),
        What::Switcher => switcher::draw(ui),
        What::Quick(q) => quick::draw(ui, *q),
        What::Widget(_) | What::Weather | What::Windows(_) | What::Carried(_) => widgets::draw(ui, w),
        What::Module(_) | What::Grown => module::draw(ui, w),
        What::Menu(m) => menu::draw(ui, m),
        What::Tip(t) => {
            let mut a = ui.p.area();
            if let Some(c) = swatch(t) {
                a.cut_left(9.0);
                ui.p.fill(a.cut_left(16.0).center(16.0, 16.0), 5.0, c);
            }
            ui.center(t, a.inset(6.0, 0.0), 12.5, 400, ui.c.text)
        }
        What::Settings(p) => settings::draw(ui, *p),
        What::Welcome(n) => welcome::draw(ui, *n),
        What::Card(no) => cards::draw(ui, *no),
        What::ClearCards => cards::clear(ui),
    }
}

/// The scrolled part, if `draw` declared one. The area is as wide as the window onto it.
pub fn body(ui: &mut Ui, w: &What) {
    match w {
        What::Home => home::body(ui),
        What::Start => start::body(ui),
        What::Clips => clips::body(ui),
        What::Quick(q) => quick::body(ui, *q),
        What::Settings(p) => settings::body(ui, *p),
        What::Module(_) | What::Grown => module::body(ui, w),
        What::Widget(_) | What::Weather | What::Windows(_) => widgets::body(ui, w),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Act, Claude};
    use windows::Win32::System::WinRT::*;

    #[test]
    fn a_trial_offers_nothing_that_outlives_it() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = smooth_compose::Gfx::new().unwrap();
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        // How often starting with Windows, Claude Code and the Claude app are offered.
        let offers = |st: &State| {
            let mut n = [0; 3];
            for w in [What::Welcome(0), What::Welcome(1), What::Welcome(2)].into_iter().chain(Page::ALL.map(What::Settings)) {
                gfx.offscreen(1000, 2000, 1.0, |p| {
                    let mut ui = Ui::new(p, st, Ctx { apps: 0, monitor: 0, w: 1000.0, h: 2000.0 });
                    draw(&mut ui, &w);
                    body(&mut ui, &w);
                    for s in &ui.out.spots {
                        match s.act {
                            Act::Autostart(_) => n[0] += 1,
                            Act::Claude(Claude::Code) => n[1] += 1,
                            Act::Claude(Claude::App) => n[2] += 1,
                            _ => {}
                        }
                    }
                })
                .unwrap();
            }
            n
        };
        st.found.claude = true;
        assert_eq!(offers(&st), [2, 1, 1]);
        st.tried = true;
        assert_eq!(offers(&st), [0, 0, 1]);
    }

    #[test]
    fn the_settings_find_what_is_on_any_page() {
        use windows::Win32::System::WinRT::*;
        let _queue = unsafe {
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = smooth_compose::Gfx::new().unwrap();
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.installed = true;
        st.desk = [(1, 0.0, true), (2, 1440.0, false)]
            .map(|(id, y, bar)| Screen { id, key: format!("k{id}"), model: format!("Model {id}"), main: bar, bar, at: smooth_core::rect(0.0, y, 2560.0, 1440.0) })
            .into();
        // The height of the list, and what can be pressed in it.
        let list = |st: &State, page: Page| {
            let mut found = (0.0, vec![]);
            gfx.offscreen(1000, 9000, 1.0, |p| {
                let mut ui = Ui::new(p, st, Ctx { apps: 0, monitor: 0, w: 1000.0, h: 9000.0 });
                draw(&mut ui, &What::Settings(page));
                found.0 = ui.out.body.map_or(0.0, |b| b.1);
                ui.out.spots.clear();
                if found.0 > 0.0 {
                    body(&mut ui, &What::Settings(page));
                }
                found.1 = ui.out.spots.iter().map(|s| format!("{} {}", s.detail, s.label)).collect();
            })
            .unwrap();
            found
        };
        let all: Vec<_> = Page::ALL.iter().flat_map(|p| list(&st, *p).1).collect();
        let mut find = |q: &str| {
            st.drafts.insert(Field::Settings, smooth_core::edit::TextBox::new(q));
            list(&st, Page::General)
        };
        for (q, what) in [
            ("auto-hide", "Hide by itself"),
            ("DARK", "Theme"),
            ("model 2", "Model 2"),
            ("font", "Typeface"),
            ("colour", "As in Windows"),
            ("color", "As in Windows"),
            ("start with", "Start with Windows"),
            ("bar position", "Place on the screen"),
            ("fahrenheit", "Units"),
            ("update", "Look for new versions"),
        ] {
            let (h, spots) = find(q);
            assert!(h > 0.0 && spots.iter().any(|s| s.contains(what)), "{q}: {spots:?}");
            assert!(spots.len() < all.len() / 2, "{q} finds too much: {}", spots.len());
        }
        assert_eq!(find("no such thing"), (0.0, vec![]));
        assert_eq!(find("  ").1, list(&State::new(Default::default(), look), Page::General).1, "nothing to look for is the page itself");
        // Whatever stands on a page is found by its own words.
        for words in all.iter().filter(|w| !w.contains(['#', '×'])) {
            let q = words.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
            assert!(find(&q).1.contains(words), "{words}");
        }
    }

    #[test]
    fn only_the_list_changes_under_the_same_chrome() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let home = key(&st, &What::Home);
        st.tab = Tab::Todo;
        let todo = key(&st, &What::Home);
        assert_eq!(change(&home, &todo), Change::Content);
        st.cfg.home.month = false;
        assert_eq!(change(&todo, &key(&st, &What::Home)), Change::InPlace);
        assert_eq!(change(&key(&st, &What::Settings(Page::General)), &key(&st, &What::Settings(Page::Look))), Change::Content);
        let clips = key(&st, &What::Clips);
        st.sort = smooth_core::stash::Sort::Pictures;
        assert_eq!(change(&clips, &key(&st, &What::Clips)), Change::Content);
        assert_eq!(change(&key(&st, &What::Quick(Quick::Main)), &key(&st, &What::Quick(Quick::Wifi))), Change::Page);
        assert_eq!(change(&key(&st, &What::Welcome(0)), &key(&st, &What::Welcome(1))), Change::Page);
        assert_eq!(change(&home, &key(&st, &What::Settings(Page::General))), Change::Page);
    }
}
