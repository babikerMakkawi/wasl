//! Picture and sound. On Windows its own player engine (Media Foundation) does
//! the work, on the graphics card where it can. We take every picture from it, at
//! the size it is shown, and draw it as a part of our own page. (A window of its
//! own for the picture would end up behind ours on many computers.)
//!
//! The pictures stay on the graphics card: the engine paints them into textures that
//! belong to the page (`ring`). Only if that is not possible they go through the memory.
//! Computers without a card get them as plain pictures, see `plain.rs`.
//!
//! Elsewhere there is no such engine; other players can still be used.

use crate::Msg;
use crate::player::tune;
use crate::system::card;
use iced::time::{Duration, Instant};
use iced::widget::shader::{self, Pipeline, Primitive, Viewport};
use iced::{Event, Rectangle, mouse, window};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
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
    /// The computer is too slow for this film: pictures are left out.
    pub slow: bool,
}

// ---------------------------------------------------------------- pictures

/// How the person wants to see the film. All of it happens on the graphics card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// -1 to 1, nothing is 0.
    pub brightness: f32,
    pub warmth: f32,
    /// Part of a full turn, -0.5 to 0.5.
    pub hue: f32,
    /// 0 to 2, nothing is 1.
    pub contrast: f32,
    pub saturation: f32,
    pub gamma: f32,
    /// 0 to 1.
    pub sharp: f32,
    pub sepia: f32,
    /// 1 to 8, and where the middle is: -1 to 1.
    pub zoom: f32,
    pub pan: (f32, f32),
    /// Quarters of a turn to the right.
    pub turn: u8,
    pub mirror: bool,
    pub shape: Shape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Shape {
    /// As the film is.
    #[default]
    Own,
    /// Width by height.
    Of(f32),
    /// The whole place, with the edges cut off.
    Full,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            brightness: 0.0,
            warmth: 0.0,
            hue: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            gamma: 1.0,
            sharp: 0.0,
            sepia: 0.0,
            zoom: 1.0,
            pan: (0.0, 0.0),
            turn: 0,
            mirror: false,
            shape: Shape::Own,
        }
    }
}

impl Look {
    /// How much of the place the film takes, in both directions: 1 is all of it.
    fn fit(&self, place: (f32, f32), film: (f32, f32)) -> (f32, f32) {
        let mut wide = match self.shape {
            Shape::Of(w) => w,
            _ => film.0 / film.1,
        };
        if self.turn % 2 == 1 {
            wide = 1.0 / wide;
        }
        let room = place.0 / place.1;
        let (x, y) = if wide > room {
            (1.0, room / wide)
        } else {
            (wide / room, 1.0)
        };
        let k = match self.shape {
            Shape::Full => 1.0 / x.min(y),
            _ => 1.0,
        };
        (x * k * self.zoom, y * k * self.zoom)
    }

    /// Without what only moves the film, as that costs a page without a card nothing.
    fn colours(&self) -> Look {
        Look {
            zoom: 1.0,
            pan: (0.0, 0.0),
            shape: Shape::Own,
            sharp: 0.0,
            ..*self
        }
    }

    /// For the shader, in its order.
    fn numbers(&self, fit: (f32, f32), dot: (f32, f32), linear: bool) -> [f32; 20] {
        // The middle moves only as far as there is film outside of the place.
        let room = |f: f32| (f - 1.0).max(0.0);
        let flag = |b: bool| if b { 1.0 } else { 0.0 };
        [
            fit.0,
            fit.1,
            self.pan.0.clamp(-1.0, 1.0) * room(fit.0),
            self.pan.1.clamp(-1.0, 1.0) * room(fit.1),
            dot.0,
            dot.1,
            self.turn as f32,
            flag(self.mirror),
            self.brightness,
            self.contrast,
            self.saturation,
            self.gamma,
            self.hue * std::f32::consts::TAU,
            self.sharp,
            self.warmth,
            self.sepia,
            flag(linear),
            flag(*self != Self::default()),
            0.0,
            0.0,
        ]
    }
}

