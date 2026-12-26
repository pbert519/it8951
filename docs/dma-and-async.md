# DMA and async

**An idea with measurements, not part of the driver.** Sending the current pixels with DMA while the CPU calculates the next ones halves the time
for large pictures. The plan is in the [todo list](todo.md).

## Measurements

ESP32-C6, SPI at 12 MHz, 4 bits per pixel, with a simple test program instead of the driver. Calculating the slow picture takes 0.87 s, sending
takes at least 0.92 s. All compared pixels were right.

**Full screen:**

| Way of sending | Buffers | One color | Slow picture | CPU free (slow picture) |
|---|---|---|---|---|
| Without DMA | 1 × 256 B | 1.06 s | 1.92 s | 0 % |
| Without DMA | 1 × 1 KiB | 1.03 s | 1.89 s | 0 % |
| DMA, the CPU waits | 1 × 1 KiB | 0.94 s | 1.81 s | 0 % |
| Async DMA | 1 × 1 KiB | 0.95 s | 1.81 s | 50 % |
| **Async DMA, calculating while sending** | **2 × 1 KiB** | 0.95 s | **0.96 s** | 6 % |
| Same | 2 × 256 B | 1.03 s | 1.02 s | 3 % |
| Same | 2 × 4 KiB | 0.93 s | 0.93 s | 5 % |

**Small areas, slow picture:**

| Area | Without DMA, 256 B | Async DMA, 1 × 256 B | 2 × 256 B | 2 × 1 KiB |
|---|---|---|---|---|
| 16×16 | **0.25 ms** | 0.36 ms | 0.37 ms | 0.38 ms |
| Letter, 24×33 | **0.64 ms** | 0.74 ms | 0.66 ms | 0.74 ms |
| 64×64 | 3.05 ms | 3.12 ms | **1.97 ms** | 2.35 ms |
| 200×100 | 14.6 ms | 14.6 ms | 8.3 ms | **8.2 ms** |
| 800×300 | 175 ms | 173 ms | 96 ms | **90 ms** |

- **DMA alone saves little.** It needs no change in the driver if the HAL offers it behind `embedded-hal`.
- **Two buffers halve the time for large pictures,** but do not help for areas in one color.
- **Small areas get slower,** because starting DMA takes time.
- With async, 99 % of the CPU time is free during a refresh. The same is possible with a simple
  [`is_ready`](driver-design.md#doing-something-else-during-a-refresh).

## Plan: the interface owns the buffers

With two buffers, calculating and sending happen at the same time. The slower one decides:

```text
CPU    fill A | fill B | fill A | fill B | ...
DMA           | send A | send B | send A | ...
```

Only the interface knows how many buffers it has, where DMA can read them, and whether they need a preamble. So it owns them and asks the driver to
fill them. A new function in `IT8951Interface`:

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

`fill_solid` and `fill_contiguous` already send one load in several parts, so they only have to call this function. Existing interfaces keep
working, and `fill` is an ordinary function, which fits to embedded-graphics.

Rules for an interface with DMA:

- **Buffers:** 2 × 1 KiB. Larger ones hardly help. Smaller ones do not hold a full row, which the driver needs.
- **Preamble:** keep the first 2 bytes of each buffer for it and give `fill` the rest. Then preamble and pixels are one transfer. The buffer
  must be 2 bytes larger for that.
- **Place:** DMA cannot read every memory, for example not the flash of the ESP32-C6. So the application should create the buffers.
- **Small areas:** send them without DMA, at least if all pixels fit into the first buffer. Use the same SPI connection for it: after switching
  from DMA to a second connection without DMA, the data read back was wrong.
- **Ready pin and speed:** check the pin before each buffer, and still read slower than you write.
- **Errors:** stop calling `fill` and return the error.

## Which HAL functions to use

| Way | Calculates while sending | Works with | Effort |
|---|---|---|---|
| `embedded-hal`, as now | No, `write` returns when everything is sent | Every HAL | None |
| **`embedded-hal-async`** | Yes | HALs with async SPI, for example `esp-hal` and the Embassy HALs | One more interface in this crate |
| DMA functions of a HAL | Yes | Only this HAL | One interface per HAL, outside of this crate |

**`embedded-hal-async` fits best.** The driver stays blocking, and only the interface uses async inside of `write_stream`:

```rust
let mut sending = pin!(self.spi.write(&a[..length]));
let done = poll_once(sending.as_mut()); // starts the transfer
let next = fill(&mut b[2..]);           // calculates while DMA sends
if !done {
    block_on(sending)?;                 // waits for the rest
}
swap(&mut a, &mut b);
```

- It relies on the HAL starting the transfer at the first poll. `embedded-hal-async` does not promise that. Without it, the picture is still
  right, only slower. It worked with `esp-hal`.
- `block_on` blocks an async executor. If other tasks must run while a picture is sent, a fully async driver is needed.
- On Linux, `spidev` only offers blocking transfers. A second thread would be needed.

**A fully async driver** would need its own drawing functions, because embedded-graphics is not async, a second interface trait, and a solution for loads
that are canceled halfway.
