# iced_wgpu 0.14.0, with two changes

The part of [iced](https://github.com/iced-rs/iced) that draws a window with a graphics card. It
keeps pictures in a store of 2048 by 2048 dots, 16 MB from the start. We have one small logo, and
small pictures on the search page. So `src/image/atlas.rs` begins with 1024 by 1024.

It also made its shaders one after the other before the first picture. In `src/engine.rs` they are made side
by side on threads (`Soon`), and only who needs one waits for it.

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
