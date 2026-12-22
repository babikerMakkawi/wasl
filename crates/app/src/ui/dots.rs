//! The living dots behind the window. The graphics card pulls each to its place with a
//! spring (`move_dots` in dots.wgsl) and draws them all in one go. They rest while nobody
//! looks, so they cost nothing in the background.

use crate::ui::look::{Motion, Shape};
use crate::ui::style::Palette;
use iced::time::{Duration, Instant};
use iced::widget::shader::{self, Pipeline, Primitive, Viewport};
use iced::{Event, Rectangle, mouse, touch, window};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use wgpu::util::DeviceExt;

/// Everything about how the dots move and look. Forces are per picture at 60 a second, and
/// lengths in points, as on a screen without scaling.
struct Tuning {
    /// How hard a dot is pulled home: each has its own strength between these, so they
    /// arrive one after the other. Below 0.007 they would not swing, and the way
    /// `move_dots` reckons does not hold.
    stiffness: (f32, f32),
    /// What is left of the speed after each picture.
    damping: f32,
    /// How near the pointer has to be, and how hard it pushes right beside it.
    reach: f32,
    push: f32,
    /// A click on a free place: the speed away from it, times something between these.
    burst: f32,
    burst_share: (f32, f32),
    /// The smallest and the largest dot.
    size: (f32, f32),
    /// Where the shape itself moves less than this in one picture, dots go along at once.
    along: f32,
    /// Seconds: after a rest or a hiccup no more than this goes by.
    longest: f32,
    /// How fast size and brightness of a new shape come, in shapes a second.
    look: f32,
    /// Fewer dots if pictures take longer than this many seconds on average, though they
    /// were wanted sooner. Never fewer than `fewest`.
    slow: f32,
    fewest: usize,
    /// Seconds after the last touch, click or change that every picture is drawn. Later only
    /// so many as it takes for a movement of one point: nobody sees more.
    lively: f32,
    /// Seconds without a touch, and without a download, after which all of it comes to rest,
    /// and how long that takes. Then nothing is drawn at all.
    patience: f32,
    settle: f32,
}

const TUNING: Tuning = Tuning {
    stiffness: (0.018, 0.048),
    damping: 0.86,
    reach: 70.0,
    push: 4.5,
    burst: 26.0,
    burst_share: (0.4, 1.4),
    size: (1.0, 2.1),
    along: 12.0,
    longest: 0.05,
    look: 1.5,
    slow: 0.024,
    fewest: 4_000,
    lively: 1.5,
    patience: 60.0,
    settle: 4.0,
};

/// `energy` while nothing is downloading.
pub const IDLE: f32 = 0.1;
/// Bytes of a `Dot` in dots.wgsl.
const PLACE: u64 = 48;
/// Columns and rows for the shape that fills the whole screen.
const GRID: (usize, usize) = (255, 141);
const DOTS: usize = GRID.0 * GRID.1;

/// Where the shape sits: centre and size, as shares of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub bright: f32,
}

/// What the window wants to show right now.
#[derive(Clone, Debug)]
pub struct Dots {
    pub shape: Shape,
    pub spot: Spot,
    pub motion: Motion,
    pub follow: bool,
    /// False in the background: the last picture stays, nothing is computed.
    pub awake: bool,
    /// This computer was told to move less: the shape stands still.
    pub still: bool,
    /// 0 to 1: how fast it flows.
    pub energy: f32,
    pub problem: bool,
    /// How much of the chosen file is here, 0 to 1.
    pub here: f32,
    pub palette: Palette,
}

/// What moves between two pictures.
#[derive(Debug)]
pub struct State {
    last: Option<Instant>,
    time: f32,
    from: Shape,
    to: Shape,
    morph: f32,
    spot: Option<Spot>,
    energy: f32,
    problem: f32,
    /// Where the soft lens is, and how strong. It glides after `target`.
    mouse: (f32, f32, f32),
    target: Option<(f32, f32)>,
    still: f32,
    click: (f32, f32, f32),
    /// The mouse or a finger, while it is there.
    pointer: Option<(f32, f32)>,
    clicks: u32,
    /// Tells the card one window from the next, and one step from the next.
    born: u32,
    steps: u32,
    /// Pictures at 60 a second that the last step stands for.
    gone: f32,
    /// How many dots this computer manages, and how it went lately.
    count: usize,
    pace: Pace,
    /// Seconds since something happened to the dots, and since anybody touched the window.
    calm: f32,
    alone: f32,
    /// 1: it flows. 0: it has come to rest.
    awake: f32,
    /// When the picture after the last one was wanted.
    wanted: f32,
}

/// How long pictures take.
#[derive(Debug, Default)]
struct Pace {
    average: f32,
    /// Seconds that it has been too slow, or fast enough, without a break.
    slow: f32,
    fine: f32,
    /// As many were too much before.
    most: Option<usize>,
}

