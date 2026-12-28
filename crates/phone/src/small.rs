//! Small pictures for the phone: the cover of a song, and those of saved pictures and recordings. Windows reads and writes them.

use crate::talk::SMALL;
use mantel_protocol::files::{on_drive, File, FileKind};
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STATFLAG_NONAME, STREAM_SEEK_SET};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::SHCreateMemStream;

/// A thread that uses the things of Windows below. It ends with this, after all of them.
pub struct Apartment(bool);
impl Apartment {
    pub fn enter() -> Apartment {
        // SAFETY: matched below, on the same thread.
        Apartment(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    }
}

/// How large a picture gets that has to fit. Never larger than it is.
fn fit(w: u32, h: u32) -> (u32, u32) {
    let k = (f64::from(SMALL) / f64::from(w.max(h).max(1))).min(1.0);
    let of = |n: u32| ((f64::from(n) * k).round() as u32).clamp(1, SMALL);
    (of(w), of(h))
}

/// Of a saved file: from the small picture that its module keeps, or from the picture itself. None: there is none.
pub fn of_file(f: &File, most: usize) -> Option<Vec<u8>> {
    let read = |path: &str| {
        let path = Path::new(path);
        if !on_drive(path) {
            return None;
        }
        // SAFETY: plain calls of COM on objects that live through them.
        unsafe {
            let make = factory().ok()?;
            let d = make.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
            jpeg(&make, &d, most).ok()?
        }
    };
    f.thumb.as_deref().and_then(read).or_else(|| (f.kind == FileKind::Picture).then(|| read(&f.path))?)
}
/// Of a picture in memory.
pub fn of_bytes(bytes: &[u8], most: usize) -> Option<Vec<u8>> {
    // SAFETY: the bytes live longer than all that reads them.
    unsafe {
        let make = factory().ok()?;
        let s = make.CreateStream().ok()?;
        s.InitializeFromMemory(bytes).ok()?;
        let d = make.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        jpeg(&make, &d, most).ok()?
    }
}

unsafe fn factory() -> Result<IWICImagingFactory> {
    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
}

/// None: it does not get small enough.
unsafe fn jpeg(make: &IWICImagingFactory, from: &IWICBitmapDecoder, most: usize) -> Result<Option<Vec<u8>>> {
    let frame = from.GetFrame(0)?;
    let (mut w, mut h) = (0, 0);
    frame.GetSize(&mut w, &mut h)?;
    let (w, h) = fit(w, h);
    // Scaled first, so that a large file is never in memory as a whole if its format allows that.
    let scaled = make.CreateBitmapScaler()?;
    scaled.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
    // What is clear becomes black, which is what multiplied colours are without the rest.
    let flat = make.CreateFormatConverter()?;
    flat.Initialize(&scaled, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
    let mut four = vec![0; w as usize * 4 * h as usize];
    flat.CopyPixels(std::ptr::null(), w * 4, &mut four)?;
    let three: Vec<u8> = four.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    for quality in [0.85, 0.7, 0.5, 0.3] {
        let out = encode(make, &three, w, h, quality)?;
        if out.len() <= most {
            return Ok(Some(out));
        }
    }
    Ok(None)
}
unsafe fn encode(make: &IWICImagingFactory, bgr: &[u8], w: u32, h: u32, quality: f32) -> Result<Vec<u8>> {
    let to = SHCreateMemStream(None).ok_or_else(Error::empty)?;
    let e = make.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
    e.Initialize(&to, WICBitmapEncoderNoCache)?;
    let (mut frame, mut options): (Option<IWICBitmapFrameEncode>, Option<IPropertyBag2>) = (None, None);
    e.CreateNewFrame(&mut frame, &mut options)?;
    let frame = frame.ok_or_else(Error::empty)?;
    if let Some(o) = &options {
        let mut name: Vec<u16> = "ImageQuality".encode_utf16().chain([0]).collect();
        o.Write(1, &PROPBAG2 { pstrName: PWSTR(name.as_mut_ptr()), ..PROPBAG2::default() }, &VARIANT::from(quality))?;
    }
    frame.Initialize(options.as_ref())?;
    frame.SetSize(w, h)?;
    let mut format = GUID_WICPixelFormat24bppBGR;
    frame.SetPixelFormat(&mut format)?;
    if format != GUID_WICPixelFormat24bppBGR {
        return Err(Error::empty());
    }
    frame.WritePixels(h, w * 3, bgr)?;
    frame.Commit()?;
    e.Commit()?;
    let mut stat = Default::default();
    to.Stat(&mut stat, STATFLAG_NONAME)?;
    to.Seek(0, STREAM_SEEK_SET, None)?;
    let mut out = vec![0; stat.cbSize as usize];
    let mut n = 0;
    to.Read(out.as_mut_ptr().cast(), out.len() as u32, Some(&mut n)).ok()?;
    out.truncate(n as usize);
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A picture of colours that hardly get smaller.
    pub fn bmp(w: u32, h: u32) -> Vec<u8> {
        let mut out = b"BM".to_vec();
        for v in [54 + w * h * 4, 0, 54, 40, w, h, 32 << 16 | 1, 0, w * h * 4, 0, 0, 0, 0] {
            out.extend(v.to_le_bytes());
        }
        let mut n = 7u32;
        for _ in 0..w * h {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            out.extend((n >> 8 | 0xff00_0000).to_le_bytes());
        }
        out
    }
    pub fn size(jpeg: &[u8]) -> (u32, u32) {
        // SAFETY: as in `of_bytes`.
        unsafe {
            let make = factory().unwrap();
            let s = make.CreateStream().unwrap();
            s.InitializeFromMemory(jpeg).unwrap();
            let d = make.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).unwrap();
            let (mut w, mut h) = (0, 0);
            d.GetFrame(0).unwrap().GetSize(&mut w, &mut h).unwrap();
            (w, h)
        }
    }

    #[test]
    fn pictures_get_small_enough_and_no_larger_than_they_are() {
        let _here = Apartment::enter();
        let large = of_bytes(&bmp(1200, 600), 200_000).unwrap();
        assert!(large.starts_with(&[0xff, 0xd8]) && large.len() <= 200_000);
        assert_eq!(size(&large), (512, 256));
        let less = of_bytes(&bmp(1200, 600), large.len() - 1).unwrap();
        assert!(less.len() < large.len());
        assert_eq!(size(&of_bytes(&bmp(20, 10), 60_000).unwrap()), (20, 10));
        assert_eq!((of_bytes(b"no picture", 60_000), of_bytes(&bmp(600, 600), 100)), (None, None));
        assert_eq!((fit(10_000, 1), fit(0, 0)), ((512, 1), (1, 1)));
    }

    #[test]
    fn a_saved_file_is_seen_by_its_small_picture_or_itself() {
        let _here = Apartment::enter();
        let dir = std::env::temp_dir().join(format!("mantel-phone-small-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (one, two) = (dir.join("one.bmp"), dir.join("two.bmp"));
        std::fs::write(&one, bmp(40, 20)).unwrap();
        std::fs::write(&two, bmp(8, 8)).unwrap();
        let text = |p: &Path| p.to_str().unwrap().to_string();
        let mut f = File { id: 1, kind: FileKind::Picture, path: text(&one), thumb: Some(text(&two)), name: "a".into(), time: 1, width: 40, height: 20, bytes: 1, seconds: None };
        assert_eq!(size(&of_file(&f, 200_000).unwrap()), (8, 8));
        f.thumb = Some(text(&dir.join("gone.jpg")));
        assert_eq!(size(&of_file(&f, 200_000).unwrap()), (40, 20));
        // A recording is not read as a picture, and nothing is read from a network.
        f.kind = FileKind::Video;
        assert_eq!(of_file(&f, 200_000), None);
        (f.kind, f.path) = (FileKind::Picture, r"\\host.invalid\share\a.png".into());
        assert_eq!(of_file(&f, 200_000), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
