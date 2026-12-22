//! Textures that the engine paints on and the page draws, without a way through the
//! memory. The page makes them; the engine opens them.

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
            let t = wgpu::hal::dx12::Device::texture_from_raw(made, FORMAT, dimension, size, 1, 1);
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