/// One picture of a film.
#[derive(Default)]
pub struct Frame {
    number: u64,
    size: (u32, u32),
    /// Blue, green, red and a spare byte for each dot. Empty if it is on the card.
    data: Vec<u8>,
    #[cfg(windows)]
    card: Option<ring::Slot>,
    /// For a page that is drawn without a card.
    image: Option<iced::advanced::image::Handle>,
}

/// When the newest picture came, and how long one is shown.
#[derive(Clone, Copy)]
struct Pace {
    came: Instant,
    gap: Duration,
}

impl Pace {
    /// When to look again: a moment after the next picture is expected.
    fn next(&self, now: Instant) -> Instant {
        let due = self.came + self.gap + Duration::from_millis(2);
        if due > now {
            due
        } else if now - due < Duration::from_millis(250) {
            // Without a card it costs something to look.
            now + Duration::from_millis(if card::here() { 3 } else { 8 })
        } else {
            now + Duration::from_millis(40) // it waits for its bytes
        }
    }
}

/// The newest picture, and how large it should be.
pub struct Frames {
    last: Mutex<Arc<Frame>>,
    /// The size of the film on the page, in real pixels. Nothing: nobody looks.
    want: Mutex<(u32, u32)>,
    /// The size of the film itself.
    native: Mutex<(u32, u32)>,
    pace: Mutex<Pace>,
    /// Only the painter of plain pictures asks for it.
    look: Mutex<Look>,
    #[cfg(windows)]
    shared: ring::Shared,
}

impl Default for Frames {
    fn default() -> Self {
        Frames {
            last: Default::default(),
            want: Default::default(),
            native: Default::default(),
            pace: Mutex::new(Pace {
                came: Instant::now(),
                gap: Duration::from_millis(16),
            }),
            look: Default::default(),
            #[cfg(windows)]
            shared: Default::default(),
        }
    }
}

impl Frames {
    fn newest(&self) -> Arc<Frame> {
        self.last.lock().unwrap().clone()
    }
    /// How much of its place the film takes, and for the painter how large it is seen.
    /// `place` times `scale` are real pixels. None: there is nothing to see yet.
    pub fn seen(&self, look: &Look, place: (f32, f32), scale: f32) -> Option<(f32, f32)> {
        let film = *self.native.lock().unwrap();
        let place = (place.0 * scale, place.1 * scale);
        let mut want = self.want.lock().unwrap();
        if place.0 < 1.0 || place.1 < 1.0 || film.0 == 0 || film.1 == 0 {
            // Only the painter knows how large the film is, and begins when it is wanted.
            *want = (place.0 as u32, place.1 as u32);
            return None;
        }
        let fit = look.fit(place, (film.0 as f32, film.1 as f32));
        let seen = (place.0 * fit.0, place.1 * fit.1);
        let lies = look.turn % 2 == 1;
        let seen = if lies { (seen.1, seen.0) } else { seen };
        *want = (seen.0.round() as u32, seen.1.round() as u32);
        *self.look.lock().unwrap() = *look;
        Some(fit)
    }
    pub fn image(&self) -> Option<iced::advanced::image::Handle> {
        self.newest().image.clone()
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
    pub look: Look,
    /// The mouse may pull it around.
    pub hand: bool,
    /// The wheel makes it larger. Otherwise it is for the sound.
    pub wheel: bool,
}

/// Where the mouse took hold of the film, and whether it has moved since.
#[derive(Default)]
pub struct Hold {
    at: Option<iced::Point>,
    moved: bool,
}

impl shader::Program<Msg> for Film {
    type State = Hold;
    type Primitive = Shot;

    fn update(
        &self,
        hold: &mut Hold,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<shader::Action<Msg>> {
        if let Event::Mouse(e) = event {
            return self.pulled(hold, e, bounds, cursor);
        }
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return None;
        };
        // The page is drawn again for a new picture, and not more often.
        let next = match self.playing {
            true => self.frames.pace.lock().unwrap().next(*now),
            false => *now + Duration::from_millis(120),
        };
        Some(shader::Action::request_redraw_at(next))
    }

