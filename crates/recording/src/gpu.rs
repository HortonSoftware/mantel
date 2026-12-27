//! The graphics device a recording works on, and the one thing it draws: pictures of screens and windows, cut, scaled, with the light of
//! HDR screens mapped as for a captured picture, straight into the form that video encoders take. The pixels never leave the card.
use windows::core::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::Fxc::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;

/// Part of a picture, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

/// A picture on the card that can be drawn from.
#[derive(Clone)]
pub struct Picture {
    pub texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    pub w: u32,
    pub h: u32,
    /// It holds light instead of ordinary colours.
    light: bool,
}
pub struct Draw<'a> {
    pub picture: &'a Picture,
    pub from: Rect,
    pub to: Rect,
    /// How bright ordinary white is on an HDR screen, as a multiple of 80 nits.
    pub white: f32,
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    /// Encoders and decoders get the device through it.
    pub manager: IMFDXGIDeviceManager,
    pub adapter: LUID,
    vertex: ID3D11VertexShader,
    luma: ID3D11PixelShader,
    chroma: ID3D11PixelShader,
    values: ID3D11Buffer,
    smooth: ID3D11SamplerState,
}

/// What the shaders get for each picture.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Values {
    from: [f32; 4],
    /// How much of the picture one pixel to the right is, white, and whether it is light.
    right: f32,
    white: f32,
    light: f32,
    none: f32,
}

// BT.709 in the range of television, which every player expects of a video. The two colour values belong to four pixels and sit at the
// left between them, so they are taken from there: averaged up and down, and with a filter over three pixels across.
const SHADER: &str = r#"
cbuffer Values : register(b0) { float4 from; float right; float white; float light; float none; };
Texture2D<float4> picture : register(t0);
SamplerState smooth : register(s0);
struct At { float4 pos : SV_Position; float2 uv : UV; };
At vertex(uint i : SV_VertexID) {
    At o;
    float2 c = float2(i & 1, i >> 1);
    o.pos = float4(c.x * 2 - 1, 1 - c.y * 2, 0, 1);
    o.uv = from.xy + c * from.zw;
    return o;
}
float3 colour(float2 uv) {
    float3 c = max(picture.Sample(smooth, uv).rgb, 0);
    if (light < 0.5) return c;
    c /= white;
    float most = max(c.r, max(c.g, c.b));
    if (most > 1) {
        float pale = 1 - 1 / (1 + 0.35 * (most - 1));
        c = c / most * (1 - pale) + pale;
    }
    return c <= 0.0031308 ? c * 12.92 : 1.055 * pow(c, 1 / 2.4) - 0.055;
}
static const float3 Y = float3(0.2126, 0.7152, 0.0722);
float luma(At i) : SV_Target { return (16 + 219 * dot(colour(i.uv), Y)) / 255; }
float2 chroma(At i) : SV_Target {
    float3 c = (colour(i.uv - float2(right, 0)) + colour(i.uv)) / 2;
    float y = dot(c, Y);
    return (128 + 224 * float2((c.b - y) / 1.8556, (c.r - y) / 1.5748)) / 255;
}
"#;

fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    unsafe {
        let (mut code, mut said) = (None, None);
        let done = D3DCompile(SHADER.as_ptr() as _, SHADER.len(), None, None, None, entry, target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut said));
        let bytes = |b: ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec();
        done.map_err(|e| Error::new(e.code(), String::from_utf8_lossy(&said.map(bytes).unwrap_or_default())))?;
        code.map(bytes).ok_or_else(Error::empty)
    }
}

/// Media Foundation, for as long as the program runs.
pub fn media() -> Result<()> {
    static ONCE: std::sync::OnceLock<Result<()>> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }).clone()
}

