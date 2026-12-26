# How the controller behaves

ITE's documents leave many questions open. These are answers from tests on real hardware, December 2026.

**Tested with** one Waveshare IT8951 HAT (B) with a 1872×1404 panel, controller firmware `v.0.1` and waveform `M841T`, driven by an ESP32-C6
over SPI. Other boards, panels and firmware versions can behave differently. Pictures were mostly checked by reading the memory of the
controller, not by looking at the panel.

**The most important points:**

- Write with up to 12 MHz, but read with 2 MHz at most.
- The controller does not report wrong addresses, wrong areas or a failed panel supply.
- Addresses must be divisible by 4.
- A smaller area hardly makes a refresh faster.
- Stay in `sleep` for at least 1 s. Otherwise the panel supply can fail.

## SPI

### Speed

| Speed | Writing | Reading |
|---|---|---|
| 1 and 2 MHz | – | No error in 5,000 reads of the device info each |
| 3 to 4 MHz | No error (4 MHz) | 3 to 5 % of the reads are wrong, without an error |
| 5 MHz and more | No error | The controller can hang until the next init |
| 12 MHz | **No error in 100 full pictures** | – |
| 20 MHz | No error in 40 full pictures | – |

- "12 MHz" is really 11.4 MHz, the next lower speed of the ESP32-C6.
- The programming guide asks for a check of the ready pin (HRDY) between preamble and data. It made no difference up to 20 MHz.

### Many small transfers

**Above 12 MHz, the number of transfers limits the speed.** Redrawing a typical screen (1.9 MB in 53,000 transfers) with version 0.5.1 took 6.8 s at
4 MHz, 3.8 s at 12 MHz and 3.1 s at 20 MHz. For 1,024 loads of 16×16 pixels:

| Way of sending | Transfers | 4 MHz | 12 MHz | 20 MHz |
|---|---|---|---|---|
| Version 0.5.1 | 14,342 | 609 ms | 349 ms | 290 ms |
| **Memory address only once (since 0.6.0)** | 8,198 | 472 ms | 251 ms | 201 ms |
| Arguments of a command in one transfer | 10,246 | 537 ms | 293 ms | Always wrong |
| Both | 4,102 | 400 ms | 195 ms | Always wrong |

**The driver sends each argument on its own,** although one transfer for all is faster:

- The programming guide calls both ways equivalent, but its samples wait for the ready pin before each argument. That is not possible within one
  transfer of `embedded-hal`.
- For the load command (`0x21`), it was right up to 16 MHz and always wrong at 20 MHz, without an error.
- For refreshes (`0x34`), the call after an INIT refresh failed. The reason is not clear.

### Image loads

- **The data of one load can be sent in many transfers,** also if they end in the middle of a row.
- Pauses of up to 10 s within a load do no harm.
- A load can end early. The rest of the area then stays as it was.
- Too much data or a missing end command did not damage the following pictures.

## Refresh

### Two commands

| Command | Driver | Next command is accepted |
|---|---|---|
| `0x34` | `display`, `display_area` | After the refresh. Until then, the ready pin is low |
| `0x37` | `display_area_buf` | After 11 to 19 ms, **while the refresh is still running** |