    fn draw(&self, _: &Hold, _: mouse::Cursor, _: Rectangle) -> Shot {
        Shot {
            frame: self.frames.newest(),
            frames: self.frames.clone(),
            look: self.look,
        }
    }
}

impl Film {
    /// The wheel zooms, and a film that is larger than its place can be pulled.
    fn pulled(
        &self,
        hold: &mut Hold,
        event: &mouse::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<shader::Action<Msg>> {
        let say = |d| Some(shader::Action::publish(Msg::Tune(d)).and_capture());
        let over = cursor.is_over(bounds);
        match event {
            mouse::Event::WheelScrolled { delta } if over => {
                let by = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / 60.0,
                };
                if by == 0.0 {
                    return None;
                }
                if self.wheel {
                    return say(tune::Do::Zoom(by));
                }
                let m = Msg::Louder(if by > 0.0 { 5 } else { -5 });
                Some(shader::Action::publish(m).and_capture())
            }
            mouse::Event::ButtonPressed(mouse::Button::Left)
                if over && self.hand && self.look.zoom > 1.0 =>
            {
                *hold = Hold {
                    at: cursor.position(),
                    moved: false,
                };
                Some(shader::Action::capture())
            }
            mouse::Event::CursorMoved { position } => {
                let from = hold.at?;
                let (x, y) = (position.x - from.x, position.y - from.y);
                if !hold.moved && x.abs() + y.abs() < 4.0 {
                    return None;
                }
                (hold.at, hold.moved) = (Some(*position), true);
                // The film follows the mouse.
                let way = |size: f32| size / 2.0 * (self.look.zoom - 1.0).max(0.05);
                say(tune::Do::Pan(x / way(bounds.width), y / way(bounds.height)))
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                hold.at.take()?;
                // Not pulled: that was a click.
                (!hold.moved).then(|| shader::Action::publish(Msg::PlayPause))
            }
            _ => None,
        }
    }
}

pub struct Shot {
    frame: Arc<Frame>,
    frames: Arc<Frames>,
    look: Look,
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
    numbers: wgpu::Buffer,
    /// The page wants light, not colours as they are shown.
    linear: bool,
    /// For pictures that come through the memory.
    own: Option<(wgpu::Texture, wgpu::BindGroup, (u32, u32))>,
    /// What is on the page. A texture of the card may be painted on again only when
    /// nobody has it any more.
    shown: Option<Arc<Frame>>,
    #[cfg(windows)]
    ring: Option<(Arc<ring::Ring>, Vec<wgpu::BindGroup>)>,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

impl Projector {
    fn group(&self, device: &wgpu::Device, t: &wgpu::Texture) -> wgpu::BindGroup {
        let view = t.create_view(&Default::default());
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                entry(0, self.numbers.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(&view)),
                entry(2, wgpu::BindingResource::Sampler(&self.sampler)),
            ],
        })
    }
}

