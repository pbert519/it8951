# Memory use of the driver

Analysis of version 0.5.1 and of possible allocation strategies, 2026-12-26. One load per area is implemented, the rest is not.

## Today

The driver itself takes 104 bytes (64-bit computer, without the interface). On the heap:

| What | Heap | When |
|---|---|---|
| Version texts in `DevInfo` | About 16 bytes | Always. `get_dev_info` copies them |
| Buffer for `fill_solid` and `fill_contiguous` | Up to `max_buffer_size` | One allocation per call |
| `draw_iter` | Nothing | – |

The buffer holds full rows, so 936 of 1024 bytes are used for a full row of 1872 pixels, and 396 bytes for a letter of 21×33 pixels.
**If the buffer is too small for one row, the driver panics.**

## One load per area

The controller accepts the data of one load in many transfers. After version 0.5.1, the driver starts one load for the whole area and converts
the pixels row by row. Before, each filled buffer was a load of its own. If there are too few colours, the load ends after the last full
row, and the rest of the area stays as it was.

The driver compared with version 0.5.1 plus the later fixes, on an ESP32-C6 at 12 MHz with `opt-level = "s"`. The times include the calculation
of the pixels:

| Area | Before | Now | Saved |
|---|---|---|---|
| Full screen, picture | 2.62 s | 1.91 s | 27 % |
| Full screen, one colour | 1.19 s | 1.03 s | 13 % |
| 300×100, picture | 30.1 ms | 22.0 ms | 27 % |
| Letter 21×33 | 0.78 ms | 0.63 ms | 20 % |
| 16×16, picture | 0.35 ms | 0.29 ms | 16 % |
| 16×16 in one colour, one pixel | 0.20 ms, 0.07 ms | The same | – |

Each step on its own, measured with prototypes. Their loop differs slightly from the driver's, and was 4 % faster for a full-screen
picture:

| Full screen, picture | `opt-level = "s"` | `opt-level = 3` |
|---|---|---|
| Before | 2.67 s | 2.44 s |
| One load per area | 2.60 s | 2.47 s |
| **And converted row by row** | **1.82 s** | **1.83 s** |
| And the buffer on the stack (prototype) | 1.76 s | 1.78 s |

- **Almost all of the gain for pictures comes from converting them row by row.** One load per area alone hardly helps there.
- **For one colour, the 13 % come from the single load.** There is nothing to convert.
- The stack is 3 % faster for a full screen, although there is only one allocation. Probably the compiler can optimise more if it knows the size of the buffer.

What was checked on the controller:

- **A pause of up to 10 s in the middle of a load** does no harm. The colours are calculated during the load, so they may come slowly.
- **Ending a load early** leaves the rest as it was, for both origins and all rotations. The next load was right.

## Next step: 1 KiB on the stack

**The controller supports up to 2048×2048 pixels, so 1 KiB always holds a full row.** Therefore the buffer can have a fixed size, and
`max_buffer_size` and the panic can go. Version texts of fixed length (`heapless::String<16>`, as in the branch `no-alloc`) replace the last
allocations. Then the driver needs no allocator. A prototype drew the same as the driver.

Open question: should heap or stack be selectable with a feature at compile time?

## Other options

