Real streams to test with, made by other programs.

- `seg-*.ts` (MPEG-TS) and `sound.mp4` (fragmented, sound only): a few seconds of
  "Sintel", © Blender Foundation, www.sintel.org, under Creative Commons
  Attribution 3.0, made very small with VLC.
- `vp9.webm`, `av1.webm`: two coloured halves (200,40,40 and 40,60,200), a small square that
  runs below, and a tone, recorded by Chrome.
- `hidden-*.ivf`, `odd-*.ivf`, `ten-av1.ivf`: parts of "Sintel" (see above) made by encoders
  written in Rust (rusty_vp9, rav1e): pictures that are never shown, sizes that are no even
  number, ten bits.
- `both.mp4`, `only-picture.mp4`, `only-sound.mp4`: a coloured square and a tone,
  recorded by Chrome.
