//! A notification card: the picture of who sent it, the words, the cross, and below them the buttons of a module.
use super::module::{button_places, notice_buttons, sender};
use crate::state::*;
use crate::surface::Place;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_compose::{Align, TextStyle};
use smooth_core::i18n::{pair, rtl, tr};
use smooth_core::{rect, Rect};

/// As wide as the panel of a module.
pub const W: f32 = 372.0;
/// The most buttons a notice has.
pub const BUTTONS: usize = 3;
/// With one line below the title, what a second one adds, and what buttons add.
const H: f32 = 62.0;
const LINE: f32 = 16.0;
const MORE: f32 = 32.0;
/// Where the words begin, and how wide they get beside the cross.
const LEFT: f32 = 62.0;
const TEXT: f32 = W - LEFT - 46.0;
const BODY_SIZE: f32 = 12.5;
/// The sign that it leads somewhere, with the gap before it.
const SIGN: f32 = 16.0;

/// The numbers of the places, in the order they are drawn in.
pub const BODY: Place = Place::Chrome(0);
pub const CLOSE: Place = Place::Chrome(1);
pub fn button(i: usize) -> Place {
    Place::Chrome(2 + i)
}

/// The size of a card and the places on it, in units of the interface.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub no: u64,
    pub h: f32,
    pub close: Rect,
    pub buttons: Vec<Rect>,
}

/// Its words below the title, without empty lines.
fn words(c: &Card) -> String {
    let body: Vec<&str> = c.note.body.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if body.is_empty() && !c.note.title.is_empty() {
        return c.note.app.clone();
    }
    body.join("\n")
}
fn two_lines(sh: &Shared, words: &str) -> bool {
    sh.measure(words, BODY_SIZE, 400, Some(TEXT)).1 > sh.measure("x", BODY_SIZE, 400, None).1 * 1.5
}

/// Where all of it really is, also in a language that is read from right to left.
pub fn face(sh: &Shared, c: &Card) -> Face {
    let f = plan(sh, c);
    if rtl() {
        Face { close: f.close.mirror(W), buttons: f.buttons.iter().map(|r| r.mirror(W)).collect(), ..f }
    } else {
        f
    }
}
/// The same, counted from the side where one begins to read.
fn plan(sh: &Shared, c: &Card) -> Face {
    let text = H + if two_lines(sh, &words(c)) { LINE } else { 0.0 };
    let extra = || {
        let label = c.extra()?.0;
        let at = buttons_at(text);
        Some(vec![rect(at.x, at.y, (sh.measure(&label, BODY_SIZE, 600, None).0.ceil() + 26.0).min(at.w), at.h)])
    };
    let buttons = c.notice.as_ref().map(|n| button_places(sh, n, buttons_at(text), W - LEFT - 14.0)).or_else(extra).unwrap_or_default();
    Face { no: c.no, h: text + if buttons.is_empty() { 0.0 } else { MORE }, close: rect(W - 40.0, (H - 28.0) / 2.0, 28.0, 28.0), buttons }
}
fn buttons_at(text: f32) -> Rect {
    rect(LEFT, text - 6.0, W - LEFT - 14.0, 26.0)
}
pub fn size(st: &State, sh: &Shared, no: u64) -> (f32, f32) {
    (W, st.card(no).map_or(H, |c| face(sh, c).h))
}

/// A right click on it leads to a menu about whoever sent it, if that is not us.
pub fn about(st: &State, n: &smooth_platform::notify::Note, flash: bool) -> Option<Act> {
    (!n.aumid.is_empty()).then(|| Act::Open(What::Menu(Menu::Sender(st.sender(n), flash))))
}
/// The downloaded file it tells about, in the list of what was copied.
fn offered(st: &State, c: &Card) -> Option<u64> {
    let To::File(p) = &c.to else { return None };
    st.stash.items.iter().find(|i| matches!(&i.kind, smooth_core::stash::StashKind::Files(f) if f[..] == [p.clone()])).map(|i| i.id)
}