impl Pipeline for Projector {
    fn new(device: &wgpu::Device, _: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        remember_card(device);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("thrust film"),
            source: wgpu::ShaderSource::Wgsl(include_str!("film.wgsl").into()),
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
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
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
            numbers: device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 20 * 4,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            linear: format.is_srgb(),
            layout,
            own: None,
            shown: None,
            #[cfg(windows)]
            ring: None,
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
        let place = (bounds.width * k, bounds.height * k);
        let Some(fit) = self.frames.seen(&self.look, place, 1.0) else {
            p.shown = None;
            return;
        };
        #[cfg(windows)]
        self.frames.shared.serve(device);
        let f = &self.frame;
        if f.size.0 == 0 || f.size.1 == 0 {
            p.shown = None;
            return;
        }
        let dot = (1.0 / f.size.0 as f32, 1.0 / f.size.1 as f32);
        let numbers = self.look.numbers(fit, dot, p.linear);
        let bytes: Vec<u8> = numbers.iter().flat_map(|v| v.to_le_bytes()).collect();
        queue.write_buffer(&p.numbers, 0, &bytes);
        if p.shown.as_ref().is_some_and(|s| Arc::ptr_eq(s, f)) {
            return;
        }
        if let Some(old) = p.shown.replace(f.clone()) {
            // The card may still be drawing the page with it.
            queue.on_submitted_work_done(move || drop(old));
        }
        #[cfg(windows)]
        if let Some(slot) = &f.card {
            let ring = slot.ring();
            if p.ring.as_ref().is_none_or(|r| !Arc::ptr_eq(&r.0, ring)) {
                let all = ring.textures.iter().map(|t| p.group(device, t)).collect();
                p.ring = Some((ring.clone(), all));
            }
            p.own = None;
            return;
        }
        let (w, h) = f.size;
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        if p.own.as_ref().is_none_or(|o| o.2 != f.size) {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("thrust film"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let group = p.group(device, &t);
            p.own = Some((t, group, f.size));
        }
        if let Some((t, _, _)) = &p.own {
            let rows = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            };
            queue.write_texture(t.as_image_copy(), &f.data, rows, size);
        }
    }

    fn draw(&self, p: &Projector, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let Some(_shown) = &p.shown else { return true };
        let group = p.own.as_ref().map(|o| &o.1);
        #[cfg(windows)]
        let group = match (&_shown.card, &p.ring) {
            (Some(slot), Some((_, all))) => all.get(slot.number),
            _ => group,
        };
        if let Some(group) = group {
            pass.set_pipeline(&p.pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..4, 0..1);
        }
        true
    }
}

static SCALE: AtomicU32 = AtomicU32::new(0);
/// Real pixels for each unit of the page. Only the plain page has to be told.
pub fn set_scale(s: f32) {
    SCALE.store(s.to_bits(), Relaxed);
}
pub fn scale() -> f32 {
    let s = f32::from_bits(SCALE.load(Relaxed));
    if s > 0.1 { s } else { 1.0 }
}

/// The engine must use the same graphics card as the page. Laptops often have two.
pub fn remember_card(device: &wgpu::Device) {
    #[cfg(windows)]
    ring::remember(device);
    #[cfg(not(windows))]
    let _ = device;
}