impl Pace {
    /// One took this long, and was `wanted` after so long. The number of dots from now on.
    fn count(&mut self, count: usize, took: f32, wanted: f32) -> usize {
        if took > 0.25 {
            return count; // it was asleep
        }
        if self.average == 0.0 {
            self.average = wanted;
        }
        self.average += (took - self.average) * 0.05;
        if self.average > TUNING.slow.max(wanted * 1.5) {
            (self.slow, self.fine) = (self.slow + took, 0.0);
        } else {
            (self.slow, self.fine) = (0.0, self.fine + took);
        }
        if self.slow > 1.0 {
            self.slow = 0.0;
            self.most = Some(count);
            return (count * 3 / 4).max(TUNING.fewest);
        }
        // Something else may have kept it busy. A few come back, but not as many as before.
        if self.fine > 8.0 {
            self.fine = 0.0;
            let most = self.most.map_or(DOTS, |m| m * 9 / 10);
            return (count * 11 / 10).min(most).max(count);
        }
        count
    }
}

static BORN: AtomicU32 = AtomicU32::new(1);

impl Default for State {
    fn default() -> Self {
        State {
            last: None,
            time: 20.0,
            from: Shape::Dust,
            to: Shape::Dust,
            morph: 1.0,
            spot: None,
            energy: 0.3,
            problem: 0.0,
            mouse: (0.0, 0.0, 0.0),
            target: None,
            still: 9.0,
            click: (0.0, 0.0, -99.0),
            pointer: None,
            clicks: 0,
            born: BORN.fetch_add(1, Relaxed),
            steps: 0,
            gone: 0.0,
            count: DOTS,
            pace: Pace::default(),
            calm: 0.0,
            alone: 0.0,
            awake: 1.0,
            wanted: 0.016,
        }
    }
}

impl State {
    /// Somebody is there, and the dots have something to do.
    fn touched<M>(&mut self) -> Option<shader::Action<M>> {
        let slept = self.awake < 1.0 || self.calm >= TUNING.lively;
        (self.calm, self.alone) = (0.0, 0.0);
        // The next picture may be a while away.
        slept.then(shader::Action::request_redraw)
    }

    fn burst(&mut self, at: (f32, f32)) {
        self.click = (at.0, at.1, self.time);
        self.clicks = self.clicks.wrapping_add(1);
    }

    fn step(&mut self, d: &Dots, now: Instant) {
        if cfg!(test) && self.last.is_none() {
            (self.from, self.to) = (d.shape, d.shape); // pictures show the shape, not how it forms
        }
        let gone = self.last.map_or(0.0, |l| (now - l).as_secs_f32());
        self.last = Some(now);
        // After a rest, go on from where it was instead of jumping.
        let dt = gone.min(TUNING.longest);
        self.gone = dt * 60.0;
        self.steps = self.steps.wrapping_add(1);
        self.count = self.pace.count(self.count, gone, self.wanted);
        self.calm += dt;
        self.alone += gone.min(1.0);
        let spot = self.spot.unwrap_or(d.spot);
        let glides = (spot.x - d.spot.x).abs() + (spot.y - d.spot.y).abs() > 0.004
            || (spot.size - d.spot.size).abs() > 0.002;
        let turns = (f32::from(u8::from(d.problem)) - self.problem).abs() > 0.02;
        if self.to != d.shape || glides || turns {
            self.calm = 0.0;
        }
        let rests = self.alone > TUNING.patience && d.energy <= IDLE;
        let way = if rests { -dt } else { dt * 4.0 };
        self.awake = (self.awake + way / TUNING.settle).clamp(0.0, 1.0);
        let near = |speed: f32| 1.0 - (-dt * speed).exp();
        self.energy += (d.energy - self.energy) * near(1.8);
        self.problem += (f32::from(u8::from(d.problem)) - self.problem) * near(3.0);
        let calm = if d.motion == Motion::Calm { 0.4 } else { 1.0 };
        self.time += dt * calm * (0.35 + 1.25 * self.energy) * self.awake;
        // The lens glides instead of jumping, and melts away when the mouse
        // rests or leaves.
        self.still += dt;
        if let Some((x, y)) = self.target {
            if self.mouse.2 < 0.02 {
                (self.mouse.0, self.mouse.1) = (x, y);
            }
            self.mouse.0 += (x - self.mouse.0) * near(6.5);
            self.mouse.1 += (y - self.mouse.1) * near(6.5);
        }
        let wanted = if self.still < 1.2 { 1.0 } else { 0.0 };
        let speed = if wanted > 0.0 { 3.0 } else { 1.1 };
        self.mouse.2 += (wanted - self.mouse.2) * near(speed);
        // The dots find their new places by themselves, from wherever they are.
        if self.to != d.shape {
            (self.from, self.to, self.morph) = (self.to, d.shape, 0.0);
        }
        self.morph = (self.morph + dt * TUNING.look).min(1.0);
        let spot = self.spot.get_or_insert(d.spot);
        for (a, b) in [
            (&mut spot.x, d.spot.x),
            (&mut spot.y, d.spot.y),
            (&mut spot.size, d.spot.size),
            (&mut spot.bright, d.spot.bright),
        ] {
            *a += (b - *a) * near(3.8);
        }
    }
}

