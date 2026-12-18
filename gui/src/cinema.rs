//! Picture and sound. On Windows its own player engine (Media Foundation) does
//! the work, on the graphics card where it can. We take every picture from it, at
//! the size it is shown, and draw it as a part of our own page. (A window of its
//! own for the picture would end up behind ours on many computers.)
//!
//! Elsewhere there is no such engine; other players can still be used.

use iced::time::{Duration, Instant};
use iced::widget::shader::{self, Pipeline, Primitive, Viewport};
use iced::{Event, Rectangle, mouse, wgpu, window};
use std::sync::{Arc, Mutex};

/// What the player is doing right now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    /// Seconds.
    pub at: f64,
    pub length: f64,
    pub playing: bool,
    /// Wants to go on, but the next part is not here yet.
    pub waiting: bool,
    pub ended: bool,
    /// It knows what it plays.
    pub ready: bool,
    /// It cannot play this.
    pub failed: bool,
    /// Width and height. None: only sound.
    pub picture: Option<(u32, u32)>,
    pub sound: bool,
}

// ---------------------------------------------------------------- pictures

/// One picture of a film: blue, green, red and a spare byte for each dot.
#[derive(Default)]
pub struct Frame {
    number: u64,
    size: (u32, u32),
    data: Vec<u8>,
}

/// The newest picture, and how large it should be.
#[derive(Default)]
pub struct Frames {
    last: Mutex<Arc<Frame>>,
    /// The place on the page, in real pixels. Nothing: nobody looks.
    want: Mutex<(u32, u32)>,
}

impl Frames {
    fn newest(&self) -> Arc<Frame> {
        self.last.lock().unwrap().clone()
    }
    /// Nobody sees it: do not work for nothing.
    pub fn hide(&self) {
        *self.want.lock().unwrap() = (0, 0);
    }
}

/// The film on the page.
pub struct Film {
    pub frames: Arc<Frames>,
    pub playing: bool,
}

impl<M> shader::Program<M> for Film {
    type State = ();
    type Primitive = Shot;

    fn update(
        &self,
        (): &mut (),
        event: &Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<shader::Action<M>> {
        // Looking again this often is enough for 60 pictures a second.
        let next = Duration::from_millis(if self.playing { 8 } else { 120 });
        matches!(event, Event::Window(window::Event::RedrawRequested(_)))
            .then(|| shader::Action::request_redraw_at(Instant::now() + next))
    }

    fn draw(&self, (): &(), _: mouse::Cursor, _: Rectangle) -> Shot {
        Shot {
            frame: self.frames.newest(),
            frames: self.frames.clone(),
        }
    }
}

pub struct Shot {
    frame: Arc<Frame>,
    frames: Arc<Frames>,
}

impl std::fmt::Debug for Shot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Shot({})", self.frame.number)
    }
}

pub struct Projector {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    scale: wgpu::Buffer,
    format: wgpu::TextureFormat,
    film: Option<(wgpu::Texture, wgpu::BindGroup, (u32, u32))>,
    number: u64,
}

const LIGHT: &str = "
@group(0) @binding(0) var<uniform> scale: vec4f;
@group(0) @binding(1) var film: texture_2d<f32>;
@group(0) @binding(2) var smooth_: sampler;
struct Out { @builtin(position) at: vec4f, @location(0) uv: vec2f }
@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    let p = vec2f(f32(i & 1u), f32(i >> 1u));
    return Out(vec4f((p * 2. - 1.) * scale.xy * vec2f(1., -1.), 0., 1.), p);
}
@fragment fn fs(i: Out) -> @location(0) vec4f {
    return vec4f(textureSample(film, smooth_, i.uv).rgb, 1.);
}";

impl Pipeline for Projector {
    fn new(device: &wgpu::Device, _: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("thrust film"),
            source: wgpu::ShaderSource::Wgsl(LIGHT.into()),
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(
                    0,
                    wgpu::ShaderStages::VERTEX,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    2,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let all = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        Projector {
            pipeline: device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("thrust film"),
                layout: Some(&all),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            scale: device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            // The bytes are colours as they are shown; nothing is converted.
            format: match format.is_srgb() {
                true => wgpu::TextureFormat::Bgra8UnormSrgb,
                false => wgpu::TextureFormat::Bgra8Unorm,
            },
            layout,
            film: None,
            number: 0,
        }
    }
}

impl Primitive for Shot {
    type Pipeline = Projector;

