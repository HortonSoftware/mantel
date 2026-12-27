//! PNG files, written and read by Windows. They have pixels and nothing else: no place, program or time.
use crate::shots::Picture;
use windows::core::*;
use windows::Win32::Foundation::{E_INVALIDARG, GENERIC_READ, HGLOBAL};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IStream, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STATFLAG_NONAME, STATSTG};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};

fn factory() -> Result<IWICImagingFactory> {
    unsafe {
        // A thread that has been set up already stays as it is.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
    }
}

pub fn encode(p: &Picture) -> Result<Vec<u8>> {
    // Without the fourth byte, which says nothing here and makes the file larger.
    let rgb: Vec<u8> = p.bgra.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
    unsafe { file(&factory()?, &GUID_ContainerFormatPng, p.w, p.h, &rgb) }
}
unsafe fn file(f: &IWICImagingFactory, kind: &GUID, w: u32, h: u32, rgb: &[u8]) -> Result<Vec<u8>> {
    unsafe {
        let to: IStream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let e = f.CreateEncoder(kind, std::ptr::null())?;
        e.Initialize(&to, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        e.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        // In parts, because Windows takes no more than 4 GB at once and wants the length as a whole.
        for rows in rgb.chunks(w as usize * 3 * 512) {
            frame.WritePixels((rows.len() / (w as usize * 3)) as u32, w * 3, rows)?;
        }
        frame.Commit()?;
        e.Commit()?;
        let mut stat = STATSTG::default();
        to.Stat(&mut stat, STATFLAG_NONAME)?;
        let h = GetHGlobalFromStream(&to)?;
        let out = std::slice::from_raw_parts(GlobalLock(h) as *const u8, stat.cbSize as usize).to_vec();
        // It says "not locked any more" as an error.
        let _ = GlobalUnlock(h);
        Ok(out)
    }
}

/// The longest a side of a small picture gets.
const SMALL: u32 = 480;
/// A small one as a JPEG file, never larger than the picture itself. Those are a tenth of the size of a PNG file, and there may be
/// thousands.
pub fn thumb(p: &Picture) -> Result<Vec<u8>> {
    let k = (SMALL as f64 / p.w.max(p.h) as f64).min(1.0);
    let (w, h) = (((p.w as f64 * k).round() as u32).max(1), ((p.h as f64 * k).round() as u32).max(1));
    unsafe {
        let f = factory()?;
        let b = f.CreateBitmapFromMemory(p.w, p.h, &GUID_WICPixelFormat32bppBGR, p.w * 4, &p.bgra)?;
        let s = f.CreateBitmapScaler()?;
        s.Initialize(&b, w, h, WICBitmapInterpolationModeFant)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&s, &GUID_WICPixelFormat24bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut rows = vec![0; w as usize * 3 * h as usize];
        c.CopyPixels(std::ptr::null(), w * 3, &mut rows)?;
        file(&f, &GUID_ContainerFormatJpeg, w, h, &rows)
    }
}

pub fn decode(file: &[u8]) -> Result<Picture> {
    unsafe {
        let f = factory()?;
        let s = f.CreateStream()?;
        s.InitializeFromMemory(file)?;
        read(&f, &f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?)
    }
}
pub fn load(path: &std::path::Path) -> Result<Picture> {
    unsafe {
        let f = factory()?;
        read(&f, &f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?)
    }
}
unsafe fn read(f: &IWICImagingFactory, d: &IWICBitmapDecoder) -> Result<Picture> {
    unsafe {
        let c = f.CreateFormatConverter()?;
        c.Initialize(&d.GetFrame(0)?, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        c.GetSize(&mut w, &mut h)?;
        // A few bytes can claim to be a picture of any size.
        let size = (w as u64 * h as u64 * 4).try_into().ok().filter(|n: &usize| *n > 0 && *n <= 1 << 30).ok_or(E_INVALIDARG)?;
        let mut bgra = vec![0; size];
        c.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        Ok(Picture { w, h, bgra })
    }
}

/// Width and height from the first bytes of a file, if it is a PNG file.
pub fn size(head: &[u8]) -> Option<(u32, u32)> {
    let head = head.strip_prefix(b"\x89PNG\r\n\x1a\n")?.get(4..16)?.strip_prefix(b"IHDR")?;
    let n = |i: usize| u32::from_be_bytes(head[i..i + 4].try_into().unwrap());
    Some((n(0), n(4)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn png_files_keep_every_pixel_and_know_their_size() {
        let p = Picture { w: 3, h: 700, bgra: (0..2100u32).flat_map(|i| [i as u8, (i / 7) as u8, (i / 256) as u8, 255]).collect() };
        let file = encode(&p).unwrap();
        assert_eq!(size(&file), Some((3, 700)));
        assert_eq!(decode(&file).unwrap(), p);
        assert_eq!(size(b"GIF89a"), None);
        assert!(decode(&file[..60]).is_err());
    }
}
