# Driver for IT8951 E-Paper display

The driver uses the embedded_hal traits as hardware abstraction layer.
This driver can be used with the embedded graphics trait, currently only supporting Gray4 (16 gray levels).

## Details
- IT8951 has an image load engine which can convert pixel data before storing it in the local frame buffer.
- It is possible to read and write the memory directly without using the image load engine
- **Important** Data must always have an even number of bytes!
- The driver needs no allocator. Drawing with embedded_graphics uses a buffer of 1 KiB on the stack.

## Supported devices

It should support all waveshare devices using the IT8951 controller over SPI.
These e-ink screens are known to be working

* [7.8 inch, 1872×1404 pixels, 4-bit grayscale](https://www.waveshare.com/wiki/7.8inch_e-Paper_HAT)
* [10.3 inch, 1872×1404 pixels, 4-bit grayscale](https://www.waveshare.com/wiki/10.3inch_e-Paper_HAT) **Important** This screen needs to be initialized with origin of `TopRight` to be working correctly

## SPI Speed

Write with up to 12 MHz, but read with 2 MHz at most. Faster reads return wrong data or hang the controller.

`embedded-hal` can't change the speed. To use both speeds, wrap your `SpiDevice` as in the [ESP32 example](examples/esp32/src/two_speed_spi.rs). Otherwise use 2 MHz for everything.

## Detect Panel Power Faults

If the panel supply fails, e.g. because of a low supply voltage, all commands still succeed, but the picture does not change. On Waveshare boards, you can check this after a refresh:

```rust
epd.display(WaveformMode::GL16)?;
if epd.get_panel_power_status()? == PanelPowerStatus::Fault {
    // Restart the panel supply and refresh again
    let sleeping = epd.sleep()?;
    delay.delay_ms(1000);
    epd = sleeping.sys_run()?;
    epd.display(WaveformMode::GL16)?;
}
```

This was only tested on the IT8951 HAT (B). See the [hardware findings](docs/hardware-findings.md) for details.

## Performance Considerations
Always prefer the embedded_graphics `fill_solid` and `fill_contiguous` functions over `draw_iter`.
`draw_iter` writes every single pixel to the display, which has a significant overhead.

### Improve Drawing Speed e.g. for Fonts
If your embedded_graphics UI uses a lot of `draw_iter` calls, e.g. for font rendering, please consider using the textbox locally.
A suitable crate is [embedded-graphics-framebuf](https://crates.io/crates/embedded-graphics-framebuf). 
An example can be found in the `test_eink` example.
The idea is to create a local framebuffer to render into, with only the required dimensions e.g. 100x20px on an 1000x800px display.
The local framebuffer can be written sparsely using `draw_iter`. 
Afterwards the full local framebuffer is written to the display using `fill_contiguous`.
On an 200x30px sized Text as used in the example the speed-up is roughly 10x.

## More Documentation

- [How the driver works](docs/driver-design.md): drawing, which calls wait, writing an own interface
- [How the controller behaves](docs/hardware-findings.md): measurements of speed, refresh times, memory and panel power
- [DMA and async](docs/dma-and-async.md): measurements and a plan, not implemented
- [Todo list](docs/todo.md)

## Changelog

### 0.6.0
- **Public API** The driver needs no allocator any more. `Config::max_buffer_size` is removed: the buffer for drawing always has 1 KiB and is on the stack
- **Public API** The versions in `DevInfo` are `heapless::String<16>`
- **Public API** New error `NoAnswer` if the controller does not answer
- **Public API** New error `InvalidDevInfo` from `init` and `attach`, if the panel size or memory address makes no sense
- **Public API** New error `InvalidArgument` for wrong memory addresses, data lengths and areas, before anything is sent. It replaces `interface::Error::BufferAlignment`
- **Public API** `overwrite_default_buffer_address` is removed
- **Public API** `attach` is deprecated, use `init`
- **Own interfaces** An `IT8951Interface` must support several calls of `write_multi_data` per image load, with up to 1 KiB each
- Add `get_panel_power_status` to check the panel supply
- Draw faster: 27 % less time for a full-screen picture, 20 % less for a letter. Drawing uses one image load per area, and the memory address is only sent when it changes
- Fix `fill_contiguous`: it never returned if there were fewer colors than pixels
- Fix `OriginTopRight`: drawings and partial refreshes smaller than the display were at the wrong place
- Fix `sleep` and `standby` after `display_area_buf`: they wait for the end of the refresh
- Fix `timeout_display_engine`: waiting took many times longer than configured
- Fix the length of `memory_burst_read` and `memory_burst_write`: it was twice as long
- Fix firmware and LUT version: the first letter was missing or letters were in the wrong place
- The ESP32 example is for the ESP32-C6 and uses `esp-hal` instead of ESP-IDF. It writes faster than it reads
- The Linux example uses 2 MHz, because faster reading is not reliable

### 0.5.1
- Reset pin is optional
- VCOM during init is optional

### 0.5.0
- Add optional defmt support
- Add display origin support (fixes mirroring on certain devices)
- Allow setting memory buffer address

### 0.4.2
- add display rotation support
- Exponential backoff for `wait_while_busy`

### 0.4.1
- fix divide by zero in fill_solid for zero sized area
- fill_solid correctly skip limit areas to the display bounds

### 0.4.0
- **Public API** `new` expects a `Config` parameter to set timeout and buffer size. Default is implemented with timeouts of 15s and buffer size is 1024 Bytes.    
- Buffer data type changed from u16 to u8
    - **Public API**: `load_image_area`, `load_image`, and `memory_burst_write` functions are now using u8 as buffer type
    - Memory usage is reduced by half (1kByte max. instead of 2kByte)
- **Behavior** Calling `init` no longer clears the eink display. Instead call `reset` directly.