/// How far the dots of a shape go by themselves, in sizes of it for each second of `time`.
fn drift(s: Shape) -> f32 {
    match s {
        Shape::Auto | Shape::Ring | Shape::Ribbons => 0.15,
        Shape::Blob | Shape::Galaxy => 0.28,
        Shape::Dust => 0.05,
        Shape::Arrow => 0.12,
        Shape::Screen => 0.0,
    }
}

impl Dots {
    /// Until the next picture. None: nothing moves, so none is needed. The numbers are a
    /// little shorter than one, two and three pictures of a usual screen, to hit them.
    fn pause(&self, s: &State, height: f32) -> Option<Duration> {
        let ms = Duration::from_millis;
        if self.still || self.motion == Motion::Off {
            return None;
        }
        if s.calm < TUNING.lively {
            return Some(ms(16));
        }
        if s.awake == 0.0 {
            return None;
        }
        let points = drift(s.to) * self.spot.size * height * (0.35 + 1.25 * s.energy);
        Some(ms(match self.motion {
            Motion::Calm => 46,
            _ if points > 40.0 => 16,
            _ if s.to == Shape::Screen => 46,
            _ => 30,
        }))
    }
}

impl<M> shader::Program<M> for Dots {
    type State = State;
    type Primitive = Picture;

    fn update(
        &self,
        s: &mut State,
        event: &Event,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Option<shader::Action<M>> {
        let place = |p: iced::Point| {
            (
                (p.x - bounds.x) / bounds.width * 2.0 - 1.0,
                1.0 - (p.y - bounds.y) / bounds.height * 2.0,
            )
        };
        // Nothing is ever captured: clicks and scrolling belong to the page.
        match event {
            Event::Mouse(mouse::Event::CursorMoved { position })
            | Event::Touch(touch::Event::FingerMoved { position, .. })
                if self.follow =>
            {
                s.target = Some(place(*position));
                s.pointer = s.target;
                s.still = 0.0;
                s.touched()
            }
            Event::Mouse(mouse::Event::ButtonPressed(_)) if self.follow => {
                s.burst(s.target.unwrap_or_default());
                s.touched()
            }
            Event::Touch(touch::Event::FingerPressed { position, .. }) if self.follow => {
                s.target = Some(place(*position));
                s.pointer = s.target;
                s.still = 0.0;
                s.burst(place(*position));
                s.touched()
            }
            Event::Mouse(mouse::Event::CursorLeft)
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. }) => {
                s.pointer = None;
                s.touched()
            }
            Event::Window(window::Event::RedrawRequested(now)) if self.awake => {
                if self.still || self.motion == Motion::Off {
                    return None;
                }
                s.step(self, *now);
                let pause = self.pause(s, bounds.height)?;
                s.wanted = pause.as_secs_f32();
                Some(shader::Action::request_redraw_at(*now + pause))
            }
            // Without `follow` the dots do not care, but they do wake up.
            Event::Mouse(_) | Event::Touch(_) | Event::Keyboard(_) if s.awake < 1.0 => {
                s.alone = 0.0;
                Some(shader::Action::request_redraw())
            }
            Event::Mouse(_) | Event::Touch(_) | Event::Keyboard(_) => {
                s.alone = 0.0;
                None
            }
            _ => None,
        }
    }

    fn draw(&self, s: &State, _: mouse::Cursor, bounds: Rectangle) -> Picture {
        // A still window, or one that has just opened, shows the final shape.
        let still = s.last.is_none() || self.still;
        let spot = s.spot.filter(|_| !still).unwrap_or(self.spot);
        let (energy, problem) = match still {
            true => (self.energy, f32::from(u8::from(self.problem))),
            false => (s.energy, s.problem),
        };
        let (from, morph) = if still {
            (self.shape, 1.0)
        } else {
            (s.from, s.morph)
        };
        let to = if still { self.shape } else { s.to };
        let p = &self.palette;
        let rgb = |c: iced::Color| [c.r, c.g, c.b, 1.0];
        let light = !p.dark;
        let t = &TUNING;
        let pointer = s.pointer.filter(|_| self.follow).unwrap_or_default();
        let there = self.follow && s.pointer.is_some();
        let lens = if self.still { 0.0 } else { s.mouse.2.min(1.0) };
        let on = |b: bool| f32::from(u8::from(b));
        Picture {
            scene: [
                [s.time, morph, number(from), number(to)],
                [energy, problem, self.here, 1.0],
                [p.glow * spot.bright, spot.size * 2.0, lens, s.click.2],
                [bounds.width, bounds.height, GRID.0 as f32, GRID.1 as f32],
                [s.mouse.0, s.mouse.1, spot.x * 2.0 - 1.0, 1.0 - spot.y * 2.0],
                [s.click.0, s.click.1, on(light), 1.0],
                rgb(if light { p.accent } else { p.fill }),
                rgb(p.second),
                rgb(p.problem),
                [t.stiffness.0, t.stiffness.1, t.damping, t.reach],
                [t.push, t.burst, t.burst_share.0, t.burst_share.1],
                [t.size.0, t.size.1, t.along, 0.0],
                [pointer.0, pointer.1, on(there), 0.0],
                [s.gone, 0.0, 0.0, 0.0],
            ],
            // The screen of dots is a grid; it would get holes.
            // The screen of dots is a grid: with fewer it would get holes, and more are never
            // seen. While it comes or goes the others are needed too.
            count: match (from, to) {
                (Shape::Screen, Shape::Screen) => ON_SCREEN,
                _ if to == Shape::Screen && morph >= 1.0 => ON_SCREEN,
                _ if to == Shape::Screen => DOTS,
                _ => s.count,
            } as u32,
            rests: still,
            born: s.born,
            step: s.steps,
            clicks: s.clicks,
        }
    }
}

