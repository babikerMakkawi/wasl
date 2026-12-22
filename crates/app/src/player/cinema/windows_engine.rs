//! The engine of Windows for films: Media Foundation, on a thread of its own.

use super::ring::{self, Ring, Slot};
use super::{Frame, Frames, Late, Look, Now};
use crate::player::codec;
use crate::player::plain;
use crate::system::card;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{BOOL, HANDLE, HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{BSTR, Interface, Result, implement};

/// The engine insists on telling somebody; we look ourselves instead.
#[implement(IMFMediaEngineNotify)]
struct Nobody;
impl IMFMediaEngineNotify_Impl for Nobody_Impl {
    fn EventNotify(&self, _: u32, _: usize, _: u32) -> Result<()> {
        Ok(())
    }
}

pub struct Screen {
    engine: IMFMediaEngineEx,
    pub frames: Arc<Frames>,
    over: Arc<AtomicBool>,
    painter: Option<std::thread::JoinHandle<()>>,
    /// Our decoders. They have to go before Media Foundation ends.
    offer: Option<codec::Offer>,
    late: Mutex<Late>,
}

/// Takes the pictures out of the engine, on a thread of its own.
struct Painter {
    engine: IMFMediaEngineEx,
    /// None: there is no card, and the pictures come as plain memory.
    device: Option<ID3D11Device>,
    frames: Arc<Frames>,
    over: Arc<AtomicBool>,
}
// SAFETY: the engine and a protected device may be used from any thread.
unsafe impl Send for Painter {}

/// Two pieces of graphics memory: one to paint on, one to read from.
type Canvas = (ID3D11Texture2D, ID3D11Texture2D, (u32, u32));

/// What the painter paints on.
#[derive(Default)]
struct Easel {
    /// Textures of the page, opened for the engine.
    ring: Option<(Arc<Ring>, Vec<ID3D11Texture2D>)>,
    /// The way through the memory.
    canvas: Option<Canvas>,
    /// Without a card: what the engine paints on, and the last picture from it.
    paper: Option<(IWICBitmap, (u32, u32))>,
    raw: Vec<u8>,
    look: Look,
}

impl Painter {
    fn run(self) {
        // SAFETY: everything used here lives until this thread has ended.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let _ = self.paint();
            if com {
                CoUninitialize();
            }
        }
    }

    unsafe fn paint(&self) -> Result<()> {
        let nap = |ms| std::thread::sleep(Duration::from_millis(ms));
        let mut easel = Easel::default();
        let (mut last, mut number) = (i64::MIN, 0);
        let mut size = (0, 0);
        let mut wish = (size, Instant::now());
        // A picture that is taken, but could not be painted yet.
        let mut open = None;
        while !self.over.load(Relaxed) {
            let seen = *self.frames.want.lock().unwrap();
            if seen.0 == 0 || seen.1 == 0 {
                nap(30);
                continue;
            }
            // SAFETY: see `run`.
            unsafe {
                let (mut w, mut h) = (0, 0);
                let known = self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h));
                if known.is_err() || w == 0 || h == 0 {
                    nap(20);
                    continue;
                }
                let old = std::mem::replace(&mut *self.frames.native.lock().unwrap(), (w, h));
                if old != (w, h) {
                    nap(10); // the page works out how large it is shown
                    continue;
                }
                // Never larger than shown, never larger than the film. Without a card the
                // engine makes it larger faster than the window could.
                let paper = self.device.is_none() && self.frames.look.lock().unwrap().zoom <= 1.0;
                let most = if paper { 8.0 } else { 1.0 };
                let k = (seen.0 as f64 / w as f64).max(seen.1 as f64 / h as f64);
                let fit = |v: u32| ((v as f64 * k.min(most)).round() as u32).max(2);
                let fits = (fit(w), fit(h));
                if wish.0 != fits {
                    wish = (fits, Instant::now());
                }
                // While somebody pulls at the window the old size is good enough.
                if size == (0, 0) || wish.1.elapsed() > Duration::from_millis(150) {
                    size = fits;
                }
                let new = self.engine.OnVideoStreamTick().ok().filter(|t| *t != last);
                open = new.or(open);
                if self.device.is_none() {
                    self.repaint(&mut easel, size, number);
                }
                if open.is_none() && self.frames.newest().size == size {
                    nap(self.rest());
                    continue;
                }
                match self.picture(&mut easel, size, number + 1) {
                    Ok(Some(f)) => *self.frames.last.lock().unwrap() = Arc::new(f),
                    // No texture is free, or the page has not made them yet.
                    Ok(None) => {
                        nap(1);
                        continue;
                    }
                    Err(_) => {
                        easel = Easel::default();
                        nap(10);
                        continue;
                    }
                }
                number += 1;
                let Some(now) = open.take() else { continue };
                // In ten millionths of a second.
                let gap = now
                    .checked_sub(last)
                    .filter(|g| (40_000..1_100_000).contains(g));
                let mut p = self.frames.pace.lock().unwrap();
                p.came = Instant::now();
                if let Some(g) = gap {
                    p.gap = Duration::from_nanos(g as u64 * 100);
                }
                last = now;
            }
        }
        Ok(())
    }

    /// Milliseconds until it is worth asking for the next picture.
    fn rest(&self) -> u64 {
        let p = *self.frames.pace.lock().unwrap();
        let gone = p.came.elapsed();
        if gone > p.gap * 8 {
            return 12; // it is paused
        }
        let early = (p.gap * 6 / 10).saturating_sub(gone);
        (early.as_millis() as u64).clamp(2, 40)
    }

    /// None: try again in a moment.
    unsafe fn picture(
        &self,
        e: &mut Easel,
        size: (u32, u32),
        number: u64,
    ) -> Result<Option<Frame>> {
        let all = RECT {
            left: 0,
            top: 0,
            right: size.0 as i32,
            bottom: size.1 as i32,
        };
        // SAFETY: see `run`.
        unsafe {
            let Some(device) = &self.device else {
                return self.on_paper(e, size, number).map(Some);
            };
            if self.frames.shared.works() {
                let Some(ring) = self.frames.shared.ask(size) else {
                    return Ok(None);
                };
                if e.ring.as_ref().is_none_or(|r| !Arc::ptr_eq(&r.0, &ring)) {
                    match self.open_all(&ring) {
                        Ok(t) => e.ring = Some((ring.clone(), t)),
                        Err(_) => {
                            self.frames.shared.give_up();
                            return Ok(None);
                        }
                    }
                }
                let (Some((_, textures)), Some(slot)) = (&e.ring, Slot::take(&ring)) else {
                    return Ok(None);
                };
                let to = &textures[slot.number];
                self.engine.TransferVideoFrame(to, None, &all, None)?;
                self.finished()?;
                return Ok(Some(Frame {
                    number,
                    size,
                    data: vec![],
                    card: Some(slot),
                    image: None,
                }));
            }
            if e.canvas.as_ref().is_none_or(|c| c.2 != size) {
                e.canvas = Some(canvas(device, size)?);
            }
            let Some((paint, read, _)) = &e.canvas else {
                return Ok(None);
            };
            self.engine.TransferVideoFrame(paint, None, &all, None)?;
            Ok(Some(Frame {
                number,
                size,
                data: bytes(device, paint, read, size)?,
                card: None,
                image: None,
            }))
        }
    }

    /// A picture for a page without a card. It is made ready here, so that the window
    /// only has to put it down.
    unsafe fn on_paper(&self, e: &mut Easel, size: (u32, u32), number: u64) -> Result<Frame> {
        let all = RECT {
            left: 0,
            top: 0,
            right: size.0 as i32,
            bottom: size.1 as i32,
        };
        // SAFETY: see `run`.
        unsafe {
            if e.paper.as_ref().is_none_or(|p| p.1 != size) {
                let maker: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                let how = &GUID_WICPixelFormat32bppBGRA;
                let p = maker.CreateBitmap(size.0, size.1, how, WICBitmapCacheOnLoad)?;
                e.paper = Some((p, size));
            }
            let Some((paper, _)) = &e.paper else {
                return Err(windows::core::Error::empty());
            };
            self.engine.TransferVideoFrame(paper, None, &all, None)?;
            e.raw.resize(size.0 as usize * size.1 as usize * 4, 0);
            paper.CopyPixels(std::ptr::null(), size.0 * 4, &mut e.raw)?;
        }
        e.look = *self.frames.look.lock().unwrap();
        Ok(Frame {
            number,
            size,
            image: Some(plain::picture(&e.raw, size, &e.look)),
            ..Default::default()
        })
    }

    /// Somebody changes the colours while the film rests.
    fn repaint(&self, e: &mut Easel, size: (u32, u32), number: u64) {
        let look = *self.frames.look.lock().unwrap();
        let there = e.paper.as_ref().is_some_and(|p| p.1 == size) && !e.raw.is_empty();
        if there && look.colours() != e.look.colours() {
            e.look = look;
            *self.frames.last.lock().unwrap() = Arc::new(Frame {
                number,
                size,
                image: Some(plain::picture(&e.raw, size, &look)),
                ..Default::default()
            });
        }
    }

    unsafe fn open_all(&self, ring: &Ring) -> Result<Vec<ID3D11Texture2D>> {
        let d = self.device.as_ref().ok_or(windows::core::Error::empty())?;
        let d: ID3D11Device1 = d.cast()?;
        // SAFETY: the ring keeps its handles open.
        let open = |n: &isize| unsafe { d.OpenSharedResource1(HANDLE(*n as *mut _)) };
        ring.doors.iter().map(open).collect()
    }

    /// Wait until the card has really painted it. The page never shows half of one.
    unsafe fn finished(&self) -> Result<()> {
        // SAFETY: see `run`.
        unsafe {
            let device = self.device.as_ref().ok_or(windows::core::Error::empty())?;
            let c = device.GetImmediateContext()?;
            let how = D3D11_QUERY_DESC {
                Query: D3D11_QUERY_EVENT,
                MiscFlags: 0,
            };
            let mut q = None;
            device.CreateQuery(&how, Some(&mut q))?;
            let q = q.expect("made just now");
            c.End(&q);
            c.Flush();
            let began = Instant::now();
            loop {
                let mut done = BOOL(0);
                let size = std::mem::size_of::<BOOL>() as u32;
                c.GetData(&q, Some(&mut done as *mut _ as *mut _), size, 0)?;
                if done.as_bool() || self.over.load(Relaxed) {
                    return Ok(());
                }
                if began.elapsed() > Duration::from_secs(2) {
                    return Err(windows::core::Error::empty()); // the card is lost
                }
                std::thread::sleep(Duration::from_micros(300));
            }
        }
    }
}

