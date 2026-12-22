//! Is there a graphics card that can draw our page? Where there is none, Windows offers
//! one that the processor plays. It can do everything, but the moving dots alone take
//! eight processors that way. So there the page is drawn in the plain way, see `plain.rs`.

use std::sync::OnceLock;

static HERE: OnceLock<bool> = OnceLock::new();

/// Once, before the first window: choose how everything is drawn.
pub fn choose() {
    let here = *HERE.get_or_init(look);
    let set = |name: &str, value: &str| {
        if std::env::var_os(name).is_none() {
            // SAFETY: nothing else runs yet.
            unsafe { std::env::set_var(name, value) };
        }
    };
    // Laptops often have two cards. The one that saves power is fast enough for us, and
    // the other one stays asleep. Who has chosen something else keeps it.
    set("WGPU_POWER_PREF", "low");
    if !here {
        set("ICED_BACKEND", "tiny-skia");
    }
}

/// In tests always, as they never ask.
pub fn here() -> bool {
    *HERE.get().unwrap_or(&true)
}

#[cfg(windows)]
fn look() -> bool {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Direct3D12::{D3D12CreateDevice, ID3D12Device};
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE_MINIMUM_POWER,
        IDXGIAdapter1, IDXGIFactory1, IDXGIFactory6,
    };
    use windows::core::Interface;
    // To try how it is without one.
    if std::env::var_os("THRUST_NO_CARD").is_some() {
        return false;
    }
    // SAFETY: plain questions. Nothing is made: there is no place to put it.
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return false;
        };
        // The one that will draw comes first, and the others are not woken up for nothing.
        let f6 = f.cast::<IDXGIFactory6>().ok();
        let low = DXGI_GPU_PREFERENCE_MINIMUM_POWER;
        let all = (0..16).map_while(|n| match &f6 {
            Some(f) => f.EnumAdapterByGpuPreference::<IDXGIAdapter1>(n, low).ok(),
            None => f.EnumAdapters1(n).ok(),
        });
        let mut all = all;
        all.any(|a| {
            let real = a
                .GetDesc1()
                .is_ok_and(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0);
            let level = D3D_FEATURE_LEVEL_11_0;
            real && D3D12CreateDevice::<_, ID3D12Device>(&a, level, std::ptr::null_mut()).is_ok()
        })
    }
}

/// Elsewhere the window library finds out by itself.
#[cfg(not(windows))]
fn look() -> bool {
    std::env::var_os("THRUST_NO_CARD").is_none()
}
