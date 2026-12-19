# iced_tiny_skia 0.14.1, with one change

The part of [iced](https://github.com/iced-rs/iced) that draws a window without a graphics
card. It is here because films were put down dot by dot through a calculation for each dot,
which took a whole processor. Changed is only `src/raster.rs` (and the call in
`src/engine.rs`): a picture that is opaque and has the size it is shown in is copied.

When a newer iced does that by itself, this folder and `[patch.crates-io]` in `Cargo.toml` can go.

MIT license, Copyright 2019 Héctor Ramón and iced contributors:

Permission is hereby granted, free of charge, to any person obtaining a copy of this software
and associated documentation files (the "Software"), to deal in the Software without
restriction, including without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