fn number(s: Shape) -> f32 {
    match s {
        Shape::Auto | Shape::Ring => 1.0,
        Shape::Ribbons => 2.0,
        Shape::Blob => 3.0,
        Shape::Galaxy => 4.0,
        Shape::Dust => 5.0,
        Shape::Arrow => 6.0,
        Shape::Screen => 7.0,
    }
}

type Scene = [[f32; 4]; 14];

/// One frame.
#[derive(Debug)]
pub struct Picture {
    /// Exactly the `Scene` of dots.wgsl. What is still zero there only the card's side knows.
    scene: Scene,
    count: u32,
    /// Everybody is at home: there are no steps.
    rests: bool,
    born: u32,
    step: u32,
    clicks: u32,
}

pub struct Painter {
    format: wgpu::TextureFormat,
    parts: Arc<OnceLock<Parts>>,
    begun: bool,
    /// What was moved last: window, step, clicks, shape.
    last: Option<(u32, u32, u32, f32)>,
}

/// All that the card needs. It takes the driver a moment to make it, so that happens beside
/// the window: the page is there at once, and the dots come together a little later.
struct Parts {
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    /// On black, on white. Made when it is needed.
    draw: [OnceLock<wgpu::RenderPipeline>; 2],
    scene: wgpu::Buffer,
    group: wgpu::BindGroup,
    dots: wgpu::Buffer,
    /// Place and speed of every dot.
    places: wgpu::Buffer,
    springs: Option<(wgpu::ComputePipeline, wgpu::BindGroup)>,
}

fn bytes(v: &[[f32; 4]]) -> Vec<u8> {
    v.iter().flatten().flat_map(|f| f.to_ne_bytes()).collect()
}

/// The same without asking for memory, as it happens with every picture.
fn plain(v: &Scene) -> [u8; size_of::<Scene>()] {
    let mut all = [0; size_of::<Scene>()];
    for (to, f) in all
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(v.iter().flatten())
    {
        *to = f.to_ne_bytes();
    }
    all
}

/// Is it seen in the shape that fills the whole screen?
fn on_screen(d: &[f32; 4]) -> bool {
    let cell = |v: f32, n: usize| (v * n as f32) as usize;
    cell(d[0], GRID.0) % 2 == 0 && cell(d[1], GRID.1) % 2 == 0
}
const ON_SCREEN: usize = GRID.0.div_ceil(2) * GRID.1.div_ceil(2);

/// Every dot: its place on the grid and two random numbers. In no order, so that any first
/// part of them forms the same shapes, only thinner.
fn cloud() -> Vec<[f32; 4]> {
    let mut seed = 7u32;
    let mut random = || {
        seed = seed.wrapping_add(0x6D2B_79F5);
        let mut x = (seed ^ (seed >> 15)).wrapping_mul(1 | seed);
        x = x.wrapping_add((x ^ (x >> 7)).wrapping_mul(61 | x)) ^ x;
        (x ^ (x >> 14)) as f32 / u32::MAX as f32
    };
    let mut all: Vec<_> = (0..DOTS)
        .map(|i| {
            [
                ((i % GRID.0) as f32 + 0.5) / GRID.0 as f32,
                ((i / GRID.0 % GRID.1) as f32 + 0.5) / GRID.1 as f32,
                random(),
                random(),
            ]
        })
        .collect();
    for i in (1..DOTS).rev() {
        all.swap(i, ((random() * (i + 1) as f32) as usize).min(i));
    }
    // The screen of dots shows every second column and row: those come first.
    all.sort_by_key(|d| !on_screen(d));
    all
}