| Strategy | Heap | Speed | Why not |
|---|---|---|---|
| Allocate when needed (today) | Up to `max_buffer_size` per call | 3 % slower | Can fail if the heap is full |
| Allocate once and keep it | `max_buffer_size` all the time | Same as today without the allocations | Takes memory while nothing is drawn |
| Static buffer from the user | None | Same as today | More complicated types for all users |
| Selectable strategy (branch `alloc`) | Selectable | Same as today | One more type parameter on every function |
| No buffer, only `draw_iter` (branch `no-alloc`) | None | Very slow: 9 transfers per pixel | Only as a fallback |
| One load per area, 256 B on the stack | None | 3 % slower than with 1 KiB | Saves 768 bytes of stack, but `OriginTopRight` needs extra code |
| Buffer in the interface | None | Same, faster with DMA | Only needed for DMA, see [staging the buffers](#staging-the-buffers). Can be added later |

## Does it work with every interface?

`IT8951Interface` must accept several calls of `write_multi_data` between the load command and its end command.

| Interface | Several transfers per load | Reason |
|---|---|---|
| SPI | Yes, tested | ITE's sample code sends one transfer per row |
| I80 | Should work | ITE's sample code sends every word separately |
| I2C | Should work | Each packet has its own preamble, like SPI |
| USB | Needs an adapter | Uses other commands. As far as we know, each packet contains its own address and area. Not checked |

Assumptions:

- **An interface accepts 1 KiB in one transfer,** as with today's default. On Linux, `spidev` allows 4 KiB by default.
- **The controller is ready again directly after each transfer.** Otherwise the driver waits at least 200 µs each time. This
  hardly happened on the tested board.
- **Nothing else is sent during a load.** `&mut self` ensures this.

## DMA and async

Full screen with 4 bits per pixel on an ESP32-C6 at 12 MHz, simple test program with raw commands. All compared pixels were right
(25 rows of each picture). The slow picture takes 0.87 s to calculate, similar to the driver. Sending alone takes at least
0.92 s.

| Way of sending | Buffers | One colour | Slow picture | CPU free (slow picture) |
|---|---|---|---|---|
| Without DMA | 1 × 256 B | 1.06 s | 1.92 s | 0 % |
| Without DMA | 1 × 1 KiB | 1.03 s | 1.89 s | 0 % |
| DMA, the CPU waits | 1 × 1 KiB | 0.94 s | 1.81 s | 0 % |
| Async DMA | 1 × 1 KiB | 0.95 s | 1.81 s | 50 % |
| **Async DMA, calculating while sending** | **2 × 1 KiB** | 0.95 s | **0.96 s** | 6 % |
| Same | 2 × 256 B | 1.03 s | 1.02 s | 3 % |
| Same | 2 × 4 KiB | 0.93 s | 0.93 s | 5 % |

- **DMA alone saves little** and needs no change in the driver: `esp-hal` offers it behind the same traits.
- **Calculating while sending halves the time for pictures.** It does not help for areas with one colour.
- **While waiting for a refresh, 99 % of the CPU time is free.** Today the driver polls the ready pin.
- **Small areas get slower with DMA,** because starting it takes time. Slow picture, time per area with all commands:

  | Area | Without DMA, 256 B | Async DMA, 1 × 256 B | 2 × 256 B | 2 × 1 KiB |
  |---|---|---|---|---|
  | 16×16 | **0.25 ms** | 0.36 ms | 0.37 ms | 0.38 ms |
  | 24×33 (letter) | **0.64 ms** | 0.74 ms | 0.66 ms | 0.74 ms |
  | 64×64 | 3.05 ms | 3.12 ms | **1.97 ms** | 2.35 ms |
  | 200×100 | 14.6 ms | 14.6 ms | 8.3 ms | **8.2 ms** |
  | 800×300 | 175 ms | 173 ms | 96 ms | **90 ms** |

What this means for the driver:

1. **Free CPU time during a refresh: a function `is_ready`** that returns at once, see [which calls wait](#which-calls-wait).
   Small change, no async in the driver.
2. **Calculating while sending:** the interface gets two buffers and asks the driver for the next pixels while one is being sent,
   see [staging the buffers](#staging-the-buffers).
3. **A fully async driver** is only worth it if other tasks must run while pictures are loaded. `fill_contiguous` and the other
   functions of `DrawTarget` cannot be async, so it would need its own drawing functions and a second interface trait. If a load is
   cancelled halfway, the end command is missing, so that needs its own handling.

Only the principle of point 2 was measured, not in the driver.

### Which calls wait

`display` and the other refresh functions only start the refresh and return. The controller then works on its own. **Only a command that is
sent before the refresh is over has to wait.**

| Call | Waits for | Time |
|---|---|---|
| `display`, `display_area`, `display_area_buf` | The end of the previous refresh, then sends 9 to 11 short transfers | Short if no refresh is running |
| **Any call after `display` or `display_area`** | **The rest of the refresh.** The ready pin is low | 0.4 to 0.9 s, after INIT up to 1.7 s |
| Drawing, loading or bursts after `display_area_buf` | Until the controller accepts commands again, not for the refresh | 11 to 19 ms |
| `sleep`, `standby` or the next `display...` after `display_area_buf` | The rest of the refresh | 0.4 to 0.9 s |
| `fill_solid`, `fill_contiguous`, `clear`, `load_image_area` | Until everything is sent. The CPU sends it itself | Letter 0.75 ms, full screen 1.2 to 2.4 s |
| `sys_run` | Nothing. The next call waits until the controller is awake | Up to 3 ms |

How the driver waits:

- **For the ready pin:** it reads the pin every 0.2 to 1.6 ms, up to `timeout_interface` (error `BusyTimeout`).
- **For a refresh after `display_area_buf`:** the ready pin is high then, so it reads the register `LUTAFSR` every 1 ms, up to
  `timeout_display_engine` (error `DisplayEngineTimeout`).
- In between, it calls the `delay` of the interface. **Without an operating system, the CPU is busy all the time.** With the
  delay of an operating system such as FreeRTOS, other tasks can run.

`is_ready` tells whether the next call would wait. It makes no call faster, and the driver would still wait on its own, so using it is
optional:

| Application | Without `is_ready` | With `is_ready` |
|---|---|---|
| Draws, refreshes, then `sleep` | `sleep` waits for the whole refresh with a busy CPU | The CPU sleeps or does other work, then calls `sleep` |
| Must react to buttons or the network | Blocked for up to 1.7 s, unless they use interrupts or other tasks | Reacts between two checks |
| Draws the next picture at once | The first transfer waits | The next picture can be calculated in RAM first. Otherwise no gain |
| Has nothing else to do, power does not matter | – | No gain |

What to consider for `is_ready`:

- It must not wait itself: if the ready pin is low, return `false` without reading a register. If it is high, read `LUTAFSR`
  because of `display_area_buf`.
- `IT8951Interface` needs a new function that reads the ready pin without waiting.
- It can be called directly after `display`: the ready pin was low within 6 µs (16 refreshes).
- The timeouts only count the waiting of the driver. An application that only calls `is_ready` needs its own limit.

**Without a change in the driver:** an application that has its own access to the ready pin can sleep until the pin is high and then call
the driver. This does not work after `display_area_buf`. Tested with the light sleep of an ESP32-C6, woken by the ready pin: it slept
through the whole refresh in 8 of 8 cases (0.61 s with DU4, 0.85 s with GC16), and `sleep` was sent up to 6 ms earlier than with the
waiting of the driver. How much energy this saves was not measured.

### Staging the buffers

At 12 MHz, sending 1 KiB takes about 0.7 ms. Calculating it takes about as long for a slow picture. With two buffers, both happen at
the same time, and the slower one decides:

```text
CPU    fill A | fill B | fill A | fill B | ...
DMA           | send A | send B | send A | ...
```

**Idea: the interface owns the buffers and asks the driver to fill them.** Only the interface knows how many it has, where DMA can
read them, and whether they need a preamble:

```rust
/// Sends pixels until `fill` returns 0. `fill` writes the next pixels into the buffer and returns the number of bytes.
fn write_stream(&mut self, fill: &mut dyn FnMut(&mut [u8]) -> usize) -> Result<(), Error> {
    // Default for all interfaces without DMA: one buffer, first calculate, then send
    let mut buffer = [0; 1024]; // always holds a full row
    loop {
        match fill(&mut buffer) {
            0 => return Ok(()),
            length => self.write_multi_data(&buffer[..length])?,
        }
    }
}
```

- `fill_solid` and `fill_contiguous` already send one load in several parts, so they only have to call this function instead.
- Existing interfaces keep working.
- With two buffers of 256 B, a full row does not fit any more. `OriginTopRight` needs 1 KiB each.
- `fill` is an ordinary function, so it works with embedded-graphics, which is not async.
- **Buffer size:** 2 × 1 KiB is enough, 2 × 256 B was 6 % slower for slow pictures. 2 × 4 KiB hardly helps. The length must be a multiple of 2 bytes.
- **Preamble:** the SPI interface keeps the first 2 bytes of each buffer for it and gives `fill` the rest. Then preamble and pixels are
  one DMA transfer. The test did it this way.
- **Place:** DMA cannot read every memory, for example not the flash on the ESP32-C6. On other chips, also some RAM areas are
  excluded, or the cache has to be written back first. So let the application create the buffers and give them to the interface.
- **Ready pin:** check it before each buffer, as today.
- **Errors:** if a transfer fails, stop calling `fill` and return the error. The load is then incomplete, as today.

### Integration with HALs

| Way | Calculating while sending | Works with | Effort |
|---|---|---|---|
| `embedded-hal` (`SpiDevice`), as today | **No**, `write` returns when everything is sent. DMA in the HAL only saves the gaps, 4 to 9 % | Every HAL | None |
| **`embedded-hal-async` (`SpiDevice`)** | Yes | HALs with async SPI, for example `esp-hal`, `esp-idf-hal` and the Embassy HALs | One more interface in this crate |
| DMA functions of one HAL | Yes | Only this HAL | One interface per HAL, outside of this crate |

**`embedded-hal-async` fits best.** The driver stays blocking, only the interface uses async inside of `write_stream`:

```rust
let mut sending = pin!(self.spi.write(&a[..length]));
let done = poll_once(sending.as_mut()); // starts the transfer
let next = fill(&mut b[2..]);           // calculates while DMA sends
if !done {
    block_on(sending)?;                 // waits for the rest
}
swap(&mut a, &mut b);
```

- It relies on the HAL starting the transfer at the first poll. That is usual but not promised by `embedded-hal-async`. If a HAL does not do it,
  the picture is still right, only slower. It worked with `esp-hal`, there with the SPI bus and chip select handled by the test program.
- It must not be called when an async executor has to run other tasks meanwhile: `block_on` blocks them. That would need the fully async
  driver.
- **`esp-hal`** sends buffers in RAM directly and copies others first. Very short transfers go without DMA, so commands and arguments do not
  become slower.
- **The DMA functions of a HAL** often take ownership of the SPI and the buffer during a transfer, for example `write_buffer` in `esp-hal`. The
  interface then has to keep both in an `Option`.
- **Linux:** `spidev` only offers blocking transfers. A second thread would be needed instead.
- **Use one connection for everything.** In both tests, the data read back was wrong after switching from DMA to an SPI without
  DMA. So sending small areas without DMA must go through the same connection, not a second one. Reading must still be slower than writing, so the interface has to change the speed as well.

**Send small areas without DMA,** at least if all pixels fit into the first buffer. Two buffers only help if there is something to
calculate while the first one is sent. 2 × 256 B are the better choice for small areas, 2 × 1 KiB for large ones.