unsafe fn canvas(device: &ID3D11Device, size: (u32, u32)) -> Result<Canvas> {
    let how = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        ..Default::default()
    };
    let read = D3D11_TEXTURE2D_DESC {
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..how
    };
    let make = |d: &D3D11_TEXTURE2D_DESC| {
        let mut t = None;
        // SAFETY: see `run`.
        unsafe { device.CreateTexture2D(d, None, Some(&mut t)) }?;
        Ok::<_, windows::core::Error>(t.expect("made just now"))
    };
    Ok((make(&how)?, make(&read)?, size))
}

unsafe fn bytes(
    device: &ID3D11Device,
    paint: &ID3D11Texture2D,
    read: &ID3D11Texture2D,
    (w, h): (u32, u32),
) -> Result<Vec<u8>> {
    // SAFETY: the memory is mapped while it is read, row by row.
    unsafe {
        let c = device.GetImmediateContext()?;
        c.CopyResource(read, paint);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        c.Map(read, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let row = w as usize * 4;
        let mut data = Vec::with_capacity(row * h as usize);
        for y in 0..h as usize {
            let from = (m.pData as *const u8).add(y * m.RowPitch as usize);
            data.extend_from_slice(std::slice::from_raw_parts(from, row));
        }
        c.Unmap(read, 0);
        Ok(data)
    }
}

impl Screen {
    pub fn open(url: &str) -> Result<Self> {
        // SAFETY: all pointers are to live values.
        let (engine, device, offer) = unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let offer = codec::Offer::new();
            let made = Self::engine(url).map(|(e, d)| (e, d, offer));
            made.inspect_err(|_| {
                let _ = MFShutdown();
            })?
        };
        let (frames, over) = (
            Arc::new(Frames::default()),
            Arc::new(AtomicBool::new(false)),
        );
        let painter = Painter {
            engine: engine.clone(),
            device,
            frames: frames.clone(),
            over: over.clone(),
        };
        let thread = std::thread::Builder::new().name("pictures".into());
        Ok(Screen {
            engine,
            frames,
            over,
            painter: thread.spawn(move || painter.run()).ok(),
            offer: Some(offer),
            late: Mutex::default(),
        })
    }

    unsafe fn engine(url: &str) -> Result<(IMFMediaEngineEx, Option<ID3D11Device>)> {
        // SAFETY: see `open`.
        unsafe {
            let mut a = None;
            MFCreateAttributes(&mut a, 3)?;
            let a: IMFAttributes = a.expect("made just now");
            let nobody: IMFMediaEngineNotify = Nobody.into();
            a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &nobody)?;
            let format = DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32;
            a.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, format)?;
            let card = card::here().then(|| Self::graphics()).transpose()?;
            if let Some((m, _)) = &card {
                a.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, m)?;
            }
            let make: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let e: IMFMediaEngineEx = make.CreateInstance(0, &a)?.cast()?;
            e.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC)?;
            e.SetSource(&BSTR::from(url))?;
            // The test films have a tone, and somebody may sit at this computer.
            if cfg!(test) {
                e.SetVolume(0.0)?;
            }
            e.Play()?;
            Ok((e, card.map(|c| c.1)))
        }
    }

    unsafe fn graphics() -> Result<(IMFDXGIDeviceManager, ID3D11Device)> {
        // SAFETY: see `open`.
        unsafe {
            let mut device: Option<ID3D11Device> = None;
            // Without a graphics card for video the processor does it.
            let video = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            // The card that draws our page: only there the pictures can stay.
            let ours: Option<IDXGIAdapter> = ring::card().and_then(|id| {
                let f: IDXGIFactory4 = CreateDXGIFactory1().ok()?;
                f.EnumAdapterByLuid(id).ok()
            });
            let ways = [
                (ours.as_ref(), D3D_DRIVER_TYPE_UNKNOWN, video),
                (None, D3D_DRIVER_TYPE_HARDWARE, video),
                (None, D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT),
            ];
            let mut r = Ok(());
            for (card, kind, flags) in ways {
                if card.is_none() && kind == D3D_DRIVER_TYPE_UNKNOWN {
                    continue;
                }
                let none = HMODULE::default();
                let sdk = D3D11_SDK_VERSION;
                let new = Some(&mut device as *mut _);
                r = D3D11CreateDevice(card, kind, none, flags, None, sdk, new, None, None);
                if r.is_ok() {
                    break;
                }
            }
            r?;
            let device = device.expect("made just now");
            let _ = device
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
            let (mut token, mut m) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut m)?;
            let m: IMFDXGIDeviceManager = m.expect("made just now");
            m.ResetDevice(&device, token)?;
            Ok((m, device))
        }
    }

    pub fn now(&self) -> Now {
        let e = &self.engine;
        // SAFETY: plain questions to a live engine.
        unsafe {
            let ready = e.GetReadyState() >= MF_MEDIA_ENGINE_READY_HAVE_METADATA.0 as u16;
            let (mut w, mut h) = (0, 0);
            let picture = ready
                && e.HasVideo().as_bool()
                && e.GetNativeVideoSize(Some(&mut w), Some(&mut h)).is_ok()
                && w > 0
                && h > 0;
            let ended = e.IsEnded().as_bool();
            let playing = !e.IsPaused().as_bool() && !ended;
            let future = MF_MEDIA_ENGINE_READY_HAVE_FUTURE_DATA.0 as u16;
            let length = e.GetDuration();
            Now {
                at: e.GetCurrentTime().max(0.0),
                length: if length.is_finite() { length } else { 0.0 },
                playing,
                waiting: playing && (e.GetReadyState() < future || e.IsSeeking().as_bool()),
                ended,
                ready,
                failed: e.GetError().is_ok_and(|e| e.GetErrorCode() != 0),
                picture: picture.then_some((w, h)),
                sound: !ready || e.HasAudio().as_bool(),
                slow: self.offer.as_ref().is_some_and(|o| o.slow())
                    || self
                        .late
                        .lock()
                        .is_ok_and(|mut l| l.look(self.counts(), Instant::now())),
            }
        }
    }

    /// Pictures that were shown, and those that came too late for it.
    fn counts(&self) -> (u32, u32) {
        let count = |what| {
            // SAFETY: as above.
            let v = unsafe { self.engine.GetStatistics(what) };
            v.ok().and_then(|v| u32::try_from(&v).ok()).unwrap_or(0)
        };
        (
            count(MF_MEDIA_ENGINE_STATISTIC_FRAMES_RENDERED),
            count(MF_MEDIA_ENGINE_STATISTIC_FRAMES_DROPPED),
        )
    }

    pub fn play(&self, on: bool) {
        // SAFETY: as above.
        let _ = unsafe {
            if on {
                self.engine.Play()
            } else {
                self.engine.Pause()
            }
        };
    }
    pub fn seek(&self, to: f64) {
        // SAFETY: as above.
        let _ = unsafe { self.engine.SetCurrentTime(to.max(0.0)) };
    }
    /// 0.0 to 1.0
    pub fn volume(&self, v: f64) {
        // SAFETY: as above.
        let _ = unsafe { self.engine.SetVolume(v.clamp(0.0, 1.0)) };
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.over.store(true, Relaxed);
        if let Some(p) = self.painter.take() {
            let _ = p.join();
        }
        // SAFETY: the last use of the engine.
        unsafe {
            let _ = self.engine.Shutdown();
            self.offer = None;
            let _ = MFShutdown();
        }
    }
}
