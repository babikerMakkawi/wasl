# wgpu-hal 27.0.4, with one change

The part of [wgpu](https://github.com/gfx-rs/wgpu) that talks to the graphics card. It asks every
card of the computer what it can, before one is chosen. That wakes them all up: on a laptop with
two cards 0.2 seconds more until the first picture, 14 MB, and a large card that is not needed at
all. Here DirectX lists the wanted card first (`WGPU_POWER_PREF`), and after the first real one no
other is asked: `src/auxil/dxgi/factory.rs` and `src/dx12/instance.rs`, both marked "Thrust".

Examples are left out. The licenses, MIT or Apache 2.0, lie beside this file.
