use crate::core::image as raster;
use crate::core::{Rectangle, Size};
use crate::graphics;

use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::collections::hash_map;

#[derive(Debug)]
pub struct Pipeline {
    cache: RefCell<Cache>,
}

impl Pipeline {
    pub fn new() -> Self {
        Self {
            cache: RefCell::new(Cache::default()),
        }
    }

    pub fn load(
        &self,
        handle: &raster::Handle,
    ) -> Result<raster::Allocation, raster::Error> {
        let mut cache = self.cache.borrow_mut();
        let image = cache.allocate(handle)?;

        #[allow(unsafe_code)]
        Ok(unsafe {
            raster::allocate(handle, Size::new(image.width(), image.height()))
        })
    }

    pub fn dimensions(&self, handle: &raster::Handle) -> Option<Size<u32>> {
        let mut cache = self.cache.borrow_mut();
        let image = cache.allocate(handle).ok()?;

        Some(Size::new(image.width(), image.height()))
    }

    pub fn draw(
        &mut self,
        handle: &raster::Handle,
        filter_method: raster::FilterMethod,
        bounds: Rectangle,
        opacity: f32,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        transform: tiny_skia::Transform,
        clip_mask: Option<&tiny_skia::Mask>,
        clip_bounds: Rectangle,
    ) {
        let mut cache = self.cache.borrow_mut();

        // Thrust: the size it is shown in, and nothing shines through? Then copy it.
        if opacity == 1.0
            && transform.kx == 0.0
            && transform.ky == 0.0
            && cache.allocate(handle).is_ok()
            && let Some(Some(entry)) = cache.entries.get(&handle.id())
            && entry.opaque
            && (bounds.width * transform.sx - entry.width as f32).abs() < 0.01
            && (bounds.height * transform.sy - entry.height as f32).abs() < 0.01
        {
            let at = (
                (bounds.x * transform.sx + transform.tx).round() as i64,
                (bounds.y * transform.sy + transform.ty).round() as i64,
            );
            return entry.copy(pixels, at, clip_bounds);
        }

        let Ok(image) = cache.allocate(handle) else {
            return;
        };

        let width_scale = bounds.width / image.width() as f32;
        let height_scale = bounds.height / image.height() as f32;

        let transform = transform.pre_scale(width_scale, height_scale);

        let quality = match filter_method {
            raster::FilterMethod::Linear => tiny_skia::FilterQuality::Bilinear,
            raster::FilterMethod::Nearest => tiny_skia::FilterQuality::Nearest,
        };

        pixels.draw_pixmap(
            (bounds.x / width_scale) as i32,
            (bounds.y / height_scale) as i32,
            image,
            &tiny_skia::PixmapPaint {
                quality,
                opacity,
                ..Default::default()
            },
            transform,
            clip_mask,
        );
    }

    pub fn trim_cache(&mut self) {
        self.cache.borrow_mut().trim();
    }
}

#[derive(Debug, Default)]
struct Cache {
    entries: FxHashMap<raster::Id, Option<Entry>>,
    hits: FxHashSet<raster::Id>,
}

impl Cache {
    pub fn allocate(
        &mut self,
        handle: &raster::Handle,
    ) -> Result<tiny_skia::PixmapRef<'_>, raster::Error> {
        let id = handle.id();

        // Thrust: the dots are there already, nothing has to be decoded.
        if let raster::Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = handle
            && *width > 0
            && *height > 0
            && pixels.len() == *width as usize * *height as usize * 4
            && let hash_map::Entry::Vacant(entry) = self.entries.entry(id)
        {
            let mut opaque = true;
            let dots = pixels.as_chunks::<4>().0;
            let dots = dots.iter().map(|&[r, g, b, a]| {
                opaque &= a == 255;
                u32::from_ne_bytes([b, g, r, a])
            });
            let mut buffer: Vec<u32> = dots.collect();
            if !opaque {
                for dot in &mut buffer {
                    let [b, g, r, a] = dot.to_ne_bytes();
                    let c = tiny_skia::ColorU8::from_rgba(b, g, r, a);
                    *dot = bytemuck::cast(c.premultiply());
                }
            }
            let _ = entry.insert(Some(Entry {
                width: *width,
                height: *height,
                pixels: buffer,
                opaque,
            }));
        }

        if let hash_map::Entry::Vacant(entry) = self.entries.entry(id) {
            let image = match graphics::image::load(handle) {
                Ok(image) => image,
                Err(error) => {
                    let _ = entry.insert(None);

                    return Err(error);
                }
            };

            if image.width() == 0 || image.height() == 0 {
                return Err(raster::Error::Empty);
            }

            let mut buffer =
                vec![0u32; image.width() as usize * image.height() as usize];

            for (i, pixel) in image.pixels().enumerate() {
                let [r, g, b, a] = pixel.0;

                buffer[i] = bytemuck::cast(
                    tiny_skia::ColorU8::from_rgba(b, g, r, a).premultiply(),
                );
            }

            let _ = entry.insert(Some(Entry {
                width: image.width(),
                height: image.height(),
                pixels: buffer,
                opaque: false,
            }));
        }

