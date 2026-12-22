use crate::graphics::{Antialiasing, Shell};
use crate::primitive;
use crate::quad;
use crate::text;
use crate::triangle;

use std::sync::{Arc, RwLock};

#[derive(Clone)]
pub struct Engine {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) format: wgpu::TextureFormat,

    pub(crate) quad_pipeline: Soon<quad::Pipeline>,
    pub(crate) text_pipeline: text::Pipeline,
    pub(crate) triangle_pipeline: Soon<triangle::Pipeline>,
    #[cfg(any(feature = "image", feature = "svg"))]
    pub(crate) image_pipeline: Soon<crate::image::Pipeline>,
    pub(crate) primitive_storage: Arc<RwLock<primitive::Storage>>,
    _shell: Shell,
}

impl Engine {
    pub fn new(
        _adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        antialiasing: Option<Antialiasing>, // TODO: Initialize AA pipelines lazily
        shell: Shell,
    ) -> Self {
        // Thrust: the driver needs a while for each. They are made side by side, and meanwhile
        // the window goes on; whoever draws with one waits for it.
        let quad_pipeline = {
            let device = device.clone();

            Soon::new(move || quad::Pipeline::new(&device, format))
        };
        let triangle_pipeline = {
            let device = device.clone();

            Soon::new(move || {
                triangle::Pipeline::new(&device, format, antialiasing)
            })
        };

        Self {
            format,

            quad_pipeline,
            text_pipeline: text::Pipeline::new(&device, &queue, format),
            triangle_pipeline,

            #[cfg(any(feature = "image", feature = "svg"))]
            image_pipeline: {
                let backend = _adapter.get_info().backend;
                let device = device.clone();

                Soon::new(move || {
                    crate::image::Pipeline::new(&device, format, backend)
                })
            },

            primitive_storage: Arc::new(RwLock::new(
                primitive::Storage::default(),
            )),

            device,
            queue,
            _shell: shell,
        }
    }

    #[cfg(any(feature = "image", feature = "svg"))]
    pub fn create_image_cache(&self) -> crate::image::Cache {
        self.image_pipeline.create_cache(
            &self.device,
            &self.queue,
            &self._shell,
        )
    }

    pub fn trim(&mut self) {
        self.text_pipeline.trim();

        self.primitive_storage
            .write()
            .expect("primitive storage should be writable")
            .trim();
    }
}

/// Thrust: something that is being made on another thread.
#[derive(Debug)]
pub(crate) struct Soon<T>(Arc<std::sync::OnceLock<T>>);

impl<T: Send + Sync + 'static> Soon<T> {
    fn new(make: impl FnOnce() -> T + Send + 'static) -> Self {
        let place = Arc::new(std::sync::OnceLock::new());
        let to = Arc::clone(&place);

        let _ = std::thread::spawn(move || {
            let made = std::panic::AssertUnwindSafe(make);

            match std::panic::catch_unwind(made) {
                Ok(made) => drop(to.set(made)),
                // Others would wait forever.
                Err(_) => std::process::exit(101),
            }
        });

        Self(place)
    }
}

impl<T> Clone for Soon<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> std::ops::Deref for Soon<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.wait()
    }
}
