# Todo

Reasons and measurements: [hardware findings](hardware-findings.md). The most important points come first in each section.

## Errors

- [ ] **The time limit of `wait_for_display_ready` is much too long.** It counts loops and ignores the time for reading the
  register, so a limit of 3 s took more than 60 s. Count the time. Treat `0xFFFF` as an error at once: it means that
  nobody answers.
- [ ] **Wrong device info is not noticed,** e.g. by reading too fast or without a display. Check that the size and the memory
  address are plausible.
- [ ] **After `display_area_buf`, the driver does not wait for the end of the refresh.** `sleep`, `standby` and loading into the
  same memory are possible too early. Wait for `LUTAFSR` there. `display_area` is not affected.
- [ ] **Unaligned memory addresses are not noticed.** They must be divisible by 4 in `load_image`, `load_image_area`,
  `memory_burst_read`, `memory_burst_write` and `display_area_buf`. Return an error, and correct the comments, which only ask
  for an alignment to `u16`. See [addressing](hardware-findings.md#addressing).
- [ ] `memory_burst_read` and `memory_burst_write` send the length in bytes, but the controller expects words of 2 bytes. It
  works because the end command stops the transfer. Send half.
- [ ] `sleep`, `standby` and `sys_run` consume the driver, so it is lost on an error. Give it back with the error.
- [ ] `attach` does not switch on packed writing and always uses `OriginTopLeft`.
- [ ] `overwrite_default_buffer_address` only changes where pictures are loaded. On the tested controller, `display` and
  `display_area` still show the original frame buffer. Describe this in the comment, or use `display_area_buf` then.
- [ ] Check `OriginTopRight` on a display that needs it. It mirrors the pixels within an area, but since 06e48e4 not the position
  of the area. `Origin::transform` is not used any more.

## New functions

- [ ] **Support the [1 bit per pixel mode](hardware-findings.md#1-bit-per-pixel) of the display engine.** It needs a quarter of the
  data of 4 bits. The branch `displayengine` (2024) already has a function for the refresh with the same steps as in our test.
  Still missing: loading such pictures, and embedded-graphics with `BinaryColor`. Do not take over its `clear`: it does not
  change the frame buffer.
- [ ] **Work without allocations:** one load per area with a small buffer on the stack, and version texts of fixed length. It is
  also faster than today. Make the size of the buffer selectable. See [memory use](memory-use.md).
- [ ] **Add `is_ready`,** which reads the ready pin without waiting. Then an application can sleep or do other work during a
  refresh. See [DMA and async](memory-use.md#dma-and-async).
- [ ] Describe in `IT8951Interface` that `write_multi_data` is called several times per load.
- [ ] Support [several images](hardware-findings.md#several-images): calculate the address for `display_area_buf` from the
  position of the picture. Loading to any address already works with `load_image_area`.
- [ ] Support Gray2 with embedded-graphics. White becomes light grey, see
  [layout of the frame buffer](hardware-findings.md#layout-of-the-frame-buffer), so the use is limited.
- [ ] Support filling an area with the display engine. ITE does not describe how to switch it on, see
  [Fill Rectangle](hardware-findings.md#fill-rectangle-and-alpha-blending).

## Faster

- [ ] **Set the memory address only when it changes,** not before every load. Set it again after `init` and `sys_run`: it is not
  tested whether it survives `sleep`.
- [ ] **Send the arguments of a command in one transfer,** but only up to 16 MHz. Needs packed writing, so fix `attach` first.
  Together with the point above: 4 instead of 14 transfers per load.
- [ ] Convert images row by row instead of pixel by pixel, and send one load per area. Part of working
  [without allocations](memory-use.md).
- [ ] Calculate the next pixels while DMA sends the current ones. Halves the time for pictures, see
  [DMA and async](memory-use.md#dma-and-async). Needs the load per area first.

## Tests

On the board:

- [ ] **The recovery after a power fault from the README,** with the functions of the driver. So far only the single steps were
  tested with a test program.
- [ ] Look at the panel with the 1 bit mode, A2 and pictures from the free memory: picture quality and ghosting. So far, the 1 bit
  mode and the free memory were only checked in the update buffer. A2 was not tested.
- [ ] Panel power status on a second board and with other firmware versions.
- [ ] SPI speeds and picture quality at 12 MHz with other boards, panels and long cables.

Unit tests with a simulated interface (`MockInterface`):

- [ ] Time limit, `0xFFFF`, wrong device info, unaligned addresses.

## Not planned

- **A reset for every wake-up, a HRDY check between preamble and data, packed writing again after INIT:** no effect in the
  tests.
- **The panel power command `0x38`:** the controller switches the power on for a refresh, and `sleep` switches it off.
- **The temperature command `0x40`:** after reading it, the next refresh hangs until a reset.
- **Gray8 with embedded-graphics:** the panel only has 16 grey levels, so it would only double the data.
- **The branch `fill_solid_2bpp` as it is:** white becomes light grey.
