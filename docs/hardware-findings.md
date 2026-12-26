# IT8951: what we measured

ITE's documents leave many questions open. These are the answers from tests on real hardware, 2026-12-23 to 2026-12-26.

**Test setup:** one Waveshare IT8951 HAT (B) with a 1872×1404 panel, controller firmware `v.0.1`, waveform `M841T`,
driven by an ESP32-C6 over SPI. Other boards, panels and firmware versions can behave differently. Pictures were mostly checked
by reading the controller's memory back, not by looking at the panel. Open points are in the [todo list](todo.md).

## SPI

| Speed | Writing | Reading |
|---|---|---|
| 1 and 2 MHz | – | No error in 5,000 reads of the device info each |
| 3 to 4 MHz | No error (4 MHz) | 3 to 5 % of the device info reads are wrong, without an error |
| 5 MHz and more | No error | The controller can hang until the next init |
| 12 MHz | **No error in 100 full pictures** (10⁹ bits) | – |
| 20 MHz | No error in 40 full pictures | Single registers were still right |

- **Recommended: write at 12 MHz, read at 2 MHz.** 20 MHz saves little more, see below. "12 MHz" is really 11.4 MHz, the next
  lower speed of the ESP32-C6.
- The programming guide asks for a check of the ready pin (HRDY) between preamble and data. It made no difference up to
  20 MHz.
- Errors on the bus are not noticed: a wrong memory address or area is accepted, and the picture goes to the wrong place.

**Many small transfers limit the speed.** A full redraw of a typical screen (1.9 MB, 53,000 transfers) took 6.8 s at
4 MHz, 3.8 s at 12 MHz and 3.1 s at 20 MHz, including the drawing. For 1,024 loads of 16×16 pixels:

| Way of sending | Transfers | 4 MHz | 12 MHz | 20 MHz |
|---|---|---|---|---|
| Driver 0.5.1 | 14,342 | 609 ms | 349 ms | 290 ms |
| Memory address set only once | 8,198 | 472 ms | 251 ms | 201 ms |
| Arguments of a command in one transfer | 10,246 | 537 ms | 293 ms | **always wrong** |
| Both | 4,102 | 400 ms | **195 ms** | **always wrong** |

After version 0.5.1, the driver sets the memory address only once, but still sends the arguments one by one. All of them in one
transfer is faster, but not reliable:

- For the load command (`0x21`), it was right up to 16 MHz and always wrong at 20 MHz, without an error.
- For refreshes (`0x34`), the call after an INIT refresh failed. The reason is not clear, single attempts with GC16 did not hang.
- The programming guide (appendix II, burst data transfer) calls both ways equivalent, but its samples wait for HRDY before each
  argument. That is not possible within one transfer of `embedded-hal`.

## Refresh and commands

- **`0x34` (`display_area`) blocks:** the controller accepts the next command only after the refresh. So loading or
  `sleep` right after it is safe.