impl Pipeline for Painter {
    fn new(device: &wgpu::Device, _: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        crate::player::cinema::remember_card(device);
        Painter {
            format,
            parts: Arc::default(),
            begun: false,
            last: None,
        }
    }
}

impl Painter {
    /// What is needed to draw on black or white, as soon as it is there.
    fn parts(&mut self, device: &wgpu::Device, light: bool, wait: bool) -> Option<&Parts> {
        if !self.begun {
            self.begun = true;
            let (to, device, format) = (self.parts.clone(), device.clone(), self.format);
            let work = move || {
                let _ = to.set(Parts::new(&device, format, light));
            };
            // Without another thread it takes its time here.
            let other = std::thread::Builder::new().name("dots".into());
            if other.spawn(work.clone()).is_err() {
                work();
            }
        }
        if wait {
            self.parts.wait();
        }
        let p = self.parts.get()?;
        p.draw[light as usize].get_or_init(|| {
            let springs = p.springs.is_some();
            Parts::pipeline(device, &p.module, &p.layout, self.format, light, springs)
        });
        Some(p)
    }
}

impl Parts {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, light: bool) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("thrust dots"),
            source: wgpu::ShaderSource::Wgsl(include_str!("dots.wgsl").into()),
        });
        let scene = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("thrust scene"),
            size: size_of::<Scene>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let dots = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("thrust cloud"),
            contents: &bytes(&cloud()),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
        });
        let places = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("thrust places"),
            size: DOTS as u64 * PLACE,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: scene.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        // Every card that Windows draws with has this. An old one elsewhere may not: there the
        // dots are always at home.
        let limits = device.limits();
        let able = limits.max_compute_workgroups_per_dimension > 0
            && limits.max_storage_buffers_per_shader_stage >= 2;
        let spring = || {
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("thrust springs"),
                layout: None,
                module: &module,
                entry_point: Some("move_dots"),
                compilation_options: Default::default(),
                cache: None,
            });
            let buffers = [&scene, &dots, &places];
            let entries: [_; 3] = std::array::from_fn(|i| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: buffers[i].as_entire_binding(),
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            (pipeline, group)
        };
        // Two halves of the work, side by side.
        let (springs, pipeline) = std::thread::scope(|all| {
            let springs = able.then(|| all.spawn(spring));
            let pipeline = Parts::pipeline(device, &module, &layout, format, light, able);
            (springs.and_then(|s| s.join().ok()), pipeline)
        });
        let p = Parts {
            module,
            layout,
            draw: Default::default(),
            scene,
            group,
            dots,
            places,
            springs,
        };
        let _ = p.draw[light as usize].set(pipeline);
        p
    }

    fn pipeline(
        device: &wgpu::Device,
        module: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        light: bool,
        springs: bool,
    ) -> wgpu::RenderPipeline {
        // Light adds up on black; on white, dots cover.
        let dst_factor = match light {
            true => wgpu::BlendFactor::OneMinusSrcAlpha,
            false => wgpu::BlendFactor::One,
        };
        let part = |src_factor, dst_factor| wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("thrust dots"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(if springs { "vs" } else { "vs_home" }),
                compilation_options: Default::default(),
                buffers: &[
                    wgpu::VertexBufferLayout {
                        array_stride: 16,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x4],
                    },
                    wgpu::VertexBufferLayout {
                        array_stride: PLACE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x4,
                                offset: 0,
                                shader_location: 1,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x4,
                                offset: 32,
                                shader_location: 2,
                            },
                        ],
                    },
                ],
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: part(wgpu::BlendFactor::SrcAlpha, dst_factor),
                        alpha: part(wgpu::BlendFactor::Zero, wgpu::BlendFactor::One),
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        })
    }
}

impl Primitive for Picture {
    type Pipeline = Painter;