pub fn draw(ui: &mut Ui, no: u64) {
    let (st, c, sh) = (ui.st, ui.c, ui.p.shared());
    let Some(card) = st.card(no) else { return };
    let (n, f, words) = (&card.note, plan(sh, card), words(card));
    let two = two_lines(sh, &words);
    let text = H + if two { LINE } else { 0.0 };
    let title = if n.title.is_empty() { &n.app } else { &n.title };
    let from = n.whole_sender();
    let all = [from.as_str(), title, &n.body].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". ");
    let a = ui.p.area();
    let s = ui.spot(a, &all, super::radius(st, &What::Card(no), (a.w, a.h)), Act::Card(no, Tap::Open));
    s.alt = about(st, n, card.to == To::Flash).unwrap_or(Act::None);
    s.take = offered(st, card);
    s.detail = match (&card.to, &card.notice) {
        (To::Notice(at), Some(n)) => st.opens(at, n),
        _ => String::new(),
    };

    let icon = rect(15.0, 0.0, 34.0, H).center(34.0, 34.0);
    match (&card.notice, smooth_core::color::Color::parse(&n.body)) {
        (Some(_), _) if matches!(card.to, To::Meet(_)) => super::welcome::mark(ui, icon.center(26.0, 26.0)),
        (Some(n), _) => sender(ui, n, icon),
        _ if matches!(card.to, To::File(_)) => {
            let To::File(p) = &card.to else { return };
            ui.picture(&IconRef::File(p.clone()), icon.center(32.0, 32.0))
        }
        _ if !n.aumid.is_empty() || n.face.is_some() => ui.sender(n, icon),
        (_, Some(picked)) => ui.p.fill(icon.center(30.0, 30.0), 9.0, picked),
        _ if n.app == smooth_core::APP => super::welcome::mark(ui, icon.center(26.0, 26.0)),
        _ => ui.p.icon(g::BELL, icon, 20.0, c.dim),
    }
    // The icon of a module does not say which app it speaks for.
    let from = if matches!(card.to, To::Notice(_)) && !n.body.is_empty() { ui.p.measure(&n.app, 11.5, 400).ceil().min(110.0) + 2.0 } else { 0.0 };
    // A small sign says that a click opens something.
    let sign = if st.card_leads(card) { SIGN } else { 0.0 };
    let beside = from + sign;
    ui.headline(title, n.source.as_deref(), rect(LEFT, 11.0, if beside > 0.0 { TEXT - beside - 10.0 } else { TEXT }, 20.0), 13.5);
    if sign > 0.0 {
        ui.p.icon(g::OPENS, rect(LEFT + TEXT - from - if from > 0.0 { 16.0 } else { 11.0 }, 15.5, 11.0, 11.0), 10.5, c.faint);
    }
    if from > 0.0 {
        ui.right(&n.app, rect(LEFT + TEXT - from, 11.0, from, 20.0), 11.5, 400, c.faint);
    }
    let body = rect(LEFT, 31.0, TEXT, if two { 18.0 + LINE } else { 18.0 });
    if two {
        ui.p.text(&words, body, TextStyle { size: BODY_SIZE, weight: 400, align: Align::Left, color: c.dim, wrap: true });
    } else {
        ui.text(&words, body, BODY_SIZE, 400, c.dim);
    }
    ui.icon_button(f.close, g::CLOSE, tr("Dismiss"), Act::Card(no, Tap::Dismiss));
    if let (Some((label, name, _)), Some(r)) = (card.extra(), f.buttons.first()) {
        ui.p.fill(*r, r.h / 2.0, c.track);
        ui.center(&label, *r, BODY_SIZE, 600, c.text);
        ui.spot(*r, &pair(name, title), r.h / 2.0, Act::Card(no, Tap::Button(0)));
        return;
    }
    let at = match &card.to {
        To::Notice(at) => at.clone(),
        To::Meet(module) => smooth_core::ext::at(module, ""),
        _ => return,
    };
    if let Some(n) = &card.notice {
        let first = ui.out.spots.len();
        notice_buttons(ui, sh, &at, n, buttons_at(text), W - LEFT - 14.0);
        // Pressed here, they are done with the card too.
        for (i, s) in ui.out.spots[first..].iter_mut().enumerate() {
            s.act = Act::Card(no, Tap::Button(i));
        }
    }
}

