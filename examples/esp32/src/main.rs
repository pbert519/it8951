//! Draws a text, then moves a square over the screen. The display sleeps between the updates.
//!
//! For an ESP32-C6. Adapt the pins and [`VCOM`] to your board, then run it with `cargo run --release`.
//! This replaces the firmware and the partition table on the board.

#![no_std]
#![no_main]

mod two_speed_spi;

use embedded_graphics::{
    pixelcolor::Gray4,
    prelude::*,
    primitives::{PrimitiveStyle, Rectangle},
};
use esp_alloc as _;
use esp_backtrace as _;
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    gpio::{Input, InputConfig, Level, Output, OutputConfig},
    spi::master::{Config as SpiConfig, Spi},
};
use it8951::{Config, IT8951, WaveformMode, interface::IT8951SPIInterface};
use two_speed_spi::TwoSpeedSpi;

// The description of the app that the bootloader needs
esp_bootloader_esp_idf::esp_app_desc!();

/// VCOM of the panel in mV, without the minus sign. It is printed on the label of the panel, e.g. -1.59 V.
/// A wrong value can damage the panel.
const VCOM: u16 = 1590;

#[esp_hal::main]
fn main() -> ! {
    esp_println::logger::init_logger_from_env();
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    // The driver allocates its transfer buffers
    esp_alloc::heap_allocator!(size: 64 * 1024);
    let delay = Delay::new();

    // Setup display
    // Enable display power supply, specific to my board configuration
    let _display_en = Output::new(peripherals.GPIO2, Level::High, OutputConfig::default());

    let reset = Output::new(peripherals.GPIO3, Level::High, OutputConfig::default());
    let busy = Input::new(peripherals.GPIO22, InputConfig::default());
    let chip_select = Output::new(peripherals.GPIO21, Level::High, OutputConfig::default());
    let spi = Spi::new(peripherals.SPI2, SpiConfig::default())
        .unwrap()
        .with_sck(peripherals.GPIO20)
        .with_mosi(peripherals.GPIO19)
        .with_miso(peripherals.GPIO18);

    let display_interface =
        IT8951SPIInterface::new(TwoSpeedSpi::new(spi, chip_select), busy, reset, delay);
    let mut epd = IT8951::new(display_interface, Config::default())
        .init(VCOM)
        .unwrap();
    epd.reset().unwrap();

    log::info!("Initialized display: {:?}", epd.get_dev_info());

    // Draw a filled square
    Rectangle::new(Point::new(50, 350), Size::new(20, 20))
        .into_styled(PrimitiveStyle::with_fill(Gray4::BLACK))
        .draw(&mut epd)
        .unwrap();

    // Draw centered text.
    let text = "IT8951 Driver Example";
    embedded_graphics::text::Text::with_alignment(
        text,
        epd.bounding_box().center() + Point::new(0, 15),
        embedded_graphics::mono_font::MonoTextStyle::new(
            &embedded_graphics::mono_font::iso_8859_1::FONT_9X18_BOLD,
            Gray4::new(11),
        ),
        embedded_graphics::text::Alignment::Center,
    )
    .draw(&mut epd)
    .unwrap();

    epd.display(WaveformMode::GL16).unwrap();
    let mut sleppy_epd = epd.sleep().unwrap();

    let mut xpos = -200;

    loop {
        delay.delay_millis(1000);

        // wakeup display
        let mut epd = sleppy_epd.sys_run().unwrap();

        // clear old rectangle
        Rectangle::new(Point::new(xpos, 1000), Size::new(200, 200))
            .into_styled(PrimitiveStyle::with_fill(Gray4::WHITE))
            .draw(&mut epd)
            .unwrap();

        // update rectangle pos
        if xpos >= epd.size().width as i32 {
            xpos = -200;
        } else {
            xpos += 10;
        }

        // draw new rectangle
        Rectangle::new(Point::new(xpos, 1000), Size::new(200, 200))
            .into_styled(PrimitiveStyle::with_fill(Gray4::BLACK))
            .draw(&mut epd)
            .unwrap();

        // Update screen
        epd.display(WaveformMode::A2).unwrap();

        // sleep display
        sleppy_epd = epd.sleep().unwrap();
    }
}