After `0x37`, the refresh is over when the register `LUTAFSR` (`0x1224`) is 0. Until then, do not load into the same memory, see
[update buffer](#update-buffer).

### Time

| Mode | Full screen |
|---|---|
| INIT | 1.4 to 1.7 s, rarely up to 2.0 s |
| GC16, GL16 | 0.61 to 0.86 s, rarely 1.0 s |
| DU4 | 0.41 to 0.62 s |
| DU | 0.44 s |
| A2 | 0.21 s (measured with 448×600 pixels) |

The times change between runs in steps, for example 0.61, 0.73, 0.85 or 0.99 s with GC16. Probably the waveform depends on the
temperature. So only compare refreshes of the same run:

| Mode | Full screen | Smaller area |
|---|---|---|
| GC16 | 723 ms | 320×168: 671 ms |
| GC16 | 721 ms | 128×64: 672 ms at the top, 677 ms in the middle, 685 ms at the bottom |
| GC16 | 610 ms | 1872×64 at the top: 561 ms |
| DU4 | 484 ms | 320×168: 433 ms, 32×32: 431 ms |
| DU4 | 413 ms | 1872×64 at the top: 359 ms |

**A smaller area saves only about 50 ms,** no matter how small it is. Further down on the panel, it takes a little longer.

### Picture quality

Judged by eye with black and white content:

- After one refresh from white, A2 looks the same as GC16.
- **After 10 changes with A2, white is slightly darker.** With GC16 and DU4, it is not. So use A2 only for short animations.

## Memory

### Memory map

The controller has 4 or 8 MB, depending on the version. The tested one has 8 MB. For the 1872×1404 panel:

| Address | Size | Content |
|---|---|---|
| `0x000000` to `0x12484F` | 1.2 MB | Used by the controller. Do not write |
| `0x124850` to `0x3A630F` | 2.6 MB | **Frame buffer.** The address is in the device info |
| `0x3A6318` to `0x627DD7` | 2.6 MB | **Update buffer.** The address is in the register `UPBBADDR` (`0x117C`) |
| `0x627DD8` to `0x7FFFFF` | 1.9 MB | **Free:** never changed by loading, refreshing or `sleep` |

- The addresses probably depend on the panel size and the firmware.
- **The memory directly behind the frame buffer is not free,** the update buffer starts there.

### Layout of the frame buffer

- One byte per pixel, row by row, without gaps: `address = start + y * panel width + x`.
- The gray level is in the upper 4 bits, `0` is black and `F` is white. This is the same for pixels sent with 2, 4 or 8 bits.
- **2 bits per pixel turn white into light gray:** it is stored as `C0` instead of `F0`.
- Rotation only changes where a loaded pixel is stored. `W` and `H` are the size of the panel:

  | Rotation | Pixel (x, y) is stored at |
  |---|---|
  | 0° | (x, y) |
  | 90° | (y, H-1-x) |
  | 180° | (W-1-x, H-1-y) |
  | 270° | (W-1-y, x) |

### Addressing

**All memory addresses must be divisible by 4.** Otherwise, without an error:

| Access | What happens |
|---|---|
| Image load | The address is rounded down |
| Burst write | Starts at the next lower multiple of 4 |
| Burst read | Rounded down, or the words arrive in the wrong order |
| Refresh with `0x37` | Wrong picture |

- With 4 bits per pixel, the x position of an image load must be divisible by 4 too. The programming guide asks for multiples of 8 with 2 bits and of
  2 with 8 bits.
- The length of a burst is counted in words of 2 bytes.
- **The address for loading (`LISAR`) stays until it is written again,** also after refreshes, bursts, `sleep` and `standby`. A reset sets it to
  the frame buffer.

### Update buffer

For the pulses of a refresh, the controller needs the old and the new gray level of each pixel. It keeps both in the update buffer, one byte per
pixel:

| Time | Example: from `3` to `A` |
|---|---|
| Before the refresh | `33` |
| During the refresh | `A3`: new level in the upper, old level in the lower 4 bits |
| After the refresh | `AA` |

- A refresh copies the area from the frame buffer. Loading alone does not change the update buffer.
- **Copying the full screen takes 40 to 55 ms,** while the refresh already runs. After `0x37`, the next command is accepted before that, so data
  written then can become part of the picture.
- It shows what the controller wants to show, not what is really on the panel.
- It is useful for tests: it shows the result of a refresh without a camera.

## Special display functions

The driver does not support these yet, see the [todo list](todo.md). For several images, the application has to calculate the address itself.

### 1 bit per pixel

The programming guide calls it "Display 1bpp mode". The frame buffer contains 8 pixels per byte, and the controller turns them into two gray levels
during the refresh:

1. Load the picture with 8 bits per pixel, x and width divided by 8. Bit 0 is the left pixel. The x position should be divisible by 16.
2. Set bit 2 of `0x113A` (bit 18 of `UP1SR`).
3. Write the gray levels to `BGVR` (`0x1250`): upper byte for 0, lower byte for 1. `0x00F0` means 0 = black, 1 = white.
4. Refresh with `0x34` or `0x37`, wait until it is over, and clear the bit again.

- **Sending a full screen takes 0.27 instead of 1.03 s** at 12 MHz.
- The gray levels can be changed without loading again, for example to invert the picture.
- **Seven full screens fit into the frame buffer** next to each other, 236 bytes apart. Show them with `0x37` and the start address plus `n * 236`.
- The setting probably applies to the whole area of a refresh. Not tested.

### Several images

Pictures can be stored in the free memory and shown with `display_area_buf`, without changing the frame buffer.

- **Storing:** load the picture to an address in the free memory with `load_image_area`.
- **Showing:** `0x37` expects the address of a whole screen, and reads the picture at the same position as on the panel:
  `address = picture - y * panel width - x`. It must be divisible by 4.
- **Size:** every picture has rows of the full panel width, also a small one. A second full screen does not fit into the free 1.9 MB, but small pictures
  can be next to each other.
- **The pictures stay** after refreshes, `sleep`, `standby` and a reset.
- `0x34` always shows the frame buffer, no matter where the last picture was loaded.

It saves only the loading, 4 ms for 128×64 pixels, while the refresh takes more than 0.4 s. So it is only worth it for large or often used pictures.

### Fill Rectangle and Alpha Blending

Not tested. The datasheet mentions them, but the guide only names the register for the value (`LUT0ABFRV`, `0x113C`), not how to switch them on. No
open source driver we know of uses them. They work during the refresh, so they would probably change the update buffer, but not the frame buffer.

## Panel power

**If the panel supply fails, all commands still succeed with normal times, but the picture does not change.** Only `get_panel_power_status` shows it.

### What causes a fault

- **Low supply voltage at the start.** `sleep` and `standby` switch the power chip off. It only starts again above about 3.36 V at its input, but
  keeps running below that. So the first refresh after power on or `sleep` is critical. Directly on a Li-ion battery, the start failed from about
  3.55 V. In other runs, the limit was up to 0.1 V higher, so checking the voltage alone is not reliable. The HAT is made for 5 V.
- **Switching on again too soon.** Five tries each, with command `0x38`, counted from the moment when the pins show *off*:

  | Pause | Result |
  |---|---|
  | 0 ms | 5 good, but only after 884 ms |
  | 200 ms | 4 of 5 faults |
  | 300 to 750 ms | **20 of 20 faults** |
  | 900 ms and more | Always good |

  A `sleep` of less than 0.1 s also led to missing pictures.
- **Random content in the frame buffer** during the INIT refresh, followed by a full refresh: 5 of 5 faults. With a white buffer 0 of 5.
  `reset` of the driver clears the buffer first.

### What helps

- **Switch the power off for at least 1 s and on again:** `sleep`, wait, `sys_run`, refresh. The code in the [README](../README.md) repaired
  5 of 5 faults, and the same steps 27 of 27 in earlier tests. It only helps if the supply voltage is high enough.
- Repeating the refresh or an INIT refresh does not help.

### When it is switched on and off

| Step | Panel power |
|---|---|
| Reset, `sys_run` | Stays off |
| Reading the device info or VCOM, loading an image | Stays off |
| `init` with a VCOM different from the current one | On. Probably from setting VCOM |
| **Refresh** | **On,** and stays on. The programming guide says the opposite |
| `sleep`, `standby` | Off |

After a reset, VCOM was -2.5 V, the default in the programming guide. So with another VCOM, `init` sets it after every reset.

### How the driver detects it

`get_panel_power_status` reads the pins between the controller and the power chip (TPS65185 family). The datasheet names the pins, but does not
describe the registers. **So the meaning depends on the board and the controller firmware.**

| Register | Content |
|---|---|
| `0x1E14` | Direction, 1 = output. Always `0x00DE` here. With another value, the driver returns `Unknown` |
| `0x1E16`, high byte | What the controller outputs |
| `0x1E16`, low byte | Level at the pins. Bit 5: power-good. Bit 0: fault line, 0 = fault. Bits 1, 2 and 4: power chip switched on |

| Low byte | Meaning |
|---|---|
| `B7`, `BF` | Good |
| `96`, `9E` | Fault |
| `9F` | Starting |
| `80` | Off |

- It agreed with the measured supply current in 40 of 40 runs, 27 of them with a fault.
- **Exception:** after a `sleep` of less than 0.1 s, power-good was missing right after the refresh in 3 of 4 runs and came later.
- After switching on, power-good came after 140 to 160 ms and a fault after 130 to 210 ms.

**Other registers of the GPIO block,** for further research. They did not change with the panel power:

| Register | Value | Guess |
|---|---|---|
| `0x1E0A` | `00FF` | Eight more pins, all inputs and high. Maybe GPIO0 to GPIO7 |
| `0x1E1E` | `00FF` | Unknown |
| `0x1E20` | `0021` | Unknown. Bits 0 and 5 are the two inputs of `0x1E14` |
| `0x1E00`, `0x1E0C` | `00FF`, `0001` | Unknown |

## Sleep and supply

- **`sys_run` is enough for waking up.** No reset and no delay are needed (more than 800 wake-ups).
- VCOM and packed mode (`I80CPCR`) survive `sleep`.
- After a restart of the host, the controller can be in an undefined state. An `init` with a reset pulse always helped.
- The HAT takes about 1.2 mA at 3.8 V in `sleep`, and about the same in `standby`.
- Charging the capacitors of the board after `sleep` causes a peak of 600 to 700 mA for about 1 ms.
- If you switch off the supply of the HAT, set all signal lines low. Otherwise they feed the board with about 11 mA.

## Things that hang the controller

Only a reset helps then:

- Reading with 5 MHz or more.
- **Reading the registers `0x4000` to `0x41FF`.** The datasheet shows the JPG block there.
- **The temperature command `0x40`:** the next refresh, VCOM or temperature command after reading hangs.

The VCOM command also has a selector 2 on some boards. It is not documented and may store the value permanently, so it was not tried.