    fn prepare(
        &self,
        p: &mut Projector,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let k = viewport.scale_factor();
        let place = (
            (bounds.width * k).round() as u32,
            (bounds.height * k).round() as u32,
        );
        *self.frames.want.lock().unwrap() = place;
        let f = &*self.frame;
        let (w, h) = f.size;
        if w == 0 || h == 0 || place.0 == 0 || place.1 == 0 {
            p.film = None;
            return;
        }
        // Keep the proportions of the film, centred.
        let (sx, sy) = (place.0 as f32 / w as f32, place.1 as f32 / h as f32);
        let s = sx.min(sy);
        let scale = [s / sx, s / sy, 0.0, 0.0];
        let bytes: Vec<u8> = scale.iter().flat_map(|v| v.to_le_bytes()).collect();
        queue.write_buffer(&p.scale, 0, &bytes);
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        if p.film.as_ref().is_none_or(|(_, _, s)| *s != f.size) {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("thrust film"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: p.format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = t.create_view(&Default::default());
            let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &p.layout,
                entries: &[
                    entry(0, p.scale.as_entire_binding()),
                    entry(1, wgpu::BindingResource::TextureView(&view)),
                    entry(2, wgpu::BindingResource::Sampler(&p.sampler)),
                ],
            });
            p.film = Some((t, group, f.size));
            p.number = 0;
        }
        if p.number != f.number
            && let Some((t, _, _)) = &p.film
        {
            p.number = f.number;
            let rows = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            };
            queue.write_texture(t.as_image_copy(), &f.data, rows, size);
        }
    }

    fn draw(&self, p: &Projector, pass: &mut wgpu::RenderPass<'_>) -> bool {
        if let Some((_, group, _)) = &p.film {
            pass.set_pipeline(&p.pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..4, 0..1);
        }
        true
    }
}

// ------------------------------------------------------------- the engine

#[cfg(windows)]
pub use win::Screen;