    fn prepare(
        &self,
        p: &mut Painter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _: &Rectangle,
        viewport: &Viewport,
    ) {
        let mut scene = self.scene;
        // On a fine screen a dot may be finer too.
        let real = viewport.scale_factor();
        scene[1][3] = if real < 1.25 { 1.0 } else { 0.85 };
        scene[5][3] = real;
        let shape = scene[0][3];
        let now = (self.born, self.step, self.clicks, shape);
        let last = p.last;
        let light = scene[5][2] > 0.5;
        let wait = self.rests || cfg!(test);
        let Some(parts) = p.parts(device, light, wait) else {
            return;
        };
        let old = last.filter(|l| l.0 == self.born && !self.rests);
        // A window may be drawn twice for one step.
        let go = old.is_none_or(|l| l.1 != self.step);
        if go {
            let on = |b: bool| f32::from(u8::from(b));
            scene[13][1] = on(old.is_none());
            scene[13][2] = on(old.is_some_and(|l| l.2 != self.clicks));
            scene[13][3] = on(old.is_none_or(|l| l.3 != shape));
        }
        if self.rests {
            (scene[0][2], scene[13][0]) = (shape, 0.0);
        }
        queue.write_buffer(&parts.scene, 0, &plain(&scene));
        if go && let Some((pipeline, group)) = &parts.springs {
            let mut all = device.create_command_encoder(&Default::default());
            let mut pass = all.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(self.count.div_ceil(64), 1, 1);
            drop(pass);
            queue.submit([all.finish()]);
        }
        p.last = (!self.rests).then_some(now);
    }