        let _ = self.hits.insert(id);

        Ok(self
            .entries
            .get(&id)
            .unwrap()
            .as_ref()
            .map(|entry| {
                tiny_skia::PixmapRef::from_bytes(
                    bytemuck::cast_slice(&entry.pixels),
                    entry.width,
                    entry.height,
                )
                .expect("Build pixmap from image bytes")
            })
            .expect("Image should be allocated"))
    }

    fn trim(&mut self) {
        self.entries.retain(|key, _| self.hits.contains(key));
        self.hits.clear();
    }
}

#[derive(Debug)]
struct Entry {
    width: u32,
    height: u32,
    pixels: Vec<u32>,
    opaque: bool,
}

impl Entry {
    /// Row by row into the part of the window that is drawn now.
    fn copy(&self, to: &mut tiny_skia::PixmapMut<'_>, at: (i64, i64), clip: Rectangle) {
        let (width, height) = (to.width() as i64, to.height() as i64);
        let edge = |v: f32, most: i64| (v.round() as i64).clamp(0, most);
        let left = edge(clip.x, width).max(at.0);
        let right = edge(clip.x + clip.width, width).min(at.0 + self.width as i64);
        let top = edge(clip.y, height).max(at.1);
        let bottom = edge(clip.y + clip.height, height).min(at.1 + self.height as i64);
        if left >= right || top >= bottom {
            return;
        }
        let (long, from) = ((right - left) as usize, (left - at.0) as usize);
        let window: &mut [u32] = bytemuck::cast_slice_mut(to.data_mut());
        for y in top..bottom {
            let mine = (y - at.1) as usize * self.width as usize + from;
            let there = (y * width + left) as usize;
            window[there..there + long].copy_from_slice(&self.pixels[mine..mine + long]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The copy puts every dot where it belongs, and the long way agrees. (With a corner
    /// outside of the window it paints one column too much; the copy does not.)
    #[test]
    fn copied_like_drawn() {
        let dots: Vec<u8> = (0..20 * 10u32)
            .flat_map(|n| [n as u8, (n * 7) as u8, (n * 13) as u8, 255])
            .collect();
        let right = |x: i32, y: i32, clip: Rectangle| -> Vec<u8> {
            let dot = |n: i32| {
                let (wx, wy) = (n % 64, n / 64);
                let (dx, dy) = (wx - x, wy - y);
                let inside = (0..20).contains(&dx) && (0..10).contains(&dy);
                if !inside || !clip.contains([wx as f32, wy as f32].into()) {
                    return [9; 4];
                }
                let n = (dy * 20 + dx) as u32;
                [(n * 13) as u8, (n * 7) as u8, n as u8, 255]
            };
            (0..64 * 48).flat_map(dot).collect()
        };
        let handle = raster::Handle::from_rgba(20, 10, dots);
        let clips = [
            Rectangle::new((0.0, 0.0).into(), Size::new(64.0, 48.0)),
            Rectangle::new((12.0, 9.0).into(), Size::new(9.0, 30.0)),
            Rectangle::new((0.0, 0.0).into(), Size::new(3.0, 3.0)),
        ];
        for (x, y) in [(5.0, 6.0), (-4.0, -3.0), (55.0, 42.0)] {
            for clip in clips {
                let draw = |opaque: bool| {
                    let mut p = Pipeline::new();
                    let _ = p.load(&handle).unwrap();
                    for e in p.cache.borrow_mut().entries.values_mut().flatten() {
                        e.opaque = opaque; // false: the long way
                    }
                    let mut window = vec![9u8; 64 * 48 * 4];
                    let mut pixels = tiny_skia::PixmapMut::from_bytes(&mut window, 64, 48).unwrap();
                    let mut mask = tiny_skia::Mask::new(64, 48).unwrap();
                    crate::engine::adjust_clip_mask(&mut mask, clip);
                    p.draw(
                        &handle,
                        raster::FilterMethod::Nearest,
                        Rectangle::new((x, y).into(), Size::new(20.0, 10.0)),
                        1.0,
                        &mut pixels,
                        tiny_skia::Transform::identity(),
                        Some(&mask),
                        clip,
                    );
                    window
                };
                let right = right(x as i32, y as i32, clip);
                assert!(draw(true) == right, "copied: {x} {y} {clip:?}");
                if x >= 0.0 {
                    assert!(draw(false) == right, "the long way: {x} {y} {clip:?}");
                }
            }
        }
    }
}
