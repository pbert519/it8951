# Todo

Reasons and measurements: [hardware findings](hardware-findings.md). The most important points come first in each section.

## New functions and speed

- [ ] **Add `is_ready`,** which checks for the end of a refresh without waiting. *Effort small, impact medium:* `display` does not
  block, it only starts the refresh. But if the application sends another command, for example `sleep`, before the refresh is
  over (0.4 to 1.7 s), that command blocks. With `is_ready`, the application knows when it can send the next command without
  blocking, and can sleep or do other work until then. Not planned right now. See [which calls wait](memory-use.md#which-calls-wait).
- [ ] **Work without allocations:** one load per area with a small buffer on the stack, images converted row by row, and version
  texts of fixed length. *Effort medium, impact high:* no heap, and 24 % less time for a full-screen picture. Make the size of the
  buffer selectable, and describe in `IT8951Interface` that `write_multi_data` is called several times per load. See
  [memory use](memory-use.md).
- [ ] **Support the [1 bit per pixel mode](hardware-findings.md#1-bit-per-pixel) of the display engine.** *Effort large, impact high,
  but only for black and white:* sending a full screen takes 0.27 instead of 1.03 s. The branch `displayengine` (2024)
  already has a function for the refresh with the same steps as in our test. Still missing: loading such pictures, and
  embedded-graphics with `BinaryColor`. Do not take over its `clear`: it does not change the frame buffer.
- [ ] **Calculate the next pixels while DMA sends the current ones.** *Effort large, impact medium:* halves the time for large
  pictures that are slow to calculate. It does not help for areas with one colour.
  1. Add `write_stream` to `IT8951Interface`: the interface owns the buffers and asks the driver to fill the next one. The default
     uses one small buffer without DMA. The load per area needs the same function. See
     [staging the buffers](memory-use.md#staging-the-buffers).
  2. Add an SPI interface for `embedded-hal-async` with 2 × 1 KiB: one buffer is sent while the other one is filled. The driver
     stays blocking. See [integration with HALs](memory-use.md#integration-with-hals).
- [ ] Support [several images](hardware-findings.md#several-images): calculate the address for `display_area_buf` from the
  position of the picture. *Effort small, impact small:* it saves about 4 ms for a small picture. Loading to any address already
  works with `load_image_area`.
- [ ] Support Gray2 with embedded-graphics. *Effort medium, impact small:* white becomes light grey, see
  [layout of the frame buffer](hardware-findings.md#layout-of-the-frame-buffer).
- [ ] Support filling an area with the display engine. *Effort unknown, impact small:* ITE does not describe how to switch it on,
  see [Fill Rectangle](hardware-findings.md#fill-rectangle-and-alpha-blending).

## Tests

On the board:

- [ ] **The recovery after a power fault from the README,** with the functions of the driver. So far only the single steps were
  tested with a test program.
- [ ] Look at the panel with the 1 bit mode, A2 and pictures from the free memory: picture quality and ghosting. So far, the 1 bit
  mode and the free memory were only checked in the update buffer. A2 was not tested.

## Not planned

- **All arguments of a command in one transfer:** faster, but the ready pin cannot be checked in between with embedded-hal, and it is wrong at higher
  speeds. See [SPI](hardware-findings.md#spi).
- **`attach` with another origin:** the function is deprecated. Remove it in a later version.
- **Giving the driver back when `sleep`, `standby` or `sys_run` fails:** the state of the controller is unknown then. Recover with a
  reset.
- **A reset for every wake-up, a HRDY check between preamble and data, packed mode again after INIT:** no effect in the
  tests.
- **The panel power command `0x38`:** the controller switches the power on for a refresh, and `sleep` switches it off.
- **The temperature command `0x40`:** after reading it, the next refresh hangs until a reset.
- **Gray8 with embedded-graphics:** the panel only has 16 grey levels, so it would only double the data.
- **The branch `fill_solid_2bpp` as it is:** white becomes light grey.