    fn draw(&self, p: &Painter, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let light = self.scene[5][2] > 0.5;
        let Some(p) = p.parts.get() else {
            return true;
        };
        let Some(pipeline) = p.draw[light as usize].get() else {
            return true;
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &p.group, &[]);
        pass.set_vertex_buffer(0, p.dots.slice(..));
        pass.set_vertex_buffer(1, p.places.slice(..));
        pass.draw(0..4, 0..self.count);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_follow_and_rest() {
        let mut d = Dots {
            shape: Shape::Ring,
            spot: Spot {
                x: 0.5,
                y: 0.5,
                size: 0.3,
                bright: 1.0,
            },
            motion: Motion::Full,
            follow: true,
            awake: true,
            still: false,
            energy: 1.0,
            problem: true,
            here: 1.0,
            palette: crate::ui::look::Looks::default().palette(true),
        };
        let mut s = State::default();
        let mut now = Instant::now();
        let mut run = |s: &mut State, d: &Dots, n| {
            for _ in 0..n {
                now += Duration::from_millis(16);
                s.step(d, now);
            }
        };
        run(&mut s, &d, 200);
        assert!(s.to == Shape::Ring && s.morph == 1.0);
        assert!(s.problem > 0.95 && s.energy > 0.95);
        // A new shape begins at once, even in the middle of the last change.
        d.shape = Shape::Galaxy;
        run(&mut s, &d, 1);
        d.shape = Shape::Blob;
        run(&mut s, &d, 10);
        assert!((s.from, s.to) == (Shape::Galaxy, Shape::Blob) && s.morph < 1.0);
        run(&mut s, &d, 300);
        assert!(s.to == Shape::Blob && s.morph == 1.0);
        // The lens eases in, follows, and melts away again.
        s.target = Some((0.5, 0.5));
        s.still = 0.0;
        run(&mut s, &d, 1);
        assert!(s.mouse.2 < 0.1, "no jump");
        run(&mut s, &d, 60);
        assert!(s.mouse.2 > 0.8 && (s.mouse.0 - 0.5).abs() < 0.01);
        run(&mut s, &d, 600);
        assert!(s.mouse.2 < 0.01);
        // An hour in the background is not an hour of movement.
        let before = s.time;
        s.step(&d, Instant::now() + Duration::from_secs(3600));
        assert!(s.time - before < 1.0);
        assert_eq!(cloud().len(), DOTS);
        assert!(cloud().iter().flatten().all(|v| (0.0..=1.0).contains(v)));
    }

    /// The real card, and what it did with the dots.
    struct Card {
        device: wgpu::Device,
        queue: wgpu::Queue,
        painter: Painter,
        state: State,
        now: Instant,
        /// Size of the window, in points.
        size: (f32, f32),
    }

    /// Place and home of a dot.
    type Seen = ([f32; 2], [f32; 2]);

    impl Card {
        fn new() -> Option<Self> {
            let i = wgpu::Instance::new(&wgpu::InstanceDescriptor {
                backends: wgpu::Backends::DX12 | wgpu::Backends::VULKAN | wgpu::Backends::METAL,
                ..Default::default()
            });
            let wait = futures::executor::block_on(i.request_adapter(&Default::default()));
            let a = wait.ok()?;
            let wait = futures::executor::block_on(a.request_device(&Default::default()));
            let (device, queue) = wait.ok()?;
            let mut painter = Painter::new(&device, &queue, wgpu::TextureFormat::Bgra8Unorm);
            painter.parts(&device, false, true)?.springs.as_ref()?;
            Some(Card {
                device,
                queue,
                painter,
                state: State::default(),
                now: Instant::now(),
                size: (1200.0, 800.0),
            })
        }
        /// Lets time go by, in steps of so many milliseconds.
        fn run(&mut self, d: &Dots, steps: usize, ms: f32) {
            for _ in 0..steps {
                self.now += Duration::from_secs_f32(ms / 1000.0);
                self.state.step(d, self.now);
                let bounds = Rectangle::with_size(iced::Size::new(self.size.0, self.size.1));
                let shot =
                    shader::Program::<()>::draw(d, &self.state, mouse::Cursor::Unavailable, bounds);
                let real = iced::Size::new(self.size.0 as u32, self.size.1 as u32);
                let view = Viewport::with_physical_size(real, 1.0);
                shot.prepare(&mut self.painter, &self.device, &self.queue, &bounds, &view);
                // Drawn twice, moved once.
                shot.prepare(&mut self.painter, &self.device, &self.queue, &bounds, &view);
            }
        }
        fn see(&self) -> Vec<Seen> {
            let long = DOTS as u64 * PLACE;
            let copy = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: long,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut e = self.device.create_command_encoder(&Default::default());
            e.copy_buffer_to_buffer(&self.painter.parts.wait().places, 0, &copy, 0, long);
            self.queue.submit([e.finish()]);
            copy.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            let raw = copy.slice(..).get_mapped_range();
            let one = |c: &[u8], n: usize| f32::from_ne_bytes(c[n * 4..][..4].try_into().unwrap());
            let all = raw.chunks(PLACE as usize);
            all.map(|c| ([one(c, 0), one(c, 1)], [one(c, 4), one(c, 5)]))
                .collect()
        }
    }

    fn far(a: [f32; 2], b: [f32; 2]) -> f32 {
        (a[0] - b[0]).hypot(a[1] - b[1])
    }
    /// The dot that is farthest from its home.
    fn astray(all: &[Seen]) -> f32 {
        all.iter().map(|(a, b)| far(*a, *b)).fold(0.0, f32::max)
    }

    fn galaxy() -> Dots {
        Dots {
            shape: Shape::Galaxy,
            spot: Spot {
                x: 0.5,
                y: 0.5,
                size: 0.3,
                bright: 1.0,
            },
            motion: Motion::Full,
            follow: true,
            awake: true,
            still: false,
            energy: 1.0,
            problem: false,
            here: 1.0,
            palette: crate::ui::look::Looks::default().palette(true),
        }
    }

    #[test]
    fn dots_are_on_springs() {
        let Some(mut c) = Card::new() else {
            return println!("no card here");
        };
        let mut d = galaxy();
        c.run(&d, 240, 16.0);
        assert!(astray(&c.see()) < 0.1, "the turning shape is not smeared");

        // Another shape: nobody jumps, and after a while everybody is there.
        for shape in [
            Shape::Ring,
            Shape::Blob,
            Shape::Ribbons,
            Shape::Dust,
            Shape::Arrow,
            Shape::Screen,
            Shape::Galaxy,
        ] {
            let before = c.see();
            d.shape = shape;
            c.run(&d, 1, 16.0);
            let after = c.see();
            let jump = before.iter().zip(&after).map(|(a, b)| far(a.0, b.0));
            assert!(jump.fold(0.0, f32::max) < 80.0, "{shape:?}: one jumped");
            assert!(astray(&after) > 100.0);
            c.run(&d, 240, 16.0);
            let mut all = c.see();
            if shape == Shape::Screen {
                all.truncate(ON_SCREEN); // nobody looks after the others
            }
            let left = astray(&all);
            assert!(left < 0.5, "{shape:?}: {left} from home");
        }

        // The pointer: they make room, and come back when it goes.
        let at = [0.3, 0.1];
        let middle = [at[0] * 600.0, at[1] * 400.0];
        let near = |all: &[Seen], r: f32| all.iter().filter(|s| far(s.0, middle) < r).count();
        let before = near(&c.see(), 35.0);
        c.state.pointer = Some((at[0], at[1]));
        c.run(&d, 120, 16.0);
        let all = c.see();
        assert!(
            before > 100 && near(&all, 35.0) < before / 3,
            "{before} before, {} now",
            near(&all, 35.0)
        );
        for s in &all {
            // Some have just been pushed, and the shape carried them on.
            let calm = far(s.1, middle) > 160.0;
            assert!(!calm || far(s.0, s.1) < 1.0, "beyond its reach");
        }
        c.state.pointer = None;
        c.run(&d, 240, 16.0);
        assert!(astray(&c.see()) < 0.5);

        // A click: away from it, and home again, without trembling at the end.
        c.state.burst((0.0, 0.0));
        let before = c.see();
        c.run(&d, 4, 16.0);
        let out = |s: &Seen| s.0[0].hypot(s.0[1]);
        let after = c.see();
        let more = before.iter().zip(&after);
        let more = more.filter(|(a, b)| out(b) > out(a) + 20.0).count();
        assert!(more > DOTS * 9 / 10, "{more} went away");
        c.run(&d, 300, 16.0);
        assert!(astray(&c.see()) < 0.1);

        // Larger window, and an hour asleep: nothing flies about.
        c.now += Duration::from_secs(3600);
        c.run(&d, 1, 16.0);
        assert!(astray(&c.see()) < 0.5);
        c.size = (1210.0, 806.0);
        c.run(&d, 1, 16.0);
        assert!(astray(&c.see()) < 0.5);

        // Asked to move less: no springs at all.
        d.still = true;
        c.run(&d, 1, 16.0);
        assert!(c.painter.last.is_none());
    }

    #[test]
    fn the_same_on_every_screen() {
        // A burst, seen at 30, 60, 120 and 144 pictures a second after a third of one.
        let play = |rate: usize| -> Option<Vec<Seen>> {
            let mut c = Card::new()?;
            let d = galaxy();
            c.run(&d, 5, 16.0);
            c.state.pointer = Some((0.3, 0.1));
            c.state.burst((0.1, 0.0));
            c.run(&d, rate / 3, 1000.0 / rate as f32);
            Some(c.see())
        };
        let Some(right) = play(60) else {
            return println!("no card here");
        };
        for rate in [30, 120, 144] {
            let other = play(rate).unwrap();
            let mut off: Vec<_> = right
                .iter()
                .zip(&other)
                .map(|(a, b)| {
                    far(
                        [a.0[0] - a.1[0], a.0[1] - a.1[1]],
                        [b.0[0] - b.1[0], b.0[1] - b.1[1]],
                    )
                })
                .collect();
            off.sort_by(f32::total_cmp);
            let (half, most) = (off[DOTS / 2], off[DOTS * 98 / 100]);
            println!("{rate}: {half} {most}");
            assert!(half < 0.5 && most < 6.0, "{rate} a second: {half}, {most}");
        }
    }

    #[test]
    fn no_picture_that_nobody_needs() {
        let mut d = galaxy();
        d.energy = IDLE;
        let mut s = State::default();
        let mut now = Instant::now();
        let mut run = |s: &mut State, d: &Dots, secs: f32| {
            let mut n = 0;
            let mut left = secs;
            while left > 0.0 {
                let Some(p) = d.pause(s, 700.0) else { break };
                now += p;
                left -= p.as_secs_f32();
                s.step(d, now);
                n += 1;
            }
            n
        };
        assert!(run(&mut s, &d, 1.0) > 55, "it is just forming");
        run(&mut s, &d, 2.0);
        assert!((25..40).contains(&run(&mut s, &d, 1.0)), "it only turns");
        // Somebody moves the mouse.
        assert!(s.touched::<()>().is_some() && s.touched::<()>().is_none());
        assert!(run(&mut s, &d, 1.0) > 55);
        // Nobody is there: it comes to rest, without a jolt, and nothing is drawn.
        run(&mut s, &d, 200.0);
        assert!(s.awake == 0.0 && run(&mut s, &d, 10.0) == 0);
        assert!(s.touched::<()>().is_some());
        run(&mut s, &d, 3.0);
        assert_eq!(s.awake, 1.0);
        // While something downloads it goes on, the faster the livelier.
        d.energy = 1.0;
        run(&mut s, &d, 200.0);
        assert!(s.awake == 1.0 && run(&mut s, &d, 1.0) > 55);
        // The grid of dots stands still, only its light changes.
        d.shape = Shape::Screen;
        run(&mut s, &d, 5.0);
        assert!(run(&mut s, &d, 1.0) < 25);
        let first = cloud();
        assert_eq!(first.iter().filter(|d| on_screen(d)).count(), ON_SCREEN);
        assert!(first[..ON_SCREEN].iter().all(on_screen));
        d.motion = Motion::Off;
        assert!(d.pause(&s, 700.0).is_none());
    }

    #[test]
    fn fewer_dots_on_a_slow_computer() {
        let mut p = Pace::default();
        let mut n = DOTS;
        for _ in 0..2000 {
            n = p.count(n, 0.0167, 0.016);
        }
        assert_eq!(n, DOTS);
        n = p.count(n, 5.0, 0.016);
        assert_eq!(n, DOTS, "it was only away");
        for _ in 0..60 {
            n = p.count(n, 0.04, 0.016);
        }
        assert!((DOTS / 2..DOTS).contains(&n), "{n}");
        for _ in 0..2000 {
            n = p.count(n, 0.04, 0.016);
        }
        assert_eq!(n, TUNING.fewest);
        // Calm motion is slow because it wants to be.
        let mut p = Pace::default();
        assert!((0..500).all(|_| p.count(DOTS, 0.042, 0.04) == DOTS));
        assert!(TUNING.stiffness.0 > 0.007);
    }
}