- **`0x37` (`display_area_buf`) does not block:** the next command is accepted after 13 to 19 ms, while the refresh is
  still running. Wait until `LUTAFSR` (`0x1224`) is 0 before `sleep`, `standby` or loading into the same memory, see
  [update buffer](#update-buffer).

Time from the command until the ready pin is high again (for `0x37`, until `LUTAFSR` is 0), full screen:

| Mode | Time |
|---|---|
| INIT | 1.4 to 1.7 s, rarely up to 2.0 s |
| GC16, GL16 | 0.61 to 0.86 s, rarely 1.0 s |
| DU4 | 0.41 to 0.62 s |
| DU | 0.44 s |
| **A2** | **0.21 s** (448×600 pixels, full screen not measured) |

The times change between runs, and in steps: GC16 took about 0.61, 0.73, 0.85 or 0.99 s, hardly anything in between. Probably the
waveform depends on the temperature. So only compare refreshes from the same run:

| Mode | Full screen | Smaller area | Saved |
|---|---|---|---|
| GC16 | 723 ms | 320×168: 671 ms | 52 ms |
| GC16 | 721 ms | 128×64: 672 ms at the top, 677 ms in the middle, 685 ms at the bottom | 36 to 49 ms |
| GC16 | 610 ms | 1872×64 at the top: 561 ms | 49 ms |
| DU4 | 484 ms | 320×168: 433 ms, 32×32: 431 ms | 51 to 53 ms |
| DU4 | 413 ms | 1872×64 at the top: 359 ms | 54 ms |

**A smaller area saves only about 50 ms,** no matter how small it is. The place matters a little: the further down, the longer it takes.

**Picture quality,** judged by eye on tiles of 448×600 pixels in black and white (text, thin lines, checkerboard, black areas):

- After one refresh from white, A2, 1 bit per pixel and pictures from the free memory look the same as GC16.
- **After 10 changes with A2, white is slightly darker,** also with 1 bit per pixel. With GC16 and with DU4 from the free memory, it is
  not. So use A2 only for short animations. A refresh with GC16 afterwards should clean it, but that was not tested.

- **Waking with `sys_run` is enough.** No reset is needed (more than 800 wake-ups), and no delay after it.
- VCOM and packed mode (`I80CPCR`) survive `sleep`. Packed mode also survives an INIT refresh.
- **The temperature command `0x40` blocks the controller:** after reading, the next refresh, VCOM or temperature command
  hangs until a reset (every time). After a reset, the controller uses its sensor again.
- After a restart of the host, the controller can be in an undefined state. An init with a reset pulse always helped.
- **The data of one image load can be sent in many transfers,** also if they end in the middle of a row (64 to 1024 bytes tested).
- Broken image loads (too little data, too much data, no end command) did not damage the following pictures.

## Memory and formats

### Memory map

The controller has 4 or 8 MB of memory, depending on the version. The tested one has **8 MB**: from `0x800000` on, the same
content repeats. For the 1872×1404 panel, found by comparing samples (32 bytes of every 1024) before and after each step:

| Address | Size | Content |
|---|---|---|
| `0x000000` to `0x12484F` | 1.2 MB | Used by the controller, parts of it change during a refresh. Do not write |
| `0x124850` to `0x3A630F` | 2.6 MB | **Frame buffer**. The address is in the device info |
| `0x3A6318` to `0x627DD7` | 2.6 MB | **Update buffer**, see [below](#update-buffer). The address is in the register `UPBBADDR` (`0x117C`) |
| `0x627DD8` to `0x7FFFFF` | 1.9 MB | **Free**: never changed by loading, refreshing or `sleep` |

- The addresses probably depend on the panel size and the firmware. This layout needs 6.5 MB, so it does not fit into a
  controller with 4 MB.
- **The memory directly behind the frame buffer is not free.** The update buffer starts 8 bytes after it.

### Layout of the frame buffer

- One byte per pixel, row by row, without gaps: `address = start + y * panel width + x`.
- The grey level is in the upper 4 bits, `0` is black and `F` is white. This is the same for pixels sent with 2, 4 or 8 bits.
  With 8 bits, the byte is stored unchanged.
- **2 bits per pixel turns white into light grey:** it is stored as `C0` instead of `F0`.
- Rotation only changes where a loaded pixel is stored. The area is given in rotated coordinates. `W` and `H` are the size of
  the panel:

  | Rotation | Pixel (x, y) is stored at |
  |---|---|
  | 0° | (x, y) |
  | 90° | (y, H-1-x) |
  | 180° | (W-1-x, H-1-y) |
  | 270° | (W-1-y, x) |

### Addressing

**All memory addresses must be divisible by 4.** The controller does not report an error otherwise:

| Access | With another address |
|---|---|
| Image load (`LISAR`) | Rounded down to a multiple of 4 |
| Burst write | The range starts at the next lower multiple of 4. The order of the words was not checked |
| Burst read | + 1: rounded down. + 2 and + 3: words arrive in the wrong order |
| Refresh with `0x37` | Wrong picture |

- With 4 bits per pixel, the x position of an image load must also be divisible by 4. Otherwise the first pixels are wrong.
  The programming guide asks for multiples of 8 with 2 bits and of 2 with 8 bits.
- **The length of a burst is counted in words of 2 bytes.** A burst write stops there and ignores the rest. A burst read goes on
  until the end command.
- **The address for loading (`LISAR`) stays until it is written again.** Refreshes with `0x34` and `0x37`, INIT, bursts, the VCOM
  command and reading registers do not change it. It also survives `sleep` and `standby` (15 s each). A reset sets it to the
  default frame buffer.

### Update buffer

For the pulses of a refresh, the controller needs the old and the new grey level of each pixel. It keeps both in the update
buffer: one byte per pixel, in the same order as the frame buffer.

| Time | Example: from `3` to `A` |
|---|---|
| Before the refresh | `33` |
| During the refresh | `A3`: new level in the upper, old level in the lower 4 bits |
| After the refresh | `AA` |

- A refresh starts with copying the area from the frame buffer. Loading alone does not change the update buffer.
- **Copying the full screen takes about 40 to 55 ms** (GC16 and DU4), from top to bottom, while the
  refresh already runs. After `0x37`, the controller accepts the next command after 13 to 19 ms, so **before the copy is
  finished**. Data written then can become part of the picture. With `0x34`, this cannot happen because it blocks until the end.
- It shows what the controller wants to show, not what is really on the panel, e.g. if the panel power failed.
- It is useful for tests: it shows the result of the display engine without a camera.

### 1 bit per pixel

The programming guide describes it as "Display 1bpp mode". The frame buffer then contains 8 pixels per byte, and the display
engine turns them into two selectable grey levels during the refresh. Checked in the update buffer: all compared pixels were right.

1. Load the picture with 8 bits per pixel, x and width divided by 8. Bit 0 is the left pixel. The x position should be
   divisible by 16, because loads with 8 bits need a multiple of 2.
2. Set bit 2 of `0x113A` (bit 18 of `UP1SR`).
3. Write the grey levels to `BGVR` (`0x1250`): upper byte for 0, lower byte for 1, e.g. `0x00F0` for 0 = black, 1 = white.
4. Refresh with `0x34` or `0x37`, wait until it is finished, and clear the bit again.

- **Sending a full screen takes 0.27 s instead of 1.03 s** with 4 bits, at 12 MHz and with one transfer per row. Calculating the
  picture is not included.
- The two grey levels can be changed without loading again, e.g. to invert the picture. The frame buffer stays unchanged.
- **Several full screens:** a row takes only 234 of the 1872 bytes. Seven pictures fit next to each other, 236 bytes apart
  because of the alignment. Show them with `0x37` and the start address plus `n * 236`. Tested with pictures 0, 3 and 6.
- The setting probably applies to the whole area of a refresh, so grey levels and 1 bit need separate refreshes. Not tested.

### Several images

Pictures can be stored in the free memory and shown with `0x37` (`display_area_buf`), without changing the frame buffer.
Checked by reading back the update buffer, and by eye for GC16 and DU4.

- **Size:** every picture has rows of the full panel width, also a small one. 1032 of the 1404 rows were stored and shown, so
  **a second full screen does not fit** into the 1.9 MB. Small pictures can be next to each other.
- **Storing:** set `LISAR` to the free memory and load the picture as usual.
- **Showing:** `0x37` expects the address of a whole screen, not of the picture. It reads the picture at the same position as on
  the panel: `address = picture - y * panel width - x`. It must be divisible by 4, so a picture stored at such an address can
  only be shown at an x position divisible by 4.
- **`0x34` always shows the frame buffer,** no matter where the last picture was loaded.
- **The pictures stay** after refreshes, INIT, `sleep` and `standby` (3 s each) and a reset with `init`.
- **Do not overwrite the source directly after `0x37`:** the controller is still copying it, see
  [update buffer](#update-buffer).
- **With 1 bit per pixel, up to seven full screens fit into the frame buffer,** see [1 bit per pixel](#1-bit-per-pixel).

**What it is good for:** switching between prepared pictures without sending them again. It saves only the loading: 4 ms for
128×64 pixels at 12 MHz, but the refresh takes more than 0.4 s. So it is only worth it for large or often used pictures.

### Other

- **Do not read the registers `0x4000` to `0x41FF`.** The controller hangs. The memory map of the datasheet shows the JPG block
  there.
- The version texts in the device info use different byte orders. Raw bytes: `v.0.1` for the firmware, `8M14T` for the
  waveform `M841T`. The driver handles both.
- The VCOM command also has a selector 2 on some boards. Its meaning is not documented and it may store the value
  permanently, so it was not tried.

## Panel power

**If the panel supply fails, all commands still succeed, with normal times, but the picture does not change.**

### How to notice it

The register `0x1E16` shows the pins between the controller and the power chip (TPS65185 family). The datasheet calls
them `GPIO8/PWR[0]` to `GPIO15/PWR[7]`. Its memory map has a block "GPIO" with 32-bit registers at `0x1E00`, but doesn't
describe the registers. So the meaning of the bits depends on the board and the controller firmware.

| Register | Content |
|---|---|
| `0x1E14` | Direction, 1 = output. Always `0x00DE` here: only bits 0 and 5 are inputs |
| `0x1E16`, high byte | What the controller outputs |
| `0x1E16`, low byte | Level at the pins. Bit 5: power-good. Bit 0: fault line, 0 = fault. Bits 1, 2, 4: power chip switched on |

| Low byte | Meaning |
|---|---|
| `B7`, `BF` | Good |
| `96`, `9E` | Fault |
| `9F` | Starting |
| `80` | Off |

- It agreed with the measured supply current in 40 of 40 runs, 27 of them with a fault.
- **Exception:** after a `sleep` of less than 0.1 s, power-good was missing right after the refresh in 3 of 4 runs and came later,
  while the supply current looked normal.
- After switching on with command `0x38`, power-good came after 140 to 160 ms and a fault after 130 to 210 ms.

**Other registers of the GPIO block.** The block repeats every `0x40` bytes up to `0x1FFF`. `0x1E14` and `0x1E16` are probably
the two halves of one 32-bit register. These were also not 0, and the same with good, failed and switched off panel power:

| Register | Value | Guess |
|---|---|---|
| `0x1E0A` (upper half of `0x1E08`) | `00FF` | If built like `0x1E14`: eight more pins, all inputs and high. Maybe GPIO0 to GPIO7 |
| `0x1E1E` (upper half of `0x1E1C`) | `00FF` | Unknown |
| `0x1E20` | `0021` | Unknown. Bits 0 and 5 are the two inputs of `0x1E14` |
| `0x1E00`, `0x1E0C` | `00FF`, `0001` | Unknown |

The controller has 16 GPIOs. GPIO0 to GPIO7 share their pins with the panel data lines `SDDO8` to `SDDO15`.

### What causes a fault

- **Low supply voltage at the start.** The board cuts the supply of the power chip in `sleep` and `standby`. The chip only
  starts again above about 3.36 V at its input, but keeps running below that. So the first refresh after power on or
  `sleep` is critical. Directly on a Li-ion battery, the cold start failed from about 3.55 V and the wake-up from about
  3.52 V. In other runs the limit was up to 0.1 V higher, so a voltage limit alone is not reliable. The HAT is made for 5 V.
- **Switching on again too soon.** Five tries each, the pause starts when the pins show *off*, about 120 ms after `0x38`:

  | Pause | Result |
  |---|---|
  | 0 ms | 5 good, but only after 884 ms |
  | 200 ms | 4 of 5 faults |
  | 300 to 750 ms | **20 of 20 faults** |
  | 900 ms and more | Always good |

  A `sleep` of less than 0.1 s also led to missing pictures.
- **Random content in the frame buffer** during the INIT refresh, then a full refresh: 5 of 5 faults, even at 3.8 V. With a
  white buffer 0 of 5.

### What helps

- The code in the README repaired 5 of 5 faults with the functions of the driver: 2 from switching on again too soon and 3 from
  random content.
- `sleep` and `sys_run` (27 of 27), or command `0x38`: power off for at least 1 s and on again (24 of 24). Both only help if the
  supply voltage is high enough.
- Repeating the refresh or an INIT refresh does not help.
  `get_panel_power_status` still showed the fault after a second refresh (5 of 5).

### When it is switched on and off

Every change of the pins was recorded after each step, twice for each mode:

| Step | Panel power |
|---|---|
| Reset | Off (3 s watched). Only short pulses after about 0.46 s |
| `sys_run` after reset, `sleep` or `standby` | **Stays off** (1 s after reset, 5 s after the others) |
| Reading device info or VCOM, loading an image | Stays off |
| **Refresh** | **On**, and stays on |
| `init` with a VCOM different from the current one | On. Probably from setting VCOM, not tested on its own. The only other step not listed above is switching on packed mode |

After a reset, VCOM was 2500 (-2.5 V), the default in the programming guide. So with another VCOM, `init` sets it after every
reset.

- The panel power stays on after a refresh, for at least 12 s. The programming guide says the opposite. `sleep` and `standby`
  switch it off, and `0x38` with the parameter 0.
- At 3.8 V the HAT takes about 1.2 mA in `sleep`, and about the same in `standby`.
- Charging the board's capacitors after `sleep` causes a peak of 600 to 700 mA for about 1 ms.
- When the supply of the HAT is switched off, set all signal lines low. Otherwise they feed the board: about 11 mA.

## Fill Rectangle and Alpha Blending

Not tested. The datasheet mentions them, but the guide only names the register for the value (`LUT0ABFRV`, `0x113C`), not
how to switch them on. No open source driver we know of uses them. They work during the refresh, so they would probably
change the [update buffer](#update-buffer) and the panel, but not the frame buffer. So reading the update buffer would show
whether a setting works.