#[cfg(windows)]
mod win {
    use super::{Frame, Frames, Now};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::time::Duration;
    use windows::Win32::Foundation::{HMODULE, RECT};
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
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
    }

    /// Takes the pictures out of the engine, on a thread of its own.
    struct Painter {
        engine: IMFMediaEngineEx,
        device: ID3D11Device,
        frames: Arc<Frames>,
        over: Arc<AtomicBool>,
    }
    // SAFETY: the engine and a protected device may be used from any thread.
    unsafe impl Send for Painter {}

    /// Two pieces of graphics memory: one to paint on, one to read from.
    type Canvas = (ID3D11Texture2D, ID3D11Texture2D, (u32, u32));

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
            let mut canvas: Option<Canvas> = None;
            let (mut last, mut number) = (i64::MIN, 0);
            while !self.over.load(Relaxed) {
                let place = *self.frames.want.lock().unwrap();
                if place.0 == 0 || place.1 == 0 {
                    nap(30);
                    continue;
                }
                // SAFETY: see `run`.
                unsafe {
                    let now = self.engine.OnVideoStreamTick().unwrap_or(last);
                    let (mut w, mut h) = (0, 0);
                    let known = self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h));
                    if known.is_err() || w == 0 || h == 0 {
                        nap(20);
                        continue;
                    }
                    // Never larger than shown, never larger than the film.
                    let k = (place.0 as f64 / w as f64).min(place.1 as f64 / h as f64);
                    let fit = |v: u32| ((v as f64 * k.min(1.0)).round() as u32).max(2);
                    let size = (fit(w), fit(h));
                    if now == last && canvas.as_ref().is_some_and(|c| c.2 == size) {
                        nap(4);
                        continue;
                    }
                    if canvas.as_ref().is_none_or(|c| c.2 != size) {
                        canvas = Some(self.canvas(size)?);
                    }
                    let Some((paint, read, _)) = &canvas else {
                        continue;
                    };
                    let all = RECT {
                        left: 0,
                        top: 0,
                        right: size.0 as i32,
                        bottom: size.1 as i32,
                    };
                    if self
                        .engine
                        .TransferVideoFrame(paint, None, &all, None)
                        .is_err()
                    {
                        canvas = None;
                        nap(10);
                        continue;
                    }
                    last = now;
                    number += 1;
                    let data = self.bytes(paint, read, size)?;
                    *self.frames.last.lock().unwrap() = Arc::new(Frame { number, size, data });
                }
            }
            Ok(())
        }

        unsafe fn canvas(&self, size: (u32, u32)) -> Result<Canvas> {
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
                unsafe { self.device.CreateTexture2D(d, None, Some(&mut t)) }?;
                Ok::<_, windows::core::Error>(t.expect("made just now"))
            };
            Ok((make(&how)?, make(&read)?, size))
        }

        unsafe fn bytes(
            &self,
            paint: &ID3D11Texture2D,
            read: &ID3D11Texture2D,
            (w, h): (u32, u32),
        ) -> Result<Vec<u8>> {
            // SAFETY: the memory is mapped while it is read, row by row.
            unsafe {
                let c = self.device.GetImmediateContext()?;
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
    }

    impl Screen {
        pub fn open(url: &str) -> Result<Self> {
            // SAFETY: all pointers are to live values.
            let (engine, device) = unsafe {
                MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
                Self::engine(url).inspect_err(|_| {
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
            })
        }

        unsafe fn engine(url: &str) -> Result<(IMFMediaEngineEx, ID3D11Device)> {
            // SAFETY: see `open`.
            unsafe {
                let mut a = None;
                MFCreateAttributes(&mut a, 3)?;
                let a: IMFAttributes = a.expect("made just now");
                let nobody: IMFMediaEngineNotify = Nobody.into();
                a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &nobody)?;
                let format = DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32;
                a.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, format)?;
                let (m, device) = Self::graphics()?;
                a.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &m)?;
                let make: IMFMediaEngineClassFactory =
                    CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
                let e: IMFMediaEngineEx = make.CreateInstance(0, &a)?.cast()?;
                e.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC)?;
                e.SetSource(&BSTR::from(url))?;
                e.Play()?;
                Ok((e, device))
            }
        }

        unsafe fn graphics() -> Result<(IMFDXGIDeviceManager, ID3D11Device)> {
            // SAFETY: see `open`.
            unsafe {
                let mut device: Option<ID3D11Device> = None;
                // Without a graphics card for video the processor does it.
                let video = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
                let ways = [
                    (D3D_DRIVER_TYPE_HARDWARE, video),
                    (D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT),
                ];
                let mut r = Ok(());
                for (kind, flags) in ways {
                    let none = HMODULE::default();
                    let sdk = D3D11_SDK_VERSION;
                    let new = Some(&mut device as *mut _);
                    r = D3D11CreateDevice(None, kind, none, flags, None, sdk, new, None, None);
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
                }
            }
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
                let _ = MFShutdown();
            }
        }
    }
}

#[cfg(not(windows))]
pub struct Screen {
    pub frames: Arc<Frames>,
}

#[cfg(not(windows))]
impl Screen {
    pub fn open(_: &str) -> Result<Self, ()> {
        Err(())
    }
    pub fn now(&self) -> Now {
        Now::default()
    }
    pub fn play(&self, _: bool) {}
    pub fn seek(&self, _: f64) {}
    pub fn volume(&self, _: f64) {}
}

/// Give an address to another player that is installed here. False: none is.
pub fn elsewhere(url: &str) -> bool {
    #[cfg(windows)]
    let all: Vec<std::path::PathBuf> = {
        let names = [
            "vlc.exe",
            "mpv.exe",
            "PotPlayerMini64.exe",
            "mpc-hc64.exe",
            "mpc-be64.exe",
        ];
        let found = |n: &&str| {
            let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{n}");
            let both = [
                windows_registry::CURRENT_USER,
                windows_registry::LOCAL_MACHINE,
            ];
            let said = both
                .iter()
                .find_map(|r| r.open(&key).and_then(|k| k.get_string("")).ok());
            said.map(|s| std::path::PathBuf::from(s.trim_matches('"')))
        };
        let usual = std::env::var_os("ProgramFiles")
            .map(|p| std::path::PathBuf::from(p).join(r"VideoLAN\VLC\vlc.exe"));
        let all = names.iter().filter_map(found).chain(usual);
        all.filter(|p| p.is_file()).collect()
    };
    #[cfg(not(windows))]
    let all = ["vlc", "mpv", "/Applications/VLC.app/Contents/MacOS/VLC"];
    all.iter()
        .any(|p| std::process::Command::new(p).arg(url).spawn().is_ok())
}
