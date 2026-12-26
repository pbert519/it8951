# Memory use of the driver

Analysis of version 0.5.1 and of possible allocation strategies, 2026-12-26. Nothing of this is implemented yet.

## Today

The driver itself takes 104 bytes (64-bit computer, without the interface). On the heap:

| What | Heap | When |
|---|---|---|
| Version texts in `DevInfo` | About 16 bytes | Always. `get_dev_info` copies them |
| Buffer for `fill_solid` | Up to `max_buffer_size` | One allocation per call |
| Buffer for `fill_contiguous` | Up to `max_buffer_size` | **A new allocation for each filled buffer** |
| `draw_iter` | Nothing | – |

The buffers hold whole rows, so 936 of 1024 bytes are used for a full row of 1872 pixels, and 396 bytes for a letter of 21×33 pixels.

- **Too small buffers panic:** the buffer must hold at least one row.
- **Each filled buffer is a load of its own,** with 14 transfers. So the speed depends on the size of the buffer.

## Better: one load per area

The controller accepts the data of one load in many transfers, also if they end in the middle of a row. So the driver can start one load
for the whole area and send the pixels through a small buffer of fixed size on the stack.

A prototype gave the same picture as today's driver, read back from the controller (samples of the rows for large areas). Times on
an ESP32-C6 at 12 MHz, with the calculation of the pixels:

| Buffer | Heap | Full screen, one colour | Full screen, picture | Letter 21×33, picture |
|---|---|---|---|---|
| Today, 1 KiB | 1 KB | 1.23 s | 2.37 s | 0.75 ms |
| Today, 4 KiB | 4 KB | 1.13 s | 2.23 s | 0.75 ms |
| One load, 64 B | 0 | 1.22 s | 1.99 s | 0.70 ms |
| **One load, 256 B** | **0** | **1.07 s** | **1.79 s** | **0.64 ms** |
| One load, 1024 B | 0 | 1.03 s | 1.74 s | 0.63 ms |

Part of the gain for pictures comes from converting them row by row, not from the buffer.

## Comparison

| Strategy | Heap | Speed | Use |
|---|---|---|---|
| Allocate when needed (today) | Up to `max_buffer_size` for a short time, many allocations | Depends on the buffer | Simple, but can fail if the heap is full |
| Allocate once and keep it | `max_buffer_size` all the time | Same as today without the allocations | Takes memory while nothing is drawn |
| Static buffer from the user | None | Same as today | The buffer still needs one full row. More complicated types for all users |
| Selectable strategy (branch `alloc`) | Selectable | Same as today | One more type parameter on every function |
| No buffer, only `draw_iter` (branch `no-alloc`) | None | Very slow: 14 transfers per pixel | Only as a fallback |
| **One load per area, 256 B on the stack** | **None** | **Fastest on the ESP32** | The buffer does not need to hold a row |

**Recommendation:** one load per area with a small buffer on the stack, 256 bytes by default. The size should be selectable at
compile time, because the best value depends on the platform, see below. Together with version texts of fixed length, the driver
needs no heap at all, and `max_buffer_size` can go. That changes the public interface, so it needs version 0.6.

Open points:

- **`OriginTopRight` mirrors the pixels of each row,** so they cannot be sent in the order in which they arrive. It needs a buffer for one row
  (up to 1 KiB) or several small loads per row.
- The prototype was only tested with `Rotate0`.
- If `fill_contiguous` gets too few colours, the rest of the area must be filled, otherwise the load is incomplete.

## Does it work with every interface?

`IT8951Interface` must accept several calls of `write_multi_data` between the load command and its end command. The trait does not
say so yet.

| Interface | Several transfers per load | Reason |
|---|---|---|
| SPI | Yes, tested | ITE's sample code sends one transfer per row |
| I80 | Should work | ITE's sample code sends every word separately |
| I2C | Should work | Each packet has its own preamble, like SPI |
| USB | Needs an adapter | Uses other commands. As far as we know, each packet contains its own address and area. Not checked |

Assumptions:

- **A transfer costs little.** On Linux, each transfer is a system call. With a large buffer, today's driver needs fewer transfers there
  than 256 bytes would. That is why the size should be selectable.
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
- Small areas such as letters were not measured. Starting DMA takes time, so it probably helps less there.

What this means for the driver:

1. **Free CPU time during a refresh: a function `is_ready`** that reads the ready pin and returns at once. `display` already returns
   when the refresh starts, only the next command waits. An async application can then do other work and ask from time to time.
   Small change, no async in the driver.
2. **Calculating while sending: a new function in `IT8951Interface`** that gets the data and a closure for the next calculation. The
   default sends first and then calculates, so existing interfaces keep working. An interface with DMA starts the transfer, calls the
   closure and then waits. This also works with embedded-graphics, which is not async. Needs a second buffer.
3. **A fully async driver** is only worth it if other tasks must run while pictures are loaded. `fill_contiguous` and the other
   functions of `DrawTarget` cannot be async, so it would need its own drawing functions and a second interface trait. If a load is
   cancelled halfway, the end command is missing, so that needs its own handling.

Only the principle of point 2 was measured, not this function.
