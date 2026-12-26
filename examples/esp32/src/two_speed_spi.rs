//! An SPI device that writes fast and reads slowly.
//!
//! The IT8951 takes data at 12 MHz, but reading is only reliable up to 2 MHz. `embedded-hal` has no way to
//! change the speed, so the driver can't do it. This wrapper sits between the driver and the SPI peripheral
//! and picks the speed for every transaction.

use embedded_hal::spi::{ErrorType, Operation, SpiDevice};
use embedded_hal_bus::spi::{DeviceError, ExclusiveDevice};
use esp_hal::{
    Blocking,
    delay::Delay,
    gpio::Output,
    spi::master::{Config, Spi},
    time::Rate,
};

const WRITE_FREQUENCY: Rate = Rate::from_mhz(12);
const READ_FREQUENCY: Rate = Rate::from_mhz(2);

pub struct TwoSpeedSpi {
    device: ExclusiveDevice<Spi<'static, Blocking>, Output<'static>, Delay>,
    /// The current speed.
    frequency: Rate,
}

impl TwoSpeedSpi {
    /// `spi` needs its pins, except chip select. Its speed is set here.
    pub fn new(spi: Spi<'static, Blocking>, chip_select: Output<'static>) -> Self {
        let device = ExclusiveDevice::new(spi, chip_select, Delay::new()).unwrap();
        let mut this = Self {
            device,
            frequency: WRITE_FREQUENCY,
        };
        this.set_frequency(WRITE_FREQUENCY);
        this
    }

    fn set_frequency(&mut self, frequency: Rate) {
        let config = Config::default().with_frequency(frequency);
        self.device
            .bus_mut()
            .apply_config(&config)
            .expect("the SPI peripheral supports both speeds");
        self.frequency = frequency;
    }
}

impl ErrorType for TwoSpeedSpi {
    type Error = DeviceError<esp_hal::spi::Error, core::convert::Infallible>;
}

impl SpiDevice for TwoSpeedSpi {
    fn transaction(&mut self, operations: &mut [Operation<'_, u8>]) -> Result<(), Self::Error> {
        let only_writes = operations
            .iter()
            .all(|operation| matches!(operation, Operation::Write(_)));
        let frequency = if only_writes {
            WRITE_FREQUENCY
        } else {
            READ_FREQUENCY
        };
        if self.frequency != frequency {
            self.set_frequency(frequency);
        }
        self.device.transaction(operations)
    }
}
