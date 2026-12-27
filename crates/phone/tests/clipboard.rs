//! The real clipboard code, on a window station of its own. Each has a clipboard, so that of the person is not touched. Alone in
//! this program, because the whole process moves there.

use mantel_phone::clip::{Board, Clip, Windows};
use windows::core::PCWSTR;
use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows::Win32::System::StationsAndDesktops::*;

#[test]
fn text_goes_through_the_clipboard_of_another_station() {
    // SAFETY: nothing else runs in this process that has windows, and the station lives as long as the process.
    unsafe {
        let before = GetProcessWindowStation().unwrap();
        let ours = CreateWindowStationW(PCWSTR::null(), 0, 0x37f, None).unwrap();
        SetProcessWindowStation(ours).unwrap();
        assert_ne!(GetProcessWindowStation().unwrap(), before);
        let desktop = CreateDesktopW(windows::core::w!("clip"), None, None, Default::default(), 0x1ff, None).unwrap();
        SetThreadDesktop(desktop).unwrap();
        assert!(IsClipboardFormatAvailable(13).is_err(), "a new station has nothing on its clipboard");
    }
    assert_eq!(Windows.read(), None);
    for (text, secret) in [("Second pier \u{1F6A2}\nat noon", false), ("made-up secret", true), ("again", false)] {
        assert!(Windows.write(&Clip { text: text.into(), secret }));
        assert_eq!(Windows.read(), Some(Clip { text: text.replace('\n', "\r\n"), secret }));
    }
}