/// The button beyond the open stack that takes all of it down.
pub fn clear_size(sh: &Shared) -> (f32, f32) {
    (sh.measure(tr("Clear everything"), BODY_SIZE, 600, None).0.ceil() + 32.0, 32.0)
}
pub fn clear(ui: &mut Ui) {
    let a = ui.p.area();
    // The stack answers the click itself.
    ui.spot(a, tr("Clear everything"), a.h / 2.0, Act::None);
    ui.center(tr("Clear everything"), a, BODY_SIZE, 600, ui.c.text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use smooth_core::ext::{at, read, News};
    use windows::Win32::System::WinRT::*;

    #[test]
    fn what_the_bar_itself_says_has_one_button_at_most() {
        let easel = crate::ui::tests::Easel::new();
        let mut st = crate::ui::tests::state();
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let note = |body: &str| {
            let app = smooth_core::APP.to_string();
            smooth_platform::notify::Note { id: 0, app, aumid: String::new(), title: "Harbour".into(), body: body.into(), at: 5, face: None, click: None, source: None, tray: None, asks: false }
        };
        let all = [(To::Timer(false), 1), (To::Event(Some("https://meet.example/a".into())), 1), (To::Event(None), 0), (To::File(r"C:\Pier\plan.pdf".into()), 1), (To::Sender, 0)];
        for (to, buttons) in all {
            let no = st.show_card(note("Berth 4"), to.clone());
            let f = face(&sh, st.card(no).unwrap());
            assert_eq!((f.buttons.len(), st.card(no).unwrap().labels().len()), (buttons, buttons), "{to:?}");
            let out = easel.draw(&st, Ctx { apps: 0, monitor: 0, w: 1000.0, h: 900.0 }, (W, f.h), |ui| draw(ui, no));
            assert_eq!(out.spots.len(), 2 + buttons, "{to:?}");
            assert!(out.spots[1].r == f.close && out.spots[2..].iter().map(|s| s.r).eq(f.buttons.iter().copied()));
            assert!(f.buttons.iter().all(|r| r.bottom() < f.h && r.right() < W - 13.0));
        }
    }

    #[test]
    fn a_card_has_room_for_its_words_and_its_buttons() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = smooth_compose::Gfx::new().unwrap();
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
        let long = "A label that is much longer than there is room for";
        let button = |label: &str| json!({ "label": label, "icon": { "glyph": "check" }, "action": { "command": "do" } });
        let notice = |text: &str, buttons: serde_json::Value| json!({ "item": "notice", "source": "Mail", "title": "Harbour plan", "text": text, "time": 1000, "buttons": buttons, "dismiss": { "command": "hide" } });
        let much = "Words that go on and on, so that they need more than the two lines there are for them on a card, whatever else is on it.";
        let items = json!({ "a": notice(much, json!([button(long), button(long), button(long)])), "b": notice("Short", json!([button("Reply")])), "c": notice("Short", json!([])), "d": notice("One\n\nTwo", json!([])) });
        st.ext.hear(News::Items("demo".into(), read(&items)));
        st.gather();
        for (id, h, buttons) in [("a", H + LINE + MORE, 3), ("b", H + MORE, 1), ("c", H, 0), ("d", H + LINE, 0)] {
            let to = To::Notice(at("demo", id));
            let note = as_note(st.notice(&at("demo", id)).unwrap());
            let no = st.show_card(note, to);
            let f = face(&gfx.shared, st.card(no).unwrap());
            assert_eq!((f.h, f.buttons.len()), (h, buttons), "{id}");
            let mut spots = vec![];
            gfx.offscreen(W as u32, h as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, Ctx { apps: 0, monitor: 0, w: 1000.0, h: 900.0 });
                draw(&mut ui, no);
                spots = ui.out.spots;
            })
            .unwrap();
            // The stack finds the parts of a card by these numbers and places.
            let of = |p: Place| if let Place::Chrome(i) = p { &spots[i] } else { unreachable!() };
            assert_eq!(spots.len(), 2 + buttons, "{id}");
            assert!(matches!(of(BODY).act, Act::Card(n, Tap::Open) if n == no));
            assert!(matches!(of(CLOSE).act, Act::Card(n, Tap::Dismiss) if n == no) && of(CLOSE).r == f.close);
            for i in 0..buttons {
                let s = of(super::button(i));
                assert!(matches!(s.act, Act::Card(n, Tap::Button(k)) if n == no && k == i) && s.r == f.buttons[i], "{id} {i}");
                assert!(s.r.x >= LEFT && s.r.right() <= W - 13.0 && s.r.bottom() < h, "{:?}", s.r);
            }
        }
    }
}