/// Textures that the engine paints on and the page draws, without a way through the
/// memory. The page makes them; the engine opens them.
#[cfg(windows)]
mod ring {
    use super::FORMAT;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use wgpu::hal::api::Dx12;
    use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, HANDLE, LUID};
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::core::PCWSTR;

    /// One is on the page, one still in the work of the card, one is ready, one is
    /// being painted.
    const MANY: usize = 4;

    static CARD: Mutex<Option<(u32, i32)>> = Mutex::new(None);

    pub fn remember(device: &wgpu::Device) {
        // SAFETY: only a question to a live device.
        let id = unsafe {
            let hal = device.as_hal::<Dx12>();
            hal.map(|d| d.raw_device().GetAdapterLuid())
        };
        if let Some(id) = id {
            *CARD.lock().unwrap() = Some((id.LowPart, id.HighPart));
        }
    }

    pub fn card() -> Option<LUID> {
        let c = *CARD.lock().unwrap();
        c.map(|(low, high)| LUID {
            LowPart: low,
            HighPart: high,
        })
    }

    pub struct Ring {
        pub size: (u32, u32),
        pub textures: Vec<wgpu::Texture>,
        /// Handles, as numbers.
        pub doors: Vec<isize>,
        busy: Vec<AtomicBool>,
    }

    impl Drop for Ring {
        fn drop(&mut self) {
            for d in &self.doors {
                // SAFETY: they are ours, and nobody opens them any more.
                let _ = unsafe { CloseHandle(HANDLE(*d as *mut _)) };
            }
        }
    }

    impl Ring {
        fn new(device: &wgpu::Device, size: (u32, u32)) -> Option<Self> {
            let mut r = Ring {
                size,
                textures: vec![],
                doors: vec![],
                busy: (0..MANY).map(|_| AtomicBool::new(false)).collect(),
            };
            for _ in 0..MANY {
                // SAFETY: the device lives, and the description fits what is made.
                unsafe { r.add(device)? };
            }
            Some(r)
        }

        unsafe fn add(&mut self, device: &wgpu::Device) -> Option<()> {
            let heap = D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            };
            let how = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: self.size.0 as u64,
                Height: self.size.1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                // With "simultaneous" it falls back to its common state after each work
                // of the card, which is the state in which another device may use it.
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
                    | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
                ..Default::default()
            };
            let size = wgpu::Extent3d {
                width: self.size.0,
                height: self.size.1,
                depth_or_array_layers: 1,
            };
            let dimension = wgpu::TextureDimension::D2;
            // SAFETY: as the caller says.
            unsafe {
                let made = {
                    let hal = device.as_hal::<Dx12>()?;
                    let raw = hal.raw_device();
                    let mut made: Option<ID3D12Resource> = None;
                    let first = D3D12_RESOURCE_STATE_COMMON;
                    raw.CreateCommittedResource(
                        &heap,
                        D3D12_HEAP_FLAG_SHARED,
                        &how,
                        first,
                        None,
                        &mut made,
                    )
                    .ok()?;
                    let made = made?;
                    let door = raw.CreateSharedHandle(&made, None, GENERIC_ALL.0, PCWSTR::null());
                    self.doors.push(door.ok()?.0 as isize);
                    made
                };
                let t =
                    wgpu::hal::dx12::Device::texture_from_raw(made, FORMAT, dimension, size, 1, 1);
                let how = wgpu::TextureDescriptor {
                    label: Some("thrust film"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                };
                self.textures
                    .push(device.create_texture_from_hal::<Dx12>(t, &how));
            }
            Some(())
        }
    }

    /// The right to one texture. It is free again when the last one who has it lets go.
    pub struct Slot {
        ring: Arc<Ring>,
        pub number: usize,
    }

    impl Slot {
        pub fn take(ring: &Arc<Ring>) -> Option<Self> {
            let free = |b: &AtomicBool| !b.swap(true, Ordering::AcqRel);
            let number = ring.busy.iter().position(free)?;
            Some(Slot {
                ring: ring.clone(),
                number,
            })
        }
        pub fn ring(&self) -> &Arc<Ring> {
            &self.ring
        }
    }

    impl Drop for Slot {
        fn drop(&mut self) {
            self.ring.busy[self.number].store(false, Ordering::Release);
        }
    }

    /// What the painter asks the page for.
    #[derive(Default)]
    pub struct Shared {
        order: Mutex<Option<(u32, u32)>>,
        ready: Mutex<Option<Arc<Ring>>>,
        /// It does not work on this computer.
        never: AtomicBool,
    }

    impl Shared {
        pub fn serve(&self, device: &wgpu::Device) {
            let Some(size) = self.order.lock().unwrap().take() else {
                return;
            };
            match Ring::new(device, size) {
                Some(r) => *self.ready.lock().unwrap() = Some(Arc::new(r)),
                None => self.give_up(),
            }
        }
        pub fn give_up(&self) {
            self.never.store(true, Ordering::Release);
        }
        pub fn works(&self) -> bool {
            !self.never.load(Ordering::Acquire)
        }
        /// The textures of this size, or nothing yet.
        pub fn ask(&self, size: (u32, u32)) -> Option<Arc<Ring>> {
            let ready = self.ready.lock().unwrap().clone();
            if let Some(r) = ready.filter(|r| r.size == size) {
                return Some(r);
            }
            *self.order.lock().unwrap() = Some(size);
            None
        }
    }
}

// ------------------------------------------------------------- the engine

#[cfg(windows)]
pub use win::Screen;

