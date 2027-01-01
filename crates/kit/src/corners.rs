//! How round whole windows are. Windows rounds the frame of a window itself, and knows only three shapes for it. So every amount that the
//! person may choose becomes one of these, for our windows and for those of other programs alike.
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::*;

/// The shape for an amount from 0 to 100, and its radius before scaling. What is drawn to match the frame has that radius too.
pub fn shape(corners: u8) -> (DWM_WINDOW_CORNER_PREFERENCE, f32) {
    match corners {
        0 => (DWMWCP_DONOTROUND, 0.0),
        1..=50 => (DWMWCP_ROUNDSMALL, 4.0),
        _ => (DWMWCP_ROUND, 8.0),
    }
}
/// Gives a window that shape, also one of another program. It waits for nobody.
pub fn give(w: HWND, corners: u8) {
    let how = shape(corners).0;
    // SAFETY: the value lives through the call and is as large as is said. Older versions of Windows do not know it and show square corners.
    let _ = unsafe { DwmSetWindowAttribute(w, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const how).cast(), size_of_val(&how) as u32) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_amount_is_one_of_the_three_shapes_of_windows() {
        for (corners, want) in [(0, (DWMWCP_DONOTROUND, 0.0)), (1, (DWMWCP_ROUNDSMALL, 4.0)), (50, (DWMWCP_ROUNDSMALL, 4.0)), (51, (DWMWCP_ROUND, 8.0)), (100, (DWMWCP_ROUND, 8.0))] {
            assert_eq!(shape(corners), want, "{corners}");
        }
    }
}
