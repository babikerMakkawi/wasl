//! The living dots behind the window, drawn by the graphics card. They rest
//! while nobody looks, so they cost nothing in the background.

use crate::look::{Motion, Shape};
use crate::style::Palette;
use iced::time::{Duration, Instant};
use iced::widget::shader::{self, Pipeline, Primitive, Viewport};
use iced::{Event, Rectangle, mouse, window};
use wgpu::util::DeviceExt;

const DOTS: usize = 36_000;
/// Columns and rows for the shape that fills the whole screen.
const GRID: (usize, usize) = (255, 141);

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
}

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
        }
    }
}

impl State {
    fn step(&mut self, d: &Dots, now: Instant) {
        if cfg!(test) && self.last.is_none() {
            self.to = d.shape; // pictures show the shape, not how it forms
        }
        let gone = self.last.map_or(0.0, |l| (now - l).as_secs_f32());
        self.last = Some(now);
        // After a rest, go on from where it was instead of jumping.
        let dt = gone.min(0.1);
        let near = |speed: f32| 1.0 - (-dt * speed).exp();
        self.energy += (d.energy - self.energy) * near(1.8);
        self.problem += (f32::from(u8::from(d.problem)) - self.problem) * near(3.0);
        let calm = if d.motion == Motion::Calm { 0.4 } else { 1.0 };
        self.time += dt * calm * (0.35 + 1.25 * self.energy);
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
        if self.to != d.shape && self.morph >= 1.0 {
            (self.from, self.to, self.morph) = (self.to, d.shape, 0.0);
        }
        self.morph = (self.morph + dt * 0.75).min(1.0);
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
        match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) if self.follow => {
                s.target = Some(place(*position));
                s.still = 0.0;
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(_)) if self.follow => {
                let (x, y) = s.target.unwrap_or_default();
                s.click = (x, y, s.time);
                None
            }
            Event::Window(window::Event::RedrawRequested(now)) if self.awake => {
                s.step(self, *now);
                let pause = match self.motion {
                    Motion::Full => 16,
                    Motion::Calm => 40,
                    Motion::Off => return None,
                };
                let next = *now + Duration::from_millis(pause);
                Some(shader::Action::request_redraw_at(next))
            }
            _ => None,
        }
    }

    fn draw(&self, s: &State, _: mouse::Cursor, bounds: Rectangle) -> Picture {
        let spot = s.spot.unwrap_or(self.spot);
        // A still window, or one that has just opened, shows the final shape.
        let still = s.last.is_none();
        let (from, morph) = if still {
            (self.shape, 1.0)
        } else {
            (s.from, s.morph)
        };
        let to = if still { self.shape } else { s.to };
        let p = &self.palette;
        let rgb = |c: iced::Color| [c.r, c.g, c.b, 1.0];
        let light = !p.dark;
        Picture([
            [s.time, morph, number(from), number(to)],
            [s.energy, s.problem, self.here, 1.0],
            [
                p.glow * spot.bright,
                spot.size * 2.0,
                s.mouse.2.min(1.0),
                s.click.2,
            ],
            [bounds.width, bounds.height, GRID.0 as f32, GRID.1 as f32],
            [s.mouse.0, s.mouse.1, spot.x * 2.0 - 1.0, 1.0 - spot.y * 2.0],
            [s.click.0, s.click.1, f32::from(u8::from(light)), 0.0],
            rgb(if light { p.accent } else { p.fill }),
            rgb(p.second),
            rgb(p.problem),
        ])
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

/// One frame: exactly the `Scene` of dots.wgsl.
#[derive(Debug)]
pub struct Picture([[f32; 4]; 9]);

pub struct Painter {
    /// Light adds up on black; on white, dots cover.
    dark: wgpu::RenderPipeline,
    light: wgpu::RenderPipeline,
    scene: wgpu::Buffer,
    group: wgpu::BindGroup,
    dots: wgpu::Buffer,
}

fn bytes(v: &[[f32; 4]]) -> Vec<u8> {
    v.iter().flatten().flat_map(|f| f.to_ne_bytes()).collect()
}

/// Every dot: its place on the grid and two random numbers.
fn cloud() -> Vec<[f32; 4]> {
    let mut seed = 7u32;
    let mut random = || {
        seed = seed.wrapping_add(0x6D2B_79F5);
        let mut x = (seed ^ (seed >> 15)).wrapping_mul(1 | seed);
        x = x.wrapping_add((x ^ (x >> 7)).wrapping_mul(61 | x)) ^ x;
        (x ^ (x >> 14)) as f32 / u32::MAX as f32
    };
    (0..DOTS)
        .map(|i| {
            [
                ((i % GRID.0) as f32 + 0.5) / GRID.0 as f32,
                ((i / GRID.0 % GRID.1) as f32 + 0.5) / GRID.1 as f32,
                random(),
                random(),
            ]
        })
        .collect()
}

impl Pipeline for Painter {
    fn new(device: &wgpu::Device, _: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        crate::cinema::remember_card(device);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("thrust dots"),
            source: wgpu::ShaderSource::Wgsl(include_str!("dots.wgsl").into()),
        });
        let scene = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("thrust scene"),
            size: 9 * 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let dots = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("thrust cloud"),
            contents: &bytes(&cloud()),
            usage: wgpu::BufferUsages::VERTEX,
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
        let all = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let make = |dst_factor| {
            let part = |src_factor, dst_factor| wgpu::BlendComponent {
                src_factor,
                dst_factor,
                operation: wgpu::BlendOperation::Add,
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("thrust dots"),
                layout: Some(&all),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: 16,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x4],
                    }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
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
        };
        Painter {
            dark: make(wgpu::BlendFactor::One),
            light: make(wgpu::BlendFactor::OneMinusSrcAlpha),
            scene,
            group,
            dots,
        }
    }
}

impl Primitive for Picture {
    type Pipeline = Painter;

    fn prepare(
        &self,
        p: &mut Painter,
        _: &wgpu::Device,
        queue: &wgpu::Queue,
        _: &Rectangle,
        viewport: &Viewport,
    ) {
        // The corners are worked out in logical pixels, so the only thing
        // the real resolution changes is how fine a dot may be.
        let mut scene = self.0;
        scene[1][3] = if viewport.scale_factor() < 1.25 {
            1.0
        } else {
            0.85
        };
        queue.write_buffer(&p.scene, 0, &bytes(&scene));
    }

    fn draw(&self, p: &Painter, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let light = self.0[5][2] > 0.5;
        pass.set_pipeline(if light { &p.light } else { &p.dark });
        pass.set_bind_group(0, &p.group, &[]);
        pass.set_vertex_buffer(0, p.dots.slice(..));
        pass.draw(0..4, 0..DOTS as u32);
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
            energy: 1.0,
            problem: true,
            here: 1.0,
            palette: crate::look::Looks::default().palette(true),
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
        // A new shape waits until the running change is over.
        d.shape = Shape::Galaxy;
        run(&mut s, &d, 1);
        d.shape = Shape::Blob;
        run(&mut s, &d, 10);
        assert!(s.to == Shape::Galaxy && s.morph < 1.0);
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
}
