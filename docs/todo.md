# Todo

The most important points come first.

## Open

- [ ] **`is_ready`: check for the end of a refresh without waiting.** *Effort small, impact medium.* The application could sleep or do
  other work during a refresh. Not planned right now. See
  [doing something else during a refresh](driver-design.md#doing-something-else-during-a-refresh).
- [ ] **1 bit per pixel.** *Effort large, impact high, but only for black and white.* Sending a full screen takes 0.27 instead of
  1.03 s. See [1 bit per pixel](hardware-findings.md#1-bit-per-pixel). The branch `displayengine` already has the refresh. Still missing:
  loading such pictures, and embedded-graphics with `BinaryColor`. Do not take over its `clear`, it does not change the frame buffer.
- [ ] **Calculate the next pixels while DMA sends the current ones.** *Effort large, impact medium.* Halves the time for large
  pictures. See [DMA and async](dma-and-async.md).
  1. Add `write_stream` to `IT8951Interface`.
  2. Add an SPI interface for `embedded-hal-async` with two buffers.
- [ ] **Several images:** calculate the address for `display_area_buf` from the position of the picture. *Effort small, impact small.* See
  [several images](hardware-findings.md#several-images).
- [ ] **Gray2 with embedded-graphics.** *Effort medium, impact small.* White becomes light gray, see
  [layout of the frame buffer](hardware-findings.md#layout-of-the-frame-buffer).
- [ ] **Fill an area with the display engine.** *Effort unknown, impact small.* ITE does not describe how to switch it on, see
  [Fill Rectangle](hardware-findings.md#fill-rectangle-and-alpha-blending).
- [ ] **Remove `attach`,** which is deprecated since 0.6.0.

## Not planned

| Idea | Why not |
|---|---|
| All arguments of a command in one transfer | Faster, but not reliable, see [many small transfers](hardware-findings.md#many-small-transfers) |
| A reset for every wake-up, or a check of the ready pin between preamble and data | No effect in the tests |
| Panel power command `0x38` | The controller switches the power on for a refresh, and `sleep` switches it off |
| Temperature command `0x40` | The controller hangs afterwards |
| Gray8 with embedded-graphics | The panel has 16 gray levels, so it only doubles the data |
| Heap instead of stack, or a selectable buffer | See [why the buffer is on the stack](driver-design.md#why-the-buffer-is-on-the-stack) |