impl Gpu {
    /// The graphics card, or Windows' own renderer on the processor.
    pub fn new(kind: D3D_DRIVER_TYPE) -> Result<Gpu> {
        media()?;
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                kind,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            // Not every device can decode, and nothing here needs it to.
            .or_else(|_| D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)))?;
            let (device, context) = (device.ok_or_else(Error::empty)?, context.ok_or_else(Error::empty)?);
            // The encoder works on it from its own threads.
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let adapter = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()?.AdapterLuid;
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.ok_or_else(Error::empty)?;
            manager.ResetDevice(&device, token)?;
            let (mut vertex, mut luma, mut chroma, mut values, mut smooth) = (None, None, None, None, None);
            device.CreateVertexShader(&compile(s!("vertex"), s!("vs_5_0"))?, None, Some(&mut vertex))?;
            device.CreatePixelShader(&compile(s!("luma"), s!("ps_5_0"))?, None, Some(&mut luma))?;
            device.CreatePixelShader(&compile(s!("chroma"), s!("ps_5_0"))?, None, Some(&mut chroma))?;
            let d = D3D11_BUFFER_DESC { ByteWidth: size_of::<Values>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            device.CreateBuffer(&d, None, Some(&mut values))?;
            let clamp = D3D11_TEXTURE_ADDRESS_CLAMP;
            let d = D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT, AddressU: clamp, AddressV: clamp, AddressW: clamp, MaxLOD: f32::MAX, ..Default::default() };
            device.CreateSamplerState(&d, Some(&mut smooth))?;
            let need = Error::empty;
            Ok(Gpu {
                context,
                manager,
                adapter,
                vertex: vertex.ok_or_else(need)?,
                luma: luma.ok_or_else(need)?,
                chroma: chroma.ok_or_else(need)?,
                values: values.ok_or_else(need)?,
                smooth: smooth.ok_or_else(need)?,
                device,
            })
        }
    }
    /// The device as Windows Graphics Capture wants it.
    pub fn direct(&self) -> Result<IDirect3DDevice> {
        unsafe { CreateDirect3D11DeviceFromDXGIDevice(&self.device.cast::<IDXGIDevice>()?)?.cast() }
    }
    /// The driver was changed, the card reset or taken away: everything on it is gone.
    pub fn lost(&self) -> bool {
        unsafe { self.device.GetDeviceRemovedReason() }.is_err()
    }

    /// One that somebody else has made, such as Windows for a frame. It is not copied.
    pub fn wrap(&self, texture: ID3D11Texture2D) -> Result<Picture> {
        unsafe {
            let (mut d, mut view) = (D3D11_TEXTURE2D_DESC::default(), None);
            texture.GetDesc(&mut d);
            self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok(Picture { texture, view: view.ok_or_else(Error::empty)?, w: d.Width, h: d.Height, light: d.Format == DXGI_FORMAT_R16G16B16A16_FLOAT })
        }
    }
    /// From pixels in memory, blue first.
    pub fn load(&self, w: u32, h: u32, bgra: &[u8]) -> Result<Picture> {
        assert_eq!(bgra.len(), w as usize * h as usize * 4);
        self.make(w, h, false, D3D11_SUBRESOURCE_DATA { pSysMem: bgra.as_ptr() as _, SysMemPitch: w * 4, SysMemSlicePitch: 0 })
    }
    /// Light, as half numbers: red, green, blue, nothing.
    pub fn load_light(&self, w: u32, h: u32, halves: &[u16]) -> Result<Picture> {
        assert_eq!(halves.len(), w as usize * h as usize * 4);
        self.make(w, h, true, D3D11_SUBRESOURCE_DATA { pSysMem: halves.as_ptr() as _, SysMemPitch: w * 8, SysMemSlicePitch: 0 })
    }
    fn make(&self, w: u32, h: u32, light: bool, data: D3D11_SUBRESOURCE_DATA) -> Result<Picture> {
        let d = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: if light { DXGI_FORMAT_R16G16B16A16_FLOAT } else { DXGI_FORMAT_B8G8R8A8_UNORM },
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        unsafe {
            let (mut texture, mut view) = (None, None);
            self.device.CreateTexture2D(&d, Some(&data), Some(&mut texture))?;
            let texture = texture.ok_or_else(Error::empty)?;
            self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok(Picture { texture, view: view.ok_or_else(Error::empty)?, w, h, light })
        }
    }

    /// Draws into a texture in the form NV12, which may be one of several in a row. Where no picture goes it is black.
    pub fn draw(&self, to: &ID3D11Texture2D, slice: u32, draws: &[Draw]) -> Result<()> {
        unsafe {
            let target = |format| -> Result<ID3D11RenderTargetView> {
                let d = D3D11_RENDER_TARGET_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2DARRAY,
                    Anonymous: D3D11_RENDER_TARGET_VIEW_DESC_0 { Texture2DArray: D3D11_TEX2D_ARRAY_RTV { MipSlice: 0, FirstArraySlice: slice, ArraySize: 1 } },
                };
                let mut v = None;
                self.device.CreateRenderTargetView(to, Some(&d), Some(&mut v))?;
                v.ok_or_else(Error::empty)
            };
            let c = &self.context;
            c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.VSSetShader(&self.vertex, None);
            c.PSSetSamplers(0, Some(&[Some(self.smooth.clone())]));
            let values = [Some(self.values.clone())];
            c.VSSetConstantBuffers(0, Some(&values));
            c.PSSetConstantBuffers(0, Some(&values));
            for (format, shader, half, black) in [(DXGI_FORMAT_R8_UNORM, &self.luma, 1.0, 16.0 / 255.0), (DXGI_FORMAT_R8G8_UNORM, &self.chroma, 0.5, 128.0 / 255.0)] {
                let view = target(format)?;
                c.ClearRenderTargetView(&view, &[black; 4]);
                c.OMSetRenderTargets(Some(&[Some(view)]), None);
                c.PSSetShader(shader, None);
                for d in draws {
                    let (w, h) = (d.picture.w as f32, d.picture.h as f32);
                    let v = Values {
                        from: [d.from.x / w, d.from.y / h, d.from.w / w, d.from.h / h],
                        right: d.from.w / d.to.w.max(1.0) / w,
                        white: d.white.max(0.1),
                        light: d.picture.light as u8 as f32,
                        none: 0.0,
                    };
                    c.UpdateSubresource(&self.values, 0, None, &v as *const _ as _, 0, 0);
                    c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: d.to.x * half, TopLeftY: d.to.y * half, Width: d.to.w * half, Height: d.to.h * half, MinDepth: 0.0, MaxDepth: 1.0 }]));
                    c.PSSetShaderResources(0, Some(&[Some(d.picture.view.clone())]));
                    c.Draw(4, 0);
                }
            }
            // The encoder gets the texture next, and the pictures are written to again.
            c.OMSetRenderTargets(None, None);
            c.PSSetShaderResources(0, Some(&[None]));
            Ok(())
        }
    }

    /// A texture for `draw`, for encoders that want the pixels in memory.
    pub fn plain(&self, w: u32, h: u32) -> Result<(ID3D11Texture2D, ID3D11Texture2D)> {
        let mut d = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let make = |d: &D3D11_TEXTURE2D_DESC| unsafe {
            let mut t = None;
            self.device.CreateTexture2D(d, None, Some(&mut t))?;
            t.ok_or_else(Error::empty)
        };
        let to = make(&d)?;
        (d.Usage, d.BindFlags, d.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
        Ok((to, make(&d)?))
    }
    /// The pixels of such a texture, without gaps between the lines.
    pub fn read(&self, from: &ID3D11Texture2D, by: &ID3D11Texture2D, w: u32, h: u32, out: &mut [u8]) -> Result<()> {
        unsafe {
            self.context.CopyResource(by, from);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(by, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let (w, lines) = (w as usize, h as usize * 3 / 2);
            for (y, row) in out.chunks_exact_mut(w).take(lines).enumerate() {
                row.copy_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w));
            }
            self.context.Unmap(by, 0);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yuv(gpu: &Gpu, w: u32, h: u32, draws: &[Draw]) -> Vec<u8> {
        let (to, by) = gpu.plain(w, h).unwrap();
        gpu.draw(&to, 0, draws).unwrap();
        let mut out = vec![0; (w * h * 3 / 2) as usize];
        gpu.read(&to, &by, w, h, &mut out).unwrap();
        out
    }
    fn full(p: &Picture, w: u32, h: u32, white: f32) -> Draw<'_> {
        Draw { picture: p, from: rect(0.0, 0.0, p.w as f32, p.h as f32), to: rect(0.0, 0.0, w as f32, h as f32), white }
    }
    /// The processor's renderer, so that the test runs the same on every machine.
    fn gpu() -> Gpu {
        Gpu::new(D3D_DRIVER_TYPE_WARP).unwrap()
    }

    #[test]
    fn colours_become_those_of_television() {
        let g = gpu();
        for (bgra, want) in [([255, 255, 255, 255], [235, 128, 128]), ([0, 0, 0, 255], [16, 128, 128]), ([0, 0, 255, 255], [63, 102, 240]), ([255, 0, 0, 255], [32, 240, 118])] {
            let p = g.load(16, 16, &bgra.repeat(256)).unwrap();
            let out = yuv(&g, 16, 16, &[full(&p, 16, 16, 1.0)]);
            for (v, w) in [out[100], out[256 + 40], out[256 + 41]].iter().zip(want) {
                assert!(v.abs_diff(w) <= 1, "{bgra:?}: {v} instead of {w}");
            }
        }
    }
    #[test]
    fn hdr_is_mapped_as_for_a_captured_picture() {
        let g = gpu();
        // Half numbers: 2.5 (ordinary white here), 0.625 (a quarter of its light), and 25 (ten times as bright).
        for (red, green, light) in [(0x4100u16, 0x4100, [2.5f32, 2.5]), (0x3900, 0x3900, [0.625, 0.625]), (0x4e40, 0x4100, [25.0, 2.5]), (0x4100, 0x3900, [2.5, 0.625])] {
            let p = g.load_light(16, 16, &[red, green, green, 0x3c00].repeat(256)).unwrap();
            let out = yuv(&g, 16, 16, &[full(&p, 16, 16, 2.5)]);
            // The same as the picture that capture takes of it, turned into video.
            let c = mantel_capture::freeze::tone::one([light[0] / 2.5, light[1] / 2.5, light[1] / 2.5]);
            let curve = |v: f32| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
            let bgra = [curve(c[2]), curve(c[1]), curve(c[0]), 1.0].map(|v| (v * 255.0).round() as u8);
            let q = g.load(16, 16, &bgra.repeat(256)).unwrap();
            let want = yuv(&g, 16, 16, &[full(&q, 16, 16, 1.0)]);
            assert!(out.iter().zip(&want).all(|(a, b)| a.abs_diff(*b) <= 1), "{:?} instead of {:?}", &out[..1], &want[..1]);
        }
    }
    #[test]
    fn an_area_over_two_screens_is_put_together() {
        let g = gpu();
        let (red, blue) = (g.load(64, 64, &[0, 0, 255, 255].repeat(4096)).unwrap(), g.load(64, 64, &[255, 0, 0, 255].repeat(4096)).unwrap());
        let out = yuv(
            &g,
            64,
            32,
            &[
                Draw { picture: &red, from: rect(48.0, 0.0, 16.0, 32.0), to: rect(0.0, 0.0, 16.0, 32.0), white: 1.0 },
                Draw { picture: &blue, from: rect(0.0, 0.0, 32.0, 32.0), to: rect(16.0, 0.0, 32.0, 32.0), white: 1.0 },
            ],
        );
        let line: Vec<u8> = [0, 15, 16, 47, 48, 63].map(|x| out[64 * 10 + x]).to_vec();
        assert_eq!(line, [63, 63, 32, 32, 16, 16]);
        // A line of single pixels stays sharp when nothing is scaled.
        let bars: Vec<u8> = (0..64 * 64).flat_map(|i| [if i % 2 == 0 { 255 } else { 0 }; 4]).collect();
        let bars = g.load(64, 64, &bars).unwrap();
        let out = yuv(&g, 32, 32, &[Draw { picture: &bars, from: rect(7.0, 5.0, 32.0, 32.0), to: rect(0.0, 0.0, 32.0, 32.0), white: 1.0 }]);
        assert_eq!(&out[..4], [16, 235, 16, 235]);
    }
}