#[cfg(windows)]
mod win {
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
                    let paper =
                        self.device.is_none() && self.frames.look.lock().unwrap().zoom <= 1.0;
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
}

/// Are so many pictures too late that the film is no pleasure? A few always are, after a jump
/// for example.
#[cfg(any(windows, test))]
#[derive(Default)]
struct Late {
    since: Option<(Instant, (u32, u32))>,
    /// Times in a row, two seconds each.
    bad: u32,
}

#[cfg(any(windows, test))]
impl Late {
    /// The numbers of shown and of late pictures so far.
    fn look(&mut self, now: (u32, u32), time: Instant) -> bool {
        let (at, before) = *self.since.get_or_insert((time, now));
        if time.duration_since(at) >= Duration::from_secs(2) {
            let shown = now.0.saturating_sub(before.0);
            let late = now.1.saturating_sub(before.1);
            self.bad = match late > 10 && late > shown {
                true => self.bad + 1,
                false if shown > 0 && self.bad < 3 => 0,
                false => self.bad,
            };
            self.since = Some((time, now));
        }
        self.bad >= 3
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_fits_its_place() {
        let l = Look::default();
        let near = |a: (f32, f32), b: (f32, f32)| {
            assert!(
                (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01,
                "{a:?} {b:?}"
            )
        };
        let wide = (1600.0, 900.0);
        near(l.fit((1000.0, 1000.0), wide), (1.0, 0.5625));
        near(l.fit((1600.0, 900.0), (900.0, 1600.0)), (0.316, 1.0));
        let turned = Look { turn: 1, ..l };
        near(turned.fit((900.0, 1600.0), wide), (1.0, 1.0));
        let full = Look {
            shape: Shape::Full,
            ..l
        };
        near(full.fit((1000.0, 1000.0), wide), (1.777, 1.0));
        let old = Look {
            shape: Shape::Of(4.0 / 3.0),
            zoom: 2.0,
            ..l
        };
        near(old.fit((800.0, 600.0), wide), (2.0, 2.0));
        // Nothing to pull where all of it is seen already.
        let pulled = Look {
            pan: (1.0, 1.0),
            ..l
        };
        let n = pulled.numbers((1.0, 0.5), (0.0, 0.0), false);
        assert_eq!((n[2], n[3]), (0.0, 0.0));
    }

    #[test]
    fn the_page_waits_for_the_next_picture() {
        let came = Instant::now();
        let p = Pace {
            came,
            gap: Duration::from_millis(40),
        };
        let ms = |n| Duration::from_millis(n);
        assert_eq!(p.next(came + ms(1)), came + ms(42));
        assert_eq!(p.next(came + ms(50)), came + ms(53), "it is late");
        assert_eq!(p.next(came + ms(900)), came + ms(940), "it has stopped");
    }

    #[test]
    fn late_pictures_are_noticed() {
        let began = Instant::now();
        let mut l = Late::default();
        let mut look = |secs, shown, late| l.look((shown, late), began + Duration::from_secs(secs));
        assert!(!look(0, 0, 0) && !look(2, 60, 0));
        // Once, after a jump in the film.
        assert!(!look(4, 70, 40) && !look(6, 130, 40));
        // Paused: nothing is shown, nothing is late.
        assert!(!look(60, 130, 40));
        // Again and again.
        assert!(!look(62, 140, 80) && !look(64, 150, 120) && look(66, 160, 160));
        assert!(look(68, 220, 160), "it stays said");
    }

    /// People without a card see the same colours, turned the same way.
    #[cfg(windows)]
    #[test]
    fn the_processor_paints_what_the_card_paints() {
        let i = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..Default::default()
        });
        let Ok(a) = futures::executor::block_on(i.request_adapter(&Default::default())) else {
            return println!("no DirectX 12 here");
        };
        let Ok((device, queue)) =
            futures::executor::block_on(a.request_device(&Default::default()))
        else {
            return println!("no device here");
        };
        let mut p = Projector::new(&device, &queue, FORMAT);
        // Every mix of eight steps of three colours, in a picture of 32 by 16.
        let raw: Vec<u8> = (0..512u32)
            .flat_map(|n| [(n % 8) * 36, (n / 8 % 8) * 36, (n / 64) * 36, 0].map(|v| v as u8))
            .collect();
        let d = Look::default();
        let all = [
            d,
            Look {
                brightness: 0.3,
                contrast: 1.4,
                gamma: 1.6,
                ..d
            },
            Look {
                saturation: 0.2,
                hue: 0.2,
                ..d
            },
            Look {
                saturation: 1.8,
                warmth: -0.7,
                turn: 1,
                ..d
            },
            Look {
                sepia: 0.85,
                warmth: 0.5,
                turn: 3,
                mirror: true,
                ..d
            },
            Look {
                hue: -0.4,
                brightness: -0.4,
                turn: 2,
                ..d
            },
        ];
        for look in all {
            let plain = crate::player::plain::picture(&raw, (32, 16), &look);
            let iced::advanced::image::Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } = plain
            else {
                panic!("not made of dots");
            };
            let size = wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let page = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let frames = Arc::new(Frames::default());
            *frames.native.lock().unwrap() = (32, 16);
            let shot = Shot {
                frame: Arc::new(Frame {
                    number: 1,
                    size: (32, 16),
                    data: raw.clone(),
                    ..Default::default()
                }),
                frames,
                look,
            };
            let there = iced::Size::new(width, height);
            let bounds = Rectangle::with_size(iced::Size::new(width as f32, height as f32));
            let viewport = Viewport::with_physical_size(there, 1.0);
            shot.prepare(&mut p, &device, &queue, &bounds, &viewport);
            let mut e = device.create_command_encoder(&Default::default());
            let view = page.create_view(&Default::default());
            let mut pass = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations::default(),
                })],
                ..Default::default()
            });
            shot.draw(&p, &mut pass);
            drop(pass);
            let copy = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 256 * height as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let to = wgpu::TexelCopyBufferInfo {
                buffer: &copy,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: None,
                },
            };
            e.copy_texture_to_buffer(page.as_image_copy(), to, size);
            queue.submit([e.finish()]);
            copy.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            let seen = copy.slice(..).get_mapped_range();
            for (n, dot) in pixels.chunks(4).enumerate() {
                let at = n / width as usize * 256 + n % width as usize * 4;
                let card = [seen[at + 2], seen[at + 1], seen[at]];
                let off = (0..3).map(|c| card[c].abs_diff(dot[c])).max();
                assert!(off <= Some(3), "{look:?} at {n}: {card:?} {:?}", &dot[..3]);
            }
        }
    }

    /// Films that Windows itself has no decoder for, with the right colours.
    #[cfg(windows)]
    #[test]
    fn films_without_a_decoder_in_windows() {
        for name in ["vp9.webm", "av1.webm"] {
            let film = concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/tests/media/");
            let film = (film.to_owned() + name).replace('/', "\\");
            let Ok(screen) = Screen::open(&film) else {
                return println!("no Media Foundation here");
            };
            screen.volume(0.0);
            // Nobody draws the pictures here, so they come through the memory.
            screen.frames.shared.give_up();
            *screen.frames.want.lock().unwrap() = (160, 90);
            let (began, mut seen) = (Instant::now(), std::collections::BTreeSet::new());
            while seen.len() < 12 && began.elapsed() < Duration::from_secs(8) {
                let f = screen.frames.newest();
                // The engine shows black until the first one is there.
                if f.data.iter().any(|v| !matches!(v, 0 | 255)) {
                    seen.insert(f.number);
                    assert_eq!(f.size, (160, 90), "{name}");
                    for (x, right) in [(40, [200, 40, 40]), (120, [40, 60, 200])] {
                        let at = (30 * 160 + x) * 4;
                        let dot = [f.data[at + 2], f.data[at + 1], f.data[at]];
                        let off = (0..3).map(|c| dot[c].abs_diff(right[c])).max();
                        assert!(off < Some(14), "{name} at {x}: {dot:?}, not {right:?}");
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            if !screen.now().ready && !screen.now().failed {
                return println!("this Windows plays no films");
            }
            assert!(
                seen.len() >= 12,
                "{name}: only {} pictures came",
                seen.len()
            );
            // Back to another place, twice: it goes on from there.
            for to in [1.2, 0.1] {
                let (before, began) = (screen.frames.newest().number, Instant::now());
                screen.seek(to);
                let arrived = || {
                    let at = screen.now().at;
                    screen.frames.newest().number > before + 3 && at > to && at < to + 1.5
                };
                while !arrived() && began.elapsed() < Duration::from_secs(6) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert!(arrived(), "{name}: it does not go to {to}");
            }
        }
    }

    /// A real film through the real engine, drawn by the real card.
    #[cfg(windows)]
    #[test]
    fn pictures_stay_on_the_card() {
        let i = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..Default::default()
        });
        let wait = futures::executor::block_on::<_>;
        let Ok(a) = wait(i.request_adapter(&Default::default())) else {
            return println!("no DirectX 12 here");
        };
        let Ok((device, queue)) =
            futures::executor::block_on(a.request_device(&Default::default()))
        else {
            return println!("no device here");
        };
        let size = wgpu::Extent3d {
            width: 256,
            height: 144,
            depth_or_array_layers: 1,
        };
        let page = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let copy = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 1024 * 144,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut p = Projector::new(&device, &queue, FORMAT);
        let film = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../engine/tests/media/both.mp4"
        );
        let Ok(screen) = Screen::open(&film.replace('/', "\\")) else {
            return println!("no Media Foundation here");
        };
        screen.volume(0.0);
        let bounds = Rectangle::with_size(iced::Size::new(256.0, 144.0));
        let viewport = Viewport::with_physical_size(iced::Size::new(256, 144), 1.0);
        let (began, mut seen) = (Instant::now(), 0);
        let mut last = 0;
        while seen < 12 && began.elapsed() < Duration::from_secs(8) {
            let shot = Shot {
                frame: screen.frames.newest(),
                frames: screen.frames.clone(),
                // Black and white at the end, so that the shader is looked at too.
                look: Look {
                    saturation: if seen > 6 { 0.0 } else { 1.0 },
                    ..Default::default()
                },
            };
            shot.prepare(&mut p, &device, &queue, &bounds, &viewport);
            let mut e = device.create_command_encoder(&Default::default());
            let view = page.create_view(&Default::default());
            let mut pass = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            shot.draw(&p, &mut pass);
            drop(pass);
            let rows = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(1024),
                rows_per_image: None,
            };
            let to = wgpu::TexelCopyBufferInfo {
                buffer: &copy,
                layout: rows,
            };
            e.copy_texture_to_buffer(page.as_image_copy(), to, size);
            queue.submit([e.finish()]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            if shot.frame.number != last {
                last = shot.frame.number;
                seen += 1;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        if !screen.now().ready {
            return println!("this Windows plays no films");
        }
        assert!(seen >= 12, "only {seen} pictures came");
        let f = screen.frames.newest();
        println!("on the card: {}, {:?}", f.card.is_some(), a.get_info().name);
        if a.get_info().device_type != wgpu::DeviceType::Cpu {
            assert!(f.card.is_some(), "they went through the memory");
        }
        copy.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let bytes = copy.slice(..).get_mapped_range();
        let light = bytes
            .chunks(4)
            .filter(|c| c[..3].iter().any(|v| *v > 40))
            .count();
        assert!(light > 256 * 144 / 4, "the page stays dark: {light}");
        let grey = |c: &[u8]| c[..3].iter().max().unwrap() - c[..3].iter().min().unwrap() < 4;
        assert!(bytes.chunks(4).all(grey), "colours are left");
    }
}
