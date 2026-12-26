# How the driver works

For everybody who changes the driver or writes an own `IT8951Interface`. How the controller itself behaves is in the
[hardware findings](hardware-findings.md). All times are from an ESP32-C6 with SPI at 12 MHz.

## Drawing

`fill_solid` and `fill_contiguous` send an area like this:

1. Cut the area to the display.
2. Start one image load for the whole area.
3. Convert the pixels row by row into a buffer of 1 KiB on the stack. Send the buffer when the next row does not fit.
4. End the load.

`draw_iter` has no buffer and starts one load per pixel, so it is slow.

- **The buffer always holds a full row.** The controller supports up to 2048×2048 pixels, and a pixel has 4 bits. `init` rejects
  larger panels.
- `OriginTopRight` mirrors each row, which needs the full row in the buffer.
- **Too few colors:** the load ends after the last full row. The rest of the area stays as it was.
- **The colors may come slowly:** they are calculated while the load is open. A pause of 10 s did no harm.
- The memory address is only sent if the controller does not know it yet.

**Compared with version 0.5.1 plus the bug fixes of 0.6.0.** That version started one load per filled buffer and calculated the position
of each pixel separately:

| Area | Before | Now | Saved |
|---|---|---|---|
| Full screen, picture | 2.62 s | 1.91 s | 27 % |
| Full screen, one color | 1.19 s | 1.03 s | 13 % |
| 300×100, picture | 30.1 ms | 22.0 ms | 27 % |
| Letter, 21×33 | 0.78 ms | 0.63 ms | 20 % |
| 16×16, picture | 0.35 ms | 0.29 ms | 16 % |
| 16×16 in one color | 0.20 ms | 0.20 ms | – |

For pictures, almost all of it comes from converting row by row. For one color, it comes from the single load.

### Why the buffer is on the stack

The driver needs no allocator, and there is no buffer size that can be too small. It is not faster: with the buffer on the heap, the times were
the same.

| Alternative | Why not |
|---|---|
| Buffer on the heap (until 0.5.1) | Needs an allocator, and fails if the heap is full |
| Heap or stack as a feature | Two versions to test. Only helps if there is a heap, but no 1 KiB of stack. Can be added later |
| Buffer from the application | More complicated types for everybody |
| 256 bytes instead of 1 KiB | About 3 % slower, and `OriginTopRight` would need extra code |
| No buffer, only `draw_iter` | 9 transfers per pixel |
| Buffer in the interface | Only useful for [DMA](dma-and-async.md). Can be added later |

## Which calls wait

**The refresh functions only start the refresh and return.** A command that is sent before the refresh is over has to wait:

| Call | Waits for | Time |
|---|---|---|
| `display`, `display_area`, `display_area_buf` | The end of the previous refresh | Short if none is running |
| **Any command after `display` or `display_area`** | **The rest of the refresh** | 0.2 to 0.9 s, after INIT up to 2 s |
| Drawing or loading after `display_area_buf` | Until the controller accepts commands again, **not** for the refresh | 11 to 19 ms |
| `sleep`, `standby` or a refresh after `display_area_buf` | The rest of the refresh | 0.2 to 0.9 s |
| `fill_solid`, `fill_contiguous`, `load_image_area` | Until everything is sent | Letter 0.6 ms, full screen 1.0 to 1.9 s |
| `sys_run` | Nothing. The next command waits until the controller is awake | Up to 3 ms |

There are two ways of waiting:

- **For the ready pin,** before each transfer: checked every 0.2 to 1.6 ms, up to `timeout_interface` (`BusyTimeout`).
- **For the end of a refresh,** before the next refresh, `sleep` and `standby`: reads the register `LUTAFSR` every 1 ms, up to
  `timeout_display_engine` (`DisplayEngineTimeout`). This is needed because the ready pin is already high again while a refresh of
  `display_area_buf` is running.

In between, the driver calls the `delay` of the interface. Without an operating system, that usually keeps the CPU busy.

### Doing something else during a refresh

An application with its own access to the ready pin can sleep until the pin is high, and then call the driver. This does not work after
`display_area_buf`. With the light sleep of an ESP32-C6, it worked in 8 of 8 refreshes. The saved energy was not measured.

A function `is_ready` would make this simpler, see the [todo list](todo.md). It would not make any call faster, and using it would be optional:
the driver still waits on its own.

| Application | Gain with `is_ready` |
|---|---|
| Refreshes, then calls `sleep` | The CPU can sleep during the refresh |
| Must react to buttons or the network | Can react between two checks |
| Draws the next picture at once | Only if it can calculate the picture in its own memory first |
| Has nothing else to do | None |

For implementing it:

- It must not wait itself. If the ready pin is low, it returns `false` without reading a register. If it is high, it reads `LUTAFSR`.
- `IT8951Interface` needs a new function that reads the ready pin without waiting.
- It can be called directly after `display`: the ready pin was low within 6 µs.
- The application needs its own time limit.

## Writing an own interface

The rules are in the documentation of `IT8951Interface`. The most important ones:

- Wait for the ready pin before each transfer, also before each argument of a command.
- Accept up to 1 KiB in one call of `write_multi_data`. Data from `load_image`, `load_image_area` and `memory_burst_write` can be longer.
- Accept several calls of `write_multi_data` in one image load.

| Interface | Several transfers per load |
|---|---|
| SPI | Tested. Included in this crate |
| I80 | Should work: ITE's sample code sends every word separately |
| I2C | Should work: each packet has its own preamble, as with SPI |
| USB | Needs an adapter, because it uses other commands. Not checked |

## Errors

- **Wrong arguments** (`InvalidArgument`) are found before anything is sent, because the controller does not report them.
- **Implausible device info** (`InvalidDevInfo`) usually means that reading is too fast or the wiring is wrong.
- **After an error of the interface,** the state of the controller is unknown, for example in the middle of a load. Start again with `new` and
  `init`, which resets the controller. `sleep`, `standby` and `sys_run` therefore do not give the driver back if they fail.
- **A failed panel supply is not an error** of any command. Check it with `get_panel_power_status`, see
  [panel power](hardware-findings.md#panel-power).
