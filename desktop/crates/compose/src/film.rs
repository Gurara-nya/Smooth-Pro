//! Films what the compositor makes of a tree of visuals, frame by frame and without any window.
//! This is how movement is checked: what a picture on the screen cannot tell, these frames can.
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;

/// One frame.
pub struct Shot {
    /// When it was shown, in milliseconds of the system's clock.
    pub at: f64,
    pub w: usize,
    pub h: usize,
    pub bgra: Vec<u8>,
}

pub struct Film {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
}

/// Let this thread's messages through: the compositor gets its orders with them.
pub fn pump() {
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

impl Film {
    /// `root` has to have a size: that is the picture.
    pub fn new(root: &ContainerVisual) -> Result<Film> {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let (device, context) = (device.unwrap(), context.unwrap());
            let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
            let item = GraphicsCaptureItem::CreateFromVisual(root)?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 6, item.Size()?)?;
            let session = pool.CreateCaptureSession(&item)?;
            session.StartCapture()?;
            Ok(Film { device, context, pool, session })
        }
    }
    /// The frames that were shown since somebody last asked.
    pub fn take(&self) -> Result<Vec<Shot>> {
        let mut out = vec![];
        while let Ok(f) = self.pool.TryGetNextFrame() {
            unsafe {
                let tex: ID3D11Texture2D = f.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
                let mut d = D3D11_TEXTURE2D_DESC::default();
                tex.GetDesc(&mut d);
                (d.Usage, d.BindFlags, d.CPUAccessFlags, d.MiscFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, 0);
                let mut copy = None;
                self.device.CreateTexture2D(&d, None, Some(&mut copy))?;
                let copy = copy.unwrap();
                self.context.CopyResource(&copy, &tex);
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                self.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                let (w, h) = (d.Width as usize, d.Height as usize);
                let mut bgra = Vec::with_capacity(w * h * 4);
                for y in 0..h {
                    bgra.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w * 4));
                }
                self.context.Unmap(&copy, 0);
                out.push(Shot { at: f.SystemRelativeTime()?.Duration as f64 / 1e4, w, h, bgra });
            }
            f.Close()?;
        }
        Ok(out)
    }
    /// Film for `time`. `each` is asked again and again in between and may do things.
    pub fn roll(&self, time: Duration, mut each: impl FnMut(Duration) -> Result<()>) -> Result<Vec<Shot>> {
        let since = Instant::now();
        let mut out = vec![];
        while since.elapsed() < time {
            each(since.elapsed())?;
            pump();
            out.extend(self.take()?);
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(out)
    }
}
impl Drop for Film {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
