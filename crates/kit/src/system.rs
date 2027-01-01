//! What Windows says about looks, and what a thread needs before it can draw.
use crate::tokens::{Contrast, Tokens};
use mantel_protocol::look::{Accent, Look, Theme};
use smooth_motion::Motion;
use smooth_shapes::color::{rgb, vivid, Color};
use std::cell::Cell;
use std::sync::Once;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::System::DispatcherQueueController;
use windows::Win32::Graphics::Gdi::{GetSysColor, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, SYS_COLOR_INDEX};
use windows::Win32::System::Com::{CoIncrementMTAUsage, CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, SystemParametersInfoW, TranslateMessage, MSG, PM_REMOVE, QS_ALLINPUT, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};
use windows::UI::ViewManagement::{UIColorType, UISettings};

thread_local! {
    static READY: Cell<bool> = const { Cell::new(false) };
}

/// The thread may draw for as long as this is there. Keep it until everything that was drawn with is gone: make it first, or let it be
/// the last field.
#[must_use = "the thread is taken down again when this is dropped"]
pub struct Drawing {
    /// Nothing for the second one of a thread; the first one does it all.
    queue: Option<DispatcherQueueController>,
}

/// Call before `Gfx::new`. The compositor wants a dispatcher queue, and that has to live as long as whatever it draws.
pub fn prepare_thread() -> Result<Drawing> {
    if READY.get() {
        return Ok(Drawing { queue: None });
    }
    // Without a thread that uses COM, Windows unloads what draws, and the `windows` crate goes on using what it remembers of it. Then the
    // second window of a program ends it. So COM stays for as long as the program runs.
    static STAYS: Once = Once::new();
    STAYS.call_once(|| {
        // SAFETY: never taken back, on purpose.
        let _ = unsafe { CoIncrementMTAUsage() };
    });
    unsafe {
        // It may have been done already, one way or the other; both will do.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let o = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE };
        let queue = Some(CreateDispatcherQueueController(o)?);
        READY.set(true);
        Ok(Drawing { queue })
    }
}
impl Drop for Drawing {
    /// If the thread just ended, Windows would still find work in the queue while the thread is being taken apart, and end the whole
    /// program. So the queue is closed while the thread can still do that work.
    fn drop(&mut self) {
        let Some(queue) = self.queue.take() else { return };
        if let Ok(done) = queue.ShutdownQueueAsync() {
            let started = Instant::now();
            let mut m = MSG::default();
            // Zero: still at it.
            while done.Status().is_ok_and(|s| s.0 == 0) && started.elapsed() < Duration::from_secs(3) {
                // SAFETY: the messages of this thread, on this thread.
                unsafe {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                    MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT);
                }
            }
        }
        READY.set(false);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Looks {
    pub dark: bool,
    pub accent: Color,
    pub contrast: Option<Contrast>,
    pub text_scale: f32,
    /// "Animation effects" is on.
    pub movement: bool,
    /// "Transparency effects" is on.
    pub glass: bool,
    /// How round corners are, from 0 to 100. Windows has no such setting, so without a bar they are round.
    pub corners: u8,
}

impl Looks {
    /// The same as the bar, as far as it says. The size of text and a contrast theme are up to Windows alone.
    pub fn like(self, bar: &Look) -> Looks {
        let Accent([r, g, b]) = bar.accent;
        let accent = rgb(u32::from_be_bytes([0, r, g, b]));
        Looks { dark: bar.theme == Theme::Dark, accent, movement: !bar.reduced_motion, glass: bar.transparency, corners: bar.corners, ..self }
    }
    pub fn tokens(&self) -> Tokens {
        let motion = Motion { reduced: !self.movement, ..Motion::default() };
        let t = Tokens { motion, corners: self.corners.min(100), ..Tokens::new(self.dark, self.accent) }.with_text_scale(self.text_scale);
        self.contrast.map_or(t, |c| t.with_contrast(c))
    }
}

/// The settings of Windows, and word when they change.
pub struct System {
    settings: UISettings,
}
impl System {
    pub fn new() -> Result<System> {
        Ok(System { settings: UISettings::new()? })
    }
    /// What cannot be found out is taken to be as in a new Windows.
    pub fn looks(&self) -> Looks {
        let s = &self.settings;
        let color = |c: UIColorType| s.GetColorValue(c).map(|c| Color { r: c.R as f32 / 255.0, g: c.G as f32 / 255.0, b: c.B as f32 / 255.0, a: 1.0 });
        Looks {
            dark: color(UIColorType::Background).is_ok_and(|c| c.luminance() < 0.5),
            accent: vivid(color(UIColorType::Accent).unwrap_or(rgb(0x0078d4))),
            contrast: contrast(),
            text_scale: s.TextScaleFactor().unwrap_or(1.0) as f32,
            movement: s.AnimationsEnabled().unwrap_or(true),
            glass: s.AdvancedEffectsEnabled().unwrap_or(true),
            corners: 100,
        }
    }
    /// The same with what the bar says of itself on top, if there is one.
    pub fn looks_with(&self, bar: Option<&Look>) -> Looks {
        let windows = self.looks();
        bar.map_or(windows, |b| windows.like(b))
    }
    /// `told` is called on a thread of Windows. A contrast theme also changes the colours.
    pub fn on_change(&self, told: impl Fn() + Send + Clone + 'static) -> Result<()> {
        let (a, b, c) = (told.clone(), told.clone(), told);
        self.settings.TextScaleFactorChanged(&TypedEventHandler::new(move |_, _| {
            a();
            Ok(())
        }))?;
        self.settings.ColorValuesChanged(&TypedEventHandler::new(move |_, _| {
            b();
            Ok(())
        }))?;
        self.settings.AdvancedEffectsEnabledChanged(&TypedEventHandler::new(move |_, _| {
            c();
            Ok(())
        }))?;
        Ok(())
    }
}

fn contrast() -> Option<Contrast> {
    unsafe {
        let mut h = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, h.cbSize, Some(&mut h as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).ok()?;
        if !h.dwFlags.contains(HCF_HIGHCONTRASTON) {
            return None;
        }
        // 0x00bbggrr
        let c = |i: SYS_COLOR_INDEX| {
            let v = GetSysColor(i);
            rgb((v & 0xff) << 16 | (v & 0xff00) | (v >> 16) & 0xff)
        };
        Some(Contrast { text: c(COLOR_WINDOWTEXT), window: c(COLOR_WINDOW), highlight: c(COLOR_HIGHLIGHT), on_highlight: c(COLOR_HIGHLIGHTTEXT), disabled: c(COLOR_GRAYTEXT) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_follow_the_bar_but_keep_what_only_windows_says() {
        let c = rgb(0);
        let contrast = Some(Contrast { text: c, window: c, highlight: c, on_highlight: c, disabled: c });
        let windows = Looks { dark: false, accent: rgb(0x0078d4), contrast, text_scale: 1.5, movement: true, glass: true, corners: 100 };
        let bar = Look { theme: Theme::Dark, accent: Accent([0xff, 0xb4, 0x54]), reduced_motion: true, transparency: false, corners: 30 };
        assert_eq!(windows.like(&bar), Looks { dark: true, accent: rgb(0xffb454), contrast, text_scale: 1.5, movement: false, glass: false, corners: 30 });
        assert_eq!((windows.tokens().corners, windows.like(&bar).tokens().corners), (100, 30));
    }
}
