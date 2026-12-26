#![cfg_attr(not(test), no_std)]
#![warn(missing_docs)]

//! IT8951 epaper driver for the waveshare 7.8in display
//! The implementation is based on the IT8951 I80/SPI/I2C programming guide
//! provided by waveshare: <https://www.waveshare.com/wiki/7.8inch_e-Paper_HAT>

use core::{borrow::Borrow, marker::PhantomData};

mod command;
pub mod interface;
pub mod memory_converter_settings;
pub mod origin;
mod register;

use heapless::String;
use memory_converter_settings::MemoryConverterSetting;

#[cfg(feature = "defmt")]
use defmt;

/// Controller Error
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// controller interface error
    Interface(interface::Error),
    /// Timeout
    DisplayEngineTimeout,
    /// The controller does not answer, e.g. because it has no power or the wiring is wrong
    NoAnswer,
    /// The panel size or memory address from the controller makes no sense, e.g. because reading is too fast
    /// or no display is connected
    InvalidDevInfo,
    /// A function was called with a wrong address, data length or area. Its description names the rules.
    /// Nothing was sent to the controller.
    InvalidArgument,
}
impl From<interface::Error> for Error {
    fn from(e: interface::Error) -> Self {
        Error::Interface(e)
    }
}

/// Driver configuration
pub struct Config {
    /// Timeout for the internal display engine
    pub timeout_display_engine: core::time::Duration,
    /// Timeout for the busy pin
    pub timeout_interface: core::time::Duration,
    /// Display rotation
    pub rotation: Rotation,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            timeout_display_engine: core::time::Duration::from_secs(15),
            timeout_interface: core::time::Duration::from_secs(15),
            rotation: Rotation::Rotate0,
        }
    }
}

/// Largest width and height that the controller supports, in pixels
const MAX_PANEL_SIZE: u16 = 2048;

/// Size of the buffer for drawing in bytes. With 4 bits per pixel, it always holds a full row.
const BUFFER_SIZE: usize = MAX_PANEL_SIZE as usize / 2;

/// Device Info Struct
/// Describes the connected display
#[derive(Debug, Clone)]
pub struct DevInfo {
    /// width in pixel of the connected panel
    pub panel_width: u16,
    /// height in pixel of the connected panel
    pub panel_height: u16,
    /// start address of the frame buffer in the controller ram
    pub memory_address: u32,
    /// Controller firmware version
    pub firmware_version: String<16>,
    /// LUT version
    /// The lut describes the waveforms to modify the display content
    /// LUT is specific for every display
    pub lut_version: String<16>,
}

impl DevInfo {
    /// Checks if the controller supports the size, and if the frame buffer (one byte per pixel) fits into its memory.
    /// Finds values that were not read at all or with bytes in the wrong place, but not every wrong bit.
    fn is_plausible(&self) -> bool {
        // The largest version of the controller has 64 Mbit
        const MEMORY_SIZE: u64 = 8 * 1024 * 1024;

        let frame_buffer_size = self.panel_width as u64 * self.panel_height as u64;
        frame_buffer_size > 0
            && self.panel_width <= MAX_PANEL_SIZE
            && self.panel_height <= MAX_PANEL_SIZE
            && self.memory_address > 0
            && self.memory_address.is_multiple_of(4)
            && self.memory_address as u64 + frame_buffer_size <= MEMORY_SIZE
    }
}

/// Describes a area on the display
#[derive(Debug, PartialEq, Eq)]
pub struct AreaImgInfo {
    /// x position (left to right, 0 is top left corner)
    pub area_x: u16,
    /// y position (top to bottom, 0 is top left corner)
    pub area_y: u16,
    /// width (x-axis)
    pub area_w: u16,
    /// height (y-axis)
    pub area_h: u16,
}

#[cfg(feature = "defmt")]
impl defmt::Format for AreaImgInfo {
    fn format(&self, fmt: defmt::Formatter) {
        defmt::write!(
            fmt,
            "Area Img Info {}x{} @ {}x{}",
            self.area_w,
            self.area_h,
            self.area_x,
            self.area_y
        );
    }
}

/// See <https://www.waveshare.com/w/upload/c/c4/E-paper-mode-declaration.pdf> for full description
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[repr(u16)]
pub enum WaveformMode {
    /// used for full erase to white, flashy, should be used if framebuffer is not up to date
    Init = 0,
    /// any graytone to black or white, non flashy
    DirectUpdate = 1,
    /// high image quality, all graytones
    GrayscaleClearing16 = 2,
    ///  sparse content on white, eg. text
    GL16 = 3,
    ///  only in combination with with propertary image preprocessing
    GLR16 = 4,
    /// only in combination with with propertary image preprocessing
    GLD16 = 5,
    /// fast, non-flash, from black/white to black/white only
    A2 = 6,
    /// fast, non flash, from any graytone to 1,6,11,16
    DU4 = 7,
}

/// Sets hardware rotation used by controller
/// This will perform approriate rotation for all public interfaces exposed by the driver
/// Including bounding boxes, pixel, and image drawing
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rotation {
    /// No rotation
    Rotate0,
    /// Rotate 90 degree
    Rotate90,
    /// Rotate 180 degree
    Rotate180,
    /// Rotate 270 degree
    Rotate270,
}

/// State of the panel voltages, see [`IT8951::get_panel_power_status`]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum PanelPowerStatus {
    /// The power chip is switched off, e.g. after `sleep` or `standby`
    Off,
    /// The power chip is switched on, but the voltages are not ready yet
    Starting,
    /// All panel voltages are good
    Good,
    /// The power chip reports a fault. The refresh did not change the picture
    Fault,
    /// The pins are not set up as on the known board, so their meaning is unknown
    Unknown,
}

impl PanelPowerStatus {
    /// Direction of the pins on the known board: only the fault line and power-good are inputs
    const KNOWN_DIRECTION: u16 = 0x00DE;
    /// Low while the power chip reports a fault
    const NO_FAULT: u16 = 1 << 0;
    /// Outputs which switch on the power chip
    const SWITCHED_ON: u16 = 1 << 1 | 1 << 2 | 1 << 4;
    const POWER_GOOD: u16 = 1 << 5;

    fn from_registers(direction: u16, level: u16) -> Self {
        if direction != Self::KNOWN_DIRECTION {
            Self::Unknown
        } else if level & Self::SWITCHED_ON == 0 {
            Self::Off
        } else if level & Self::NO_FAULT == 0 {
            Self::Fault
        } else if level & Self::POWER_GOOD == 0 {
            Self::Starting
        } else {
            Self::Good
        }
    }
}

/// Normal Operation
pub struct Run;
/// The device is either in sleep or standby mode, see [`IT8951::sleep`] and [`IT8951::standby`]
pub struct PowerDown;
/// Not initalised driver after a power cycle
pub struct Off;

/// IT8951 e paper driver
/// The controller supports multiple interfaces
pub struct IT8951<IT8951Interface, TOrigin: Origin, State> {
    interface: IT8951Interface,
    dev_info: Option<DevInfo>,
    marker: core::marker::PhantomData<State>,
    origin: core::marker::PhantomData<TOrigin>,
    config: Config,
    /// The address for loading images that the controller knows. `None` = has to be sent before the next load
    load_address: Option<u32>,
}

impl<IT8951Interface: interface::IT8951Interface, TOrigin: Origin, TState>
    IT8951<IT8951Interface, TOrigin, TState>
{
    fn into_state<TNew>(self) -> IT8951<IT8951Interface, TOrigin, TNew> {
        IT8951::<IT8951Interface, TOrigin, TNew> {
            interface: self.interface,
            dev_info: self.dev_info,
            marker: PhantomData {},
            origin: PhantomData {},
            config: self.config,
            // The controller may forget the address, e.g. during sleep
            load_address: None,
        }
    }
}

impl<IT8951Interface: interface::IT8951Interface> IT8951<IT8951Interface, OriginTopLeft, Off> {
    /// Creates a new controller driver object
    /// Call init afterwards to initalize the controller
    pub fn new(
        interface: IT8951Interface,
        config: Config,
    ) -> IT8951<IT8951Interface, OriginTopLeft, Off> {
        Self::new_with_origin(interface, config, OriginTopLeft {})
    }
}

impl<IT8951Interface: interface::IT8951Interface, TOrigin: Origin>
    IT8951<IT8951Interface, TOrigin, Off>
{
    /// Creates a new controller driver object with a customized origin type
    /// Call init afterwards to initalize the controller
    pub fn new_with_origin(
        mut interface: IT8951Interface,
        mut config: Config,
        _: TOrigin,
    ) -> IT8951<IT8951Interface, TOrigin, Off> {
        interface.set_busy_timeout(config.timeout_interface);
        config.rotation = TOrigin::rotation(config.rotation);
        IT8951 {
            interface,
            dev_info: None,
            marker: PhantomData {},
            origin: PhantomData {},
            config,
            load_address: None,
        }
    }

    /// Resets and initializes the controller. The picture on the display does not change, use [`IT8951::reset`] to clear it
    ///
    /// `vcom` is the voltage from the label of your display in mV, without the minus sign, e.g. 1590 for -1.59 V.
    /// A wrong value can damage the display.
    pub fn init(self, vcom: u16) -> Result<IT8951<IT8951Interface, TOrigin, Run>, Error> {
        let mut it8951 = self.init_no_vcom()?;

        let current_vcom = it8951.get_vcom()?;
        if vcom != current_vcom {
            #[cfg(feature = "defmt")]
            defmt::trace!("Overriding vcom, wanted {}, current {}", vcom, current_vcom);

            it8951.set_vcom(vcom)?;
        }
        Ok(it8951)
    }

    /// Resets and initializes the controller like [`Self::init`], but without setting VCOM
    ///
    /// Use only in case where VCOM is set automatically by the IT8951.
    /// Apparently this only tends to be done where the display and the IT8951
    /// are shipped as one module and the VCOM calibration is stored at the factory
    /// in OTP (one time programmable) memory.
    ///
    /// Verify this by reading VCOM after calling init_no_vcom and see that it has
    /// a sensible value (e.g. not 0x0000 or 0xFFFF)
    pub fn init_no_vcom(mut self) -> Result<IT8951<IT8951Interface, TOrigin, Run>, Error> {
        self.interface.reset()?;

        let mut it8951 = self.into_state::<PowerDown>().sys_run()?;

        let dev_info = it8951.get_system_info()?;

        // Arguments are sent directly after their command. Otherwise they would have to be written to registers
        it8951.write_register(register::I80CPCR, 0x0001)?;

        #[cfg(feature = "defmt")]
        defmt::info!(
            "Initialized screen Resolution {}x{}, LUT {=str}, FWV {=str} MA = {:x}",
            dev_info.panel_width,
            dev_info.panel_height,
            dev_info.lut_version,
            dev_info.firmware_version,
            dev_info.memory_address,
        );

        it8951.dev_info = Some(dev_info);

        Ok(it8951)
    }

    /// Create a new Driver for a controller that was already initialized with [`Self::init`] and kept its power
    /// This can be usefull if the device was still powered on, but the uC restarts.
    #[deprecated(
        since = "0.6.0",
        note = "use `init`: after a restart of the uC, the controller can be in an undefined state"
    )]
    pub fn attach(
        mut interface: IT8951Interface,
        config: Config,
    ) -> Result<IT8951<IT8951Interface, OriginTopLeft, Run>, Error> {
        interface.set_busy_timeout(config.timeout_interface);

        let mut it8951: IT8951<IT8951Interface, OriginTopLeft, Run> = IT8951 {
            interface,
            dev_info: None,
            marker: PhantomData {},
            origin: PhantomData {},
            config,
            load_address: None,
        }
        .sys_run()?;

        it8951.dev_info = Some(it8951.get_system_info()?);

        #[cfg(feature = "defmt")]
        {
            let dev_info = it8951.dev_info.as_ref().unwrap();
            defmt::info!(
                "Attached screen Resolution {}x{}, LUT {=str}, FWV {=str}",
                dev_info.panel_width,
                dev_info.panel_height,
                dev_info.lut_version,
                dev_info.firmware_version,
            );
        }

        Ok(it8951)
    }
}

impl<IT8951Interface: interface::IT8951Interface, TOrigin: Origin>
    IT8951<IT8951Interface, TOrigin, Run>
{
    /// Get the Device information
    pub fn get_dev_info(&self) -> DevInfo {
        self.dev_info.clone().unwrap()
    }

    /// Increases the driver strength
    /// Use only if the image is not clear!
    pub fn enhance_driving_capability(&mut self) -> Result<(), Error> {
        self.write_register(register::DRIVER_STRENGTH, 0x0602)?;

        #[cfg(feature = "defmt")]
        defmt::warn!("Increased driver strength!");

        Ok(())
    }

    /// initalize the frame buffer and clear the display to white
    pub fn reset(&mut self) -> Result<(), Error> {
        self.clear(Gray4::WHITE)?;
        self.display(WaveformMode::Init)?;

        #[cfg(feature = "defmt")]
        defmt::trace!("Cleared display");

        Ok(())
    }

    // load image functions ------------------------------------------------------------------------------------------

    /// Loads a full frame into the controller frame buffer using the pixel preprocessor
    /// Warning: For the most usecases, the underlying spi transfer ist not capable to transfer a complete frame
    /// split the frame into multiple areas and use load_image_area instead
    /// The address must be divisible by 4, and the data must have an even number of bytes
    pub fn load_image<TMemoryConverterSetting: Borrow<MemoryConverterSetting>>(
        &mut self,
        target_mem_addr: u32,
        image_settings: TMemoryConverterSetting,
        data: &[u8],
    ) -> Result<(), Error> {
        Self::check_address(target_mem_addr)?;
        Self::check_data_length(data)?;
        self.set_target_memory_addr(target_mem_addr)?;

        self.interface.write_command(command::IT8951_TCON_LD_IMG)?;
        self.interface
            .write_data(image_settings.borrow().into_arg())?;

        self.interface.write_multi_data(data)?;

        self.interface
            .write_command(command::IT8951_TCON_LD_IMG_END)?;

        #[cfg(feature = "defmt")]
        defmt::trace!("Loaded full image");
        Ok(())
    }

    /// Loads pixel data into the controller frame buffer using the pixel preprocessor
    /// Memory Address should be read from the dev_info struct and must be divisible by 4
    /// Data must have an even number of bytes. With 4 bits per pixel, area_x must be divisible by 4 (not checked)
    /// ImageSettings define the layout of the data buffer
    /// AreaInfo describes the frame buffer area which should be updated
    pub fn load_image_area<TMemoryConverterSetting: Borrow<MemoryConverterSetting>>(
        &mut self,
        target_mem_addr: u32,
        image_settings: TMemoryConverterSetting,
        area_info: &AreaImgInfo,
        data: &[u8],
    ) -> Result<(), Error> {
        // Note that area_info does not need to be rotated here, as controller hw will do the rotation
        Self::check_address(target_mem_addr)?;
        Self::check_data_length(data)?;

        self.start_load(target_mem_addr, image_settings.borrow(), area_info)?;
        self.interface.write_multi_data(data)?;
        self.end_load()?;

        #[cfg(feature = "defmt")]
        defmt::trace!("Loaded image area {}", area_info);

        Ok(())
    }

    /// Starts to load an area. Then send all pixels with one or more calls of `write_multi_data`, and call [`Self::end_load`]
    fn start_load(
        &mut self,
        target_mem_addr: u32,
        image_settings: &MemoryConverterSetting,
        area_info: &AreaImgInfo,
    ) -> Result<(), Error> {
        self.set_target_memory_addr(target_mem_addr)?;
        self.interface.write_command_with_args(
            command::IT8951_TCON_LD_IMG_AREA,
            &[
                image_settings.into_arg(),
                area_info.area_x,
                area_info.area_y,
                area_info.area_w,
                area_info.area_h,
            ],
        )?;
        Ok(())
    }

    fn end_load(&mut self) -> Result<(), Error> {
        self.interface
            .write_command(command::IT8951_TCON_LD_IMG_END)?;
        Ok(())
    }

    /// Sends the address for loading images, if the controller does not know it yet
    fn set_target_memory_addr(&mut self, target_mem_addr: u32) -> Result<(), Error> {
        if self.load_address == Some(target_mem_addr) {
            return Ok(());
        }
        // If sending fails, the controller may have only half of the address
        self.load_address = None;
        self.write_register(register::LISAR + 2, (target_mem_addr >> 16) as u16)?;
        self.write_register(register::LISAR, target_mem_addr as u16)?;
        self.load_address = Some(target_mem_addr);

        #[cfg(feature = "defmt")]
        defmt::trace!("Target memory addr set {:x}", target_mem_addr);

        Ok(())
    }

    // buffer functions -------------------------------------------------------------------------------------------------

    /// Reads the given memory address from the controller ram into data
    /// The address must be divisible by 4, and the buffer must have an even number of bytes
    pub fn memory_burst_read(&mut self, memory_address: u32, data: &mut [u8]) -> Result<(), Error> {
        Self::check_address(memory_address)?;
        Self::check_data_length(data)?;

        let words = data.len() / 2;
        let args = [
            memory_address as u16,
            (memory_address >> 16) as u16,
            words as u16,
            (words >> 16) as u16,
        ];
        self.interface
            .write_command_with_args(command::IT8951_TCON_MEM_BST_RD_T, &args)?;
        self.interface
            .write_command(command::IT8951_TCON_MEM_BST_RD_S)?;

        self.interface.read_multi_data(data)?;

        self.interface
            .write_command(command::IT8951_TCON_MEM_BST_END)?;

        #[cfg(feature = "defmt")]
        defmt::trace!(
            "Read {} bytes of data from {:x}",
            data.len(),
            memory_address
        );

        Self::convert_endianness(data);

        Ok(())
    }

    /// Writes a buffer of u16 values to the given memory address in the controller ram
    /// The address must be divisible by 4, and the buffer must have an even number of bytes
    ///
    /// **Changes `data`:** the two bytes of each value are swapped for sending, and stay swapped afterwards.
    pub fn memory_burst_write(
        &mut self,
        memory_address: u32,
        data: &mut [u8],
    ) -> Result<(), Error> {
        Self::check_address(memory_address)?;
        Self::check_data_length(data)?;

        let words = data.len() / 2;
        let args = [
            memory_address as u16,
            (memory_address >> 16) as u16,
            words as u16,
            (words >> 16) as u16,
        ];
        self.interface
            .write_command_with_args(command::IT8951_TCON_MEM_BST_WR, &args)?;

        Self::convert_endianness(data);

        self.interface.write_multi_data(data)?;

        self.interface
            .write_command(command::IT8951_TCON_MEM_BST_END)?;

        #[cfg(feature = "defmt")]
        defmt::trace!("Wrote {} bytes of data to {:x}", data.len(), memory_address);

        Ok(())
    }

    // display functions ------------------------------------------------------------------------------------------------

    /// Refresh a specific area of the display with the frame buffer content
    /// A usecase specific wafeform must be selected by the user
    /// The area must be inside of the display
    ///
    /// Does not wait for the end of the refresh, which takes 0.2 to 2 s. If another command is sent before that,
    /// that command waits.
    pub fn display_area(
        &mut self,
        area_info: &AreaImgInfo,
        mode: WaveformMode,
    ) -> Result<(), Error> {
        let area_info = self.rotate_area_info(area_info)?;

        self.wait_for_display_ready()?;
        let args = [
            area_info.area_x,
            area_info.area_y,
            area_info.area_w,
            area_info.area_h,
            mode as u16,
        ];

        self.interface
            .write_command_with_args(command::USDEF_I80_CMD_DPY_AREA, &args)?;

        #[cfg(feature = "defmt")]
        defmt::trace!(
            "Refreshed display area {} with mode {}",
            area_info,
            mode.clone()
        );

        Ok(())
    }

    /// Refresh a specific area of the display from a dedicated frame buffer
    /// A usecase specific wafeform must be selected by the user
    /// The address must be divisible by 4, and the area must be inside of the display
    ///
    /// Unlike after [`Self::display_area`], the controller accepts commands while the refresh is running. Do not
    /// change the shown picture in the controller ram until the refresh is over.
    pub fn display_area_buf(
        &mut self,
        area_info: &AreaImgInfo,
        mode: WaveformMode,
        target_mem_addr: u32,
    ) -> Result<(), Error> {
        Self::check_address(target_mem_addr)?;

        let area_info = self.rotate_area_info(area_info)?;
        let args = [
            area_info.area_x,
            area_info.area_y,
            area_info.area_w,
            area_info.area_h,
            mode as u16,
            target_mem_addr as u16,
            (target_mem_addr >> 16) as u16,
        ];

        self.wait_for_display_ready()?;
        self.interface
            .write_command_with_args(command::USDEF_I80_CMD_DPY_BUF_AREA, &args)?;

        #[cfg(feature = "defmt")]
        defmt::trace!(
            "Refreshed display area {} with mode {} from addr {}",
            area_info,
            mode,
            target_mem_addr
        );

        Ok(())
    }

    /// Refresh the full E-Ink display with the frame buffer content
    /// A usecase specific wafeform must be selected by the user
    ///
    /// Does not wait for the end of the refresh, see [`Self::display_area`].
    pub fn display(&mut self, mode: WaveformMode) -> Result<(), Error> {
        let size = self.size();

        self.display_area(
            &AreaImgInfo {
                area_x: 0,
                area_y: 0,
                area_w: size.width as u16,
                area_h: size.height as u16,
            },
            mode,
        )?;
        Ok(())
    }

    // misc  ------------------------------------------------------------------------------------------------

    /// Waits until no refresh is running
    fn wait_for_display_ready(&mut self) -> Result<(), Error> {
        // The driver has no clock, so it adds up the delays. The time for reading the register is not included.
        // It is much shorter than this delay, so the error is small.
        const DELAY: core::time::Duration = core::time::Duration::from_millis(1);

        let mut waited = core::time::Duration::ZERO;
        loop {
            match self.read_register(register::LUTAFSR)? {
                0 => return Ok(()),
                // Without an answer, the data line stays high. A refresh only sets the bit of its LUT engine.
                0xFFFF => return Err(Error::NoAnswer),
                _ => {}
            }
            if waited >= self.config.timeout_display_engine {
                return Err(Error::DisplayEngineTimeout);
            }
            self.interface.delay(DELAY)?;
            waited += DELAY;
        }
    }

    /// Activate sleep power mode, the recommended mode between two refreshes
    ///
    /// Waits for the end of a running refresh.
    ///
    /// All clocks, pll, osc and the panel power are off. The ram keeps the frame buffer.
    ///
    /// After [`Self::sys_run`], the next command was accepted within 3 ms. Stay in this mode for at least 1 s:
    /// if the panel power is switched on again too soon, the power chip can report a fault.
    ///
    /// If this fails, the driver is lost. Start again with `new` and `init`, which resets the controller.
    pub fn sleep(mut self) -> Result<IT8951<IT8951Interface, TOrigin, PowerDown>, Error> {
        self.wait_for_display_ready()?;
        self.interface.write_command(command::IT8951_TCON_SLEEP)?;

        #[cfg(feature = "defmt")]
        defmt::trace!("Sleep mode");

        Ok(self.into_state())
    }

    /// Activate standby power mode
    ///
    /// Waits for the end of a running refresh.
    ///
    /// Like [`Self::sleep`], but pll and osc keep running. The ram keeps the frame buffer.
    ///
    /// According to the datasheet, the panel power stays on too. On the tested Waveshare HAT (B) it was off, and
    /// the current was about the same as in sleep mode. So prefer [`Self::sleep`], unless your board behaves
    /// differently.
    ///
    /// If this fails, the driver is lost. Start again with `new` and `init`, which resets the controller.
    pub fn standby(mut self) -> Result<IT8951<IT8951Interface, TOrigin, PowerDown>, Error> {
        self.wait_for_display_ready()?;
        self.interface.write_command(command::IT8951_TCON_STANDBY)?;

        #[cfg(feature = "defmt")]
        defmt::trace!("Standby mode");

        Ok(self.into_state())
    }

    fn get_system_info(&mut self) -> Result<DevInfo, Error> {
        self.interface
            .write_command(command::USDEF_I80_CMD_GET_DEV_INFO)?;

        self.interface.wait_while_busy()?;

        // 40 bytes payload
        let mut buf = [0x0000; 40];
        self.interface.read_multi_data(&mut buf)?;

        let dev_info = Self::parse_dev_info(buf);
        if !dev_info.is_plausible() {
            return Err(Error::InvalidDevInfo);
        }
        Ok(dev_info)
    }

    fn parse_dev_info(mut buf: [u8; 40]) -> DevInfo {
        Self::convert_endianness(&mut buf);

        DevInfo {
            panel_width: u16::from_be_bytes([buf[1], buf[0]]),
            panel_height: u16::from_be_bytes([buf[3], buf[2]]),
            memory_address: u32::from_be_bytes([buf[7], buf[6], buf[5], buf[4]]),
            firmware_version: Self::firmware_to_str(&mut buf[8..24]),
            lut_version: Self::buf_to_str(&buf[24..40]),
        }
    }

    /// Some controllers send the firmware version in the other byte order than everything else.
    /// Then a zero is in the middle of the text, e.g. ".v.0\01" instead of "v.0.1".
    fn firmware_to_str(buffer: &mut [u8]) -> String<16> {
        let zero_before_character = buffer.windows(2).any(|pair| pair[0] == 0 && pair[1] != 0);
        if zero_before_character {
            Self::convert_endianness(buffer);
        }
        Self::buf_to_str(buffer)
    }

    /// The controller does not report wrong addresses, but reads or writes at the wrong place
    fn check_address(memory_address: u32) -> Result<(), Error> {
        if !memory_address.is_multiple_of(4) {
            #[cfg(feature = "defmt")]
            defmt::warn!("Memory address {:x} is not divisible by 4", memory_address);

            return Err(Error::InvalidArgument);
        }
        Ok(())
    }

    /// The controller transfers words of 2 bytes
    fn check_data_length(data: &[u8]) -> Result<(), Error> {
        if data.is_empty() || !data.len().is_multiple_of(2) {
            #[cfg(feature = "defmt")]
            defmt::warn!("Data length {} is 0 or odd", data.len());

            return Err(Error::InvalidArgument);
        }
        Ok(())
    }

    fn convert_endianness(buffer: &mut [u8]) {
        for i in (0..buffer.len()).step_by(2) {
            buffer.swap(i, i + 1)
        }
    }

    /// Skips all zeros instead of stopping at the first one: the LUT version "M841T" arrives as "M841\0T".
    /// Also skips bytes that are not ASCII. They only come from wrong reading, and need 2 bytes each in a `String`.
    fn buf_to_str(buffer: &[u8]) -> String<16> {
        String::from_iter(
            buffer
                .iter()
                .filter(|raw| raw.is_ascii() && **raw != 0)
                .map(|c| char::from(*c)),
        )
    }

    /// Get the current VCOM setting for the panel
    /// This should normally be set at initialising either by passing a value to init
    /// or will be loaded automatically by the IT8951 from OTP (one time programmable memory)
    pub fn get_vcom(&mut self) -> Result<u16, Error> {
        self.interface.write_command(command::USDEF_I80_CMD_VCOM)?;
        self.interface.write_data(0x0000)?;
        let vcom = self.interface.read_data()?;

        #[cfg(feature = "defmt")]
        defmt::trace!("CURRENT VCOM = {}", vcom);

        Ok(vcom)
    }

    /// Sets the VCOM for the panel
    /// Set this with extreme caution. Using the wrong value can damage your panel. This will normally
    /// be set during initialising.
    pub fn set_vcom(&mut self, vcom: u16) -> Result<(), Error> {
        self.interface.write_command(command::USDEF_I80_CMD_VCOM)?;
        self.interface.write_data(0x0001)?;
        self.interface.write_data(vcom)?;

        #[cfg(feature = "defmt")]
        defmt::trace!("VCOM Set {}", vcom);

        Ok(())
    }

    /// Reads whether the panel voltages are good
    ///
    /// All commands succeed even if the panel supply fails, and the picture just does not change.
    /// This is the only way to notice it.
    ///
    /// Call it after a refresh, e.g. [`Self::display`]: the controller switches the voltages on for the
    /// refresh, and they stay on until [`Self::sleep`] or [`Self::standby`]. Before the first refresh after
    /// [`Self::sleep`], the status is [`PanelPowerStatus::Off`].
    ///
    /// To clear a fault, call [`Self::sleep`], wait for at least 1 s, call [`Self::sys_run`] and refresh again.
    /// This only helps if the supply voltage is high enough.
    ///
    /// **Not documented by ITE.** It reads the pins between the controller and the power chip
    /// (registers 0x1E14 and 0x1E16). Their meaning depends on the board and the controller firmware. It was
    /// only tested on one Waveshare HAT (B). Test it on your board, also with a failing supply.
    pub fn get_panel_power_status(&mut self) -> Result<PanelPowerStatus, Error> {
        let direction = self.read_register(register::GPIO8_15_DIRECTION)?;
        let level = self.read_register(register::GPIO8_15_LEVEL)?;
        Ok(PanelPowerStatus::from_registers(direction, level))
    }

    /// Reading some addresses hangs the controller, e.g. 0x4000 to 0x41FF
    fn read_register(&mut self, reg: u16) -> Result<u16, Error> {
        self.interface.write_command(command::IT8951_TCON_REG_RD)?;
        self.interface.write_data(reg)?;
        let data = self.interface.read_data()?;
        Ok(data)
    }

    fn write_register(&mut self, reg: u16, data: u16) -> Result<(), Error> {
        self.interface.write_command(command::IT8951_TCON_REG_WR)?;
        self.interface.write_data(reg)?;
        self.interface.write_data(data)?;
        Ok(())
    }

    fn rotate_area_info(&self, area: &AreaImgInfo) -> Result<AreaImgInfo, Error> {
        use Rotation::*;

        let size = self.size();
        if area.area_x as u32 + area.area_w as u32 > size.width
            || area.area_y as u32 + area.area_h as u32 > size.height
        {
            #[cfg(feature = "defmt")]
            defmt::warn!(
                "{} is outside of the display ({}x{})",
                area,
                size.width,
                size.height
            );

            return Err(Error::InvalidArgument);
        }

        let info = self.dev_info.as_ref().expect("Unable to load device info");
        let (pw, ph) = (info.panel_width, info.panel_height);

        let x = TOrigin::area_x(area, size.width as u16);
        let (y, w, h) = (area.area_y, area.area_w, area.area_h);

        let (x, y, w, h) = match self.config.rotation {
            Rotate0 => (x, y, w, h),
            Rotate90 => (y, ph - w - x, h, w),
            Rotate180 => (pw - w - x, ph - h - y, w, h),
            Rotate270 => (pw - h - y, x, h, w),
        };

        Ok(AreaImgInfo {
            area_x: x,
            area_y: y,
            area_w: w,
            area_h: h,
        })
    }
}

impl<IT8951Interface: interface::IT8951Interface, TOrigin: Origin>
    IT8951<IT8951Interface, TOrigin, PowerDown>
{
    /// Activate active power mode
    /// This is the normal operation power mode
    ///
    /// If this fails, the driver is lost. Start again with `new` and `init`, which resets the controller.
    pub fn sys_run(mut self) -> Result<IT8951<IT8951Interface, TOrigin, Run>, Error> {
        self.interface.write_command(command::IT8951_TCON_SYS_RUN)?;

        #[cfg(feature = "defmt")]
        defmt::trace!("Sys run");

        Ok(self.into_state())
    }
}

// --------------------------- embedded graphics support --------------------------------------

use embedded_graphics_core::{pixelcolor::Gray4, prelude::*, primitives::Rectangle};

use crate::origin::{Origin, OriginTopLeft};

/// Bytes for one row of an area with 4 bits per pixel. The controller expects words of 4 pixels, and the first one
/// starts at a multiple of 4.
fn bytes_per_row(area: &Rectangle) -> usize {
    let pixels_before = area.top_left.x as usize % 4;
    (pixels_before + area.size.width as usize).div_ceil(4) * 2
}

impl<IT8951Interface: interface::IT8951Interface, TOrigin: Origin>
    IT8951<IT8951Interface, TOrigin, Run>
{
    /// Starts to load an area of a drawing, which must be inside of the display
    fn start_drawing(&mut self, area: &Rectangle) -> Result<(), Error> {
        let mut area_info = AreaImgInfo {
            area_x: area.top_left.x as u16,
            area_y: area.top_left.y as u16,
            area_w: area.size.width as u16,
            area_h: area.size.height as u16,
        };
        area_info.area_x = TOrigin::area_x(&area_info, self.size().width as u16);

        let memory_address = self
            .dev_info
            .as_ref()
            .map(|d| d.memory_address)
            .expect("Dev info not initialized");
        let image_settings = MemoryConverterSetting {
            rotation: (&self.config.rotation).into(),
            ..Default::default()
        };
        self.start_load(memory_address, &image_settings, &area_info)
    }
}

impl<IT8951Interface: interface::IT8951Interface, TOrigin: Origin> DrawTarget
    for IT8951<IT8951Interface, TOrigin, Run>
{
    type Color = Gray4;

    type Error = Error;

    fn clear(&mut self, color: Self::Color) -> Result<(), Self::Error> {
        let size = self.size();

        self.fill_solid(
            &Rectangle::new(
                Point::zero(),
                Size {
                    width: size.width,
                    height: size.height,
                },
            ),
            color,
        )
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        // only update visible content
        let area = area.intersection(&self.bounding_box());
        // if the area is zero sized, skip drawing
        if area.is_zero_sized() {
            return Ok(());
        }

        let buffer = [color.luma() << 4 | color.luma(); BUFFER_SIZE];
        let mut bytes_left = bytes_per_row(&area) * area.size.height as usize;

        self.start_drawing(&area)?;
        while bytes_left > 0 {
            let length = bytes_left.min(buffer.len());
            self.interface.write_multi_data(&buffer[..length])?;
            bytes_left -= length;
        }
        self.end_load()?;

        #[cfg(feature = "defmt")]
        defmt::trace!("Embedded graphics: Fill solid");

        Ok(())
    }

    fn fill_contiguous<I>(&mut self, area: &Rectangle, colors: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Self::Color>,
    {
        let visible = area.intersection(&self.bounding_box());
        if visible.is_zero_sized() {
            return Ok(());
        }

        // Skip the colors of the rows above the display
        let hidden_rows = (visible.top_left.y - area.top_left.y) as usize;
        let mut colors = colors
            .into_iter()
            .skip(hidden_rows * area.size.width as usize);

        let bytes_per_row = bytes_per_row(&visible);
        let mut buffer = [0; BUFFER_SIZE];
        // Bytes of the buffer that hold finished rows
        let mut used = 0;

        self.start_drawing(&visible)?;
        'rows: for _ in visible.rows() {
            if used + bytes_per_row > buffer.len() {
                self.interface.write_multi_data(&buffer[..used])?;
                used = 0;
            }

            let row = &mut buffer[used..used + bytes_per_row];
            row.fill(0);
            for x in area.columns() {
                // There may be fewer colors than pixels. Then only the full rows are drawn
                let Some(color) = colors.next() else {
                    break 'rows;
                };
                if visible.columns().contains(&x) {
                    let (byte, shift) = TOrigin::position_in_row(&visible, x, bytes_per_row);
                    row[byte] |= color.luma() << shift;
                }
            }
            used += bytes_per_row;
        }
        if used > 0 {
            self.interface.write_multi_data(&buffer[..used])?;
        }
        // The controller accepts the end of the load before all pixels were sent. The rest of the area stays as it is
        self.end_load()?;

        #[cfg(feature = "defmt")]
        defmt::trace!("Embedded graphics: Fill contiguous");

        Ok(())
    }

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = embedded_graphics_core::Pixel<Self::Color>>,
    {
        let memory_address = self
            .dev_info
            .as_ref()
            .map(|d| d.memory_address)
            .expect("Dev info not initialized");
        let size = self.size();
        let width = size.width as i32;
        let height = size.height as i32;
        for Pixel(coord, color) in pixels.into_iter() {
            if (coord.x >= 0 && coord.x < width) && (coord.y >= 0 && coord.y < height) {
                let raw_color = color.luma();
                let data = [raw_color << 4 | raw_color, raw_color << 4 | raw_color];

                let mut area = AreaImgInfo {
                    area_x: coord.x as u16,
                    area_y: coord.y as u16,
                    area_w: 1,
                    area_h: 1,
                };
                area.area_x = TOrigin::area_x(&area, size.width as u16);

                self.load_image_area(
                    memory_address,
                    MemoryConverterSetting {
                        rotation: (&self.config.rotation).into(),
                        ..Default::default()
                    },
                    &area,
                    &data,
                )?;
            }
        }

        #[cfg(feature = "defmt")]
        defmt::trace!("Embedded graphics: Draw iter");

        Ok(())
    }
}

impl<IT8951Interface: interface::IT8951Interface, TOrigin: Origin> OriginDimensions
    for IT8951<IT8951Interface, TOrigin, Run>
{
    fn size(&self) -> Size {
        let dev_info = self.dev_info.as_ref().unwrap();
        let (w, h) = (dev_info.panel_width as u32, dev_info.panel_height as u32);
        let (w, h) = match self.config.rotation {
            Rotation::Rotate0 | Rotation::Rotate180 => (w, h),
            Rotation::Rotate90 | Rotation::Rotate270 => (h, w),
        };
        Size::new(w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Mock interface for testing
    struct MockInterface {
        commands: Vec<(u16, Vec<u16>)>,
        /// Data of each call of `write_multi_data`
        data: Vec<Vec<u8>>,
        /// Values for the next calls of `read_data`, then 0
        reads: Vec<u16>,
        timeout: core::time::Duration,
        /// Sum of all delays
        delayed: core::time::Duration,
        /// Answer of the controller for the device info
        dev_info: [u8; 40],
    }

    impl MockInterface {
        fn new() -> Self {
            MockInterface {
                commands: Vec::new(),
                data: Vec::new(),
                reads: Vec::new(),
                timeout: core::time::Duration::from_secs(1),
                delayed: core::time::Duration::ZERO,
                dev_info: [0; 40],
            }
        }
    }

    impl interface::IT8951Interface for MockInterface {
        fn set_busy_timeout(&mut self, timeout: core::time::Duration) {
            self.timeout = timeout;
        }

        fn wait_while_busy(&mut self) -> Result<(), interface::Error> {
            Ok(())
        }

        fn write_data(&mut self, data: u16) -> Result<(), interface::Error> {
            // An argument of the last command
            self.commands.last_mut().unwrap().1.push(data);
            Ok(())
        }

        fn write_multi_data(&mut self, data: &[u8]) -> Result<(), interface::Error> {
            self.data.push(data.to_vec());
            Ok(())
        }

        fn write_command(&mut self, cmd: u16) -> Result<(), interface::Error> {
            self.commands.push((cmd, Vec::new()));
            Ok(())
        }

        fn write_command_with_args(
            &mut self,
            cmd: u16,
            args: &[u16],
        ) -> Result<(), interface::Error> {
            self.commands.push((cmd, args.to_vec()));
            Ok(())
        }

        fn read_data(&mut self) -> Result<u16, interface::Error> {
            if self.reads.is_empty() {
                return Ok(0);
            }
            Ok(self.reads.remove(0))
        }

        fn read_multi_data(&mut self, buf: &mut [u8]) -> Result<(), interface::Error> {
            // Only the device info is read with 40 bytes
            if buf.len() == 40 {
                buf.copy_from_slice(&self.dev_info);
            }
            Ok(())
        }

        fn reset(&mut self) -> Result<(), interface::Error> {
            Ok(())
        }

        fn delay(&mut self, duration: core::time::Duration) -> Result<(), interface::Error> {
            self.delayed += duration;
            Ok(())
        }
    }

    /// A running driver with a limit of 5 ms for the display engine. `lutafsr` are the values of the register,
    /// one for each read, then 0.
    fn driver_with_lutafsr(lutafsr: Vec<u16>) -> IT8951<MockInterface, OriginTopLeft, Run> {
        let mut mock = MockInterface::new();
        mock.reads = lutafsr;
        let config = Config {
            timeout_display_engine: core::time::Duration::from_millis(5),
            ..Default::default()
        };
        IT8951::<_, _, Off>::new(mock, config).into_state::<Run>()
    }

    #[test]
    fn waits_until_the_refresh_is_finished() {
        let mut driver = driver_with_lutafsr(vec![1, 1, 1, 0]);

        assert_eq!(driver.wait_for_display_ready(), Ok(()));

        assert_eq!(
            driver.interface.delayed,
            core::time::Duration::from_millis(3)
        );
    }

    #[test]
    fn a_refresh_that_never_ends_is_a_timeout_after_the_configured_time() {
        let mut driver = driver_with_lutafsr(vec![1; 1000]);

        assert_eq!(
            driver.wait_for_display_ready(),
            Err(Error::DisplayEngineTimeout)
        );

        assert_eq!(
            driver.interface.delayed,
            core::time::Duration::from_millis(5)
        );
    }

    #[test]
    fn a_missing_controller_is_an_error_at_once() {
        let mut driver = driver_with_lutafsr(vec![0xFFFF; 1000]);

        assert_eq!(driver.wait_for_display_ready(), Err(Error::NoAnswer));

        assert_eq!(driver.interface.delayed, core::time::Duration::ZERO);
    }

    #[test]
    fn sleep_and_standby_wait_for_the_end_of_the_refresh() {
        let sleeping = driver_with_lutafsr(vec![1, 1, 1, 0]).sleep().ok().unwrap();
        let standby = driver_with_lutafsr(vec![1, 1, 1, 0])
            .standby()
            .ok()
            .unwrap();

        assert_eq!(sleeping.interface.delayed.as_millis(), 3);
        assert_eq!(standby.interface.delayed.as_millis(), 3);
    }

    /// Tries a function with wrong arguments. Nothing may be sent to the controller.
    fn assert_invalid_argument(
        function: impl FnOnce(&mut IT8951<MockInterface, OriginTopLeft, Run>) -> Result<(), Error>,
    ) {
        let mut driver = driver_with_lutafsr(vec![]);
        driver.dev_info = Some(dev_info_with(b"", b""));
        driver.interface.commands.clear();

        assert_eq!(function(&mut driver), Err(Error::InvalidArgument));

        assert!(driver.interface.commands.is_empty());
    }

    const ADDRESS: u32 = 0x0012_4850;
    const AREA: AreaImgInfo = AreaImgInfo {
        area_x: 0,
        area_y: 0,
        area_w: 4,
        area_h: 1,
    };

    #[test]
    fn addresses_not_divisible_by_4_are_invalid() {
        let address = ADDRESS + 2;
        let settings = MemoryConverterSetting::default();

        assert_invalid_argument(|d| d.load_image(address, &settings, &[0; 2]));
        assert_invalid_argument(|d| d.load_image_area(address, &settings, &AREA, &[0; 2]));
        assert_invalid_argument(|d| d.memory_burst_read(address, &mut [0; 2]));
        assert_invalid_argument(|d| d.memory_burst_write(address, &mut [0; 2]));
        assert_invalid_argument(|d| d.display_area_buf(&AREA, WaveformMode::Init, address));
    }

    #[test]
    fn odd_or_empty_data_is_invalid() {
        let settings = MemoryConverterSetting::default();

        for length in [0, 3] {
            let mut data = vec![0; length];
            assert_invalid_argument(|d| d.load_image(ADDRESS, &settings, &data));
            assert_invalid_argument(|d| d.load_image_area(ADDRESS, &settings, &AREA, &data));
            assert_invalid_argument(|d| d.memory_burst_read(ADDRESS, &mut data));
            assert_invalid_argument(|d| d.memory_burst_write(ADDRESS, &mut data));
        }
    }

    #[test]
    fn areas_outside_of_the_display_are_invalid() {
        // The display has 1872x1404 pixels
        let too_wide = AreaImgInfo {
            area_x: 1869,
            ..AREA
        };
        let too_high = AreaImgInfo {
            area_y: 1404,
            ..AREA
        };

        for area in [&too_wide, &too_high] {
            assert_invalid_argument(|d| d.display_area(area, WaveformMode::Init));
            assert_invalid_argument(|d| d.display_area_buf(area, WaveformMode::Init, ADDRESS));
        }
    }

    #[test]
    fn the_length_of_a_burst_is_sent_in_words() {
        let mut driver = driver_with_lutafsr(vec![]);
        driver.interface.commands.clear();

        driver.memory_burst_read(ADDRESS, &mut [0; 6]).unwrap();
        driver.memory_burst_write(ADDRESS, &mut [0; 6]).unwrap();

        let arguments = vec![0x4850, 0x0012, 3, 0];
        let commands = &driver.interface.commands;
        assert!(commands.contains(&(command::IT8951_TCON_MEM_BST_RD_T, arguments.clone())));
        assert!(commands.contains(&(command::IT8951_TCON_MEM_BST_WR, arguments)));
    }

    /// A running driver for a panel with 1872x1404 pixels
    fn driver_with_origin<O: Origin>(
        origin: O,
        rotation: Rotation,
    ) -> IT8951<MockInterface, O, Run> {
        let config = Config {
            rotation,
            ..Default::default()
        };
        let mut driver =
            IT8951::new_with_origin(MockInterface::new(), config, origin).into_state::<Run>();
        driver.dev_info = Some(dev_info_with(b"", b""));
        driver
    }

    #[test]
    fn origin_top_right_mirrors_the_position_of_every_drawing() {
        let area = Rectangle::new(Point::new(100, 200), Size::new(1, 1));
        let color = Gray4::BLACK;
        let mut driver = driver_with_origin(origin::OriginTopRight, Rotation::Rotate0);

        driver.fill_solid(&area, color).unwrap();
        driver.fill_contiguous(&area, [color]).unwrap();
        driver.draw_iter([Pixel(area.top_left, color)]).unwrap();

        let loads = driver.interface.commands.iter();
        let positions: Vec<_> = loads
            .filter(|(command, _)| *command == command::IT8951_TCON_LD_IMG_AREA)
            .map(|(_, args)| (args[1], args[2]))
            .collect();
        // 1872 - 100 - 1
        assert_eq!(positions, [(1771, 200); 3]);
    }

    #[test]
    fn origin_top_right_refreshes_the_mirrored_area_of_the_panel() {
        use Rotation::*;
        let area = AreaImgInfo {
            area_x: 100,
            area_y: 200,
            area_w: 50,
            area_h: 75,
        };

        for rotation in [Rotate0, Rotate90, Rotate180, Rotate270] {
            let left = driver_with_origin(OriginTopLeft, rotation)
                .rotate_area_info(&area)
                .unwrap();
            let right = driver_with_origin(origin::OriginTopRight, rotation)
                .rotate_area_info(&area)
                .unwrap();

            assert_eq!(right.area_x, 1872 - left.area_x - left.area_w);
            assert_eq!(right.area_y, left.area_y);
            assert_eq!((right.area_w, right.area_h), (left.area_w, left.area_h));
        }
    }

    /// Loads a pixel to this address. Returns if the address was sent before.
    fn load_sends_address<O: Origin>(
        driver: &mut IT8951<MockInterface, O, Run>,
        address: u32,
    ) -> bool {
        driver.interface.commands.clear();
        driver
            .load_image_area(address, MemoryConverterSetting::default(), &AREA, &[0; 2])
            .unwrap();
        driver
            .interface
            .commands
            .iter()
            .any(|(command, _)| *command == command::IT8951_TCON_REG_WR)
    }

    #[test]
    fn the_load_address_is_only_sent_when_it_changes() {
        let mut driver = driver_with_origin(OriginTopLeft, Rotation::Rotate0);

        assert!(load_sends_address(&mut driver, ADDRESS));
        assert!(!load_sends_address(&mut driver, ADDRESS));
        assert!(load_sends_address(&mut driver, ADDRESS + 4));
        assert!(load_sends_address(&mut driver, ADDRESS));
    }

    #[test]
    fn the_load_address_is_sent_again_after_sleep() {
        let mut driver = driver_with_origin(OriginTopLeft, Rotation::Rotate0);
        load_sends_address(&mut driver, ADDRESS);

        let mut driver = driver.sleep().ok().unwrap().sys_run().ok().unwrap();

        assert!(load_sends_address(&mut driver, ADDRESS));
    }

    /// Puts the version texts into a device info, in the byte order of the SPI bus
    fn dev_info_with(firmware: &[u8], lut: &[u8]) -> DevInfo {
        let mut raw = [0; 40];
        raw[..8].copy_from_slice(&[0x07, 0x50, 0x05, 0x7C, 0x48, 0x50, 0x00, 0x12]);
        raw[8..8 + firmware.len()].copy_from_slice(firmware);
        raw[24..24 + lut.len()].copy_from_slice(lut);
        IT8951::<MockInterface, OriginTopLeft, Run>::parse_dev_info(raw)
    }

    /// The bytes were read from a Waveshare HAT (B)
    #[test]
    fn test_dev_info_of_measured_bytes() {
        let info = dev_info_with(b"v.0.1", b"8M14T");

        assert_eq!((info.panel_width, info.panel_height), (1872, 1404));
        assert_eq!(info.memory_address, 0x0012_4850);
        assert_eq!(info.firmware_version, "v.0.1");
        assert_eq!(info.lut_version, "M841T");
    }

    /// Starts the driver with a controller that sends these bytes as panel width, height and memory address
    fn init_with(size_and_address: [u8; 8]) -> Result<DevInfo, Error> {
        let mut mock = MockInterface::new();
        mock.dev_info[..8].copy_from_slice(&size_and_address);
        let driver = IT8951::new(mock, Config::default()).init_no_vcom()?;
        Ok(driver.get_dev_info())
    }

    #[test]
    fn init_accepts_the_measured_device_info() {
        let info = init_with([0x07, 0x50, 0x05, 0x7C, 0x48, 0x50, 0x00, 0x12]).unwrap();

        assert_eq!((info.panel_width, info.panel_height), (1872, 1404));
        assert_eq!(info.memory_address, 0x0012_4850);
    }

    #[test]
    fn init_fails_if_the_data_line_does_not_change() {
        assert_eq!(init_with([0x00; 8]).err(), Some(Error::InvalidDevInfo));
        assert_eq!(init_with([0xFF; 8]).err(), Some(Error::InvalidDevInfo));
    }

    /// The buffer for drawing has a fixed size, so larger panels must not get through
    #[test]
    fn init_fails_if_the_panel_is_larger_than_the_controller_supports() {
        let width_2052 = [0x08, 0x04, 0x05, 0x7C, 0x48, 0x50, 0x00, 0x12];
        let height_2052 = [0x07, 0x50, 0x08, 0x04, 0x48, 0x50, 0x00, 0x12];

        assert_eq!(init_with(width_2052).err(), Some(Error::InvalidDevInfo));
        assert_eq!(init_with(height_2052).err(), Some(Error::InvalidDevInfo));
    }

    /// As UTF-8, these 16 bytes would need 32 bytes
    #[test]
    fn version_texts_skip_bytes_that_are_not_ascii() {
        let info = dev_info_with(&[0xFF; 16], &[0xFF; 16]);

        assert_eq!(info.firmware_version, "");
        assert_eq!(info.lut_version, "");
    }

    #[test]
    fn init_fails_if_the_device_info_is_shifted_by_a_byte() {
        let shifted = [0x50, 0x05, 0x7C, 0x48, 0x50, 0x00, 0x12, 0x00];

        assert_eq!(init_with(shifted).err(), Some(Error::InvalidDevInfo));
    }

    #[test]
    fn init_fails_if_the_memory_address_is_not_divisible_by_4() {
        let unaligned = [0x07, 0x50, 0x05, 0x7C, 0x48, 0x52, 0x00, 0x12];

        assert_eq!(init_with(unaligned).err(), Some(Error::InvalidDevInfo));
    }

    #[test]
    #[allow(deprecated)]
    fn attach_checks_the_device_info_too() {
        let result =
            IT8951::<_, OriginTopLeft, Off>::attach(MockInterface::new(), Config::default());

        assert_eq!(result.err(), Some(Error::InvalidDevInfo));
    }

    #[test]
    fn test_firmware_version_in_the_same_byte_order_as_the_lut_version() {
        let info = dev_info_with(b"WS_v.0.1", b"8M14T");

        assert_eq!(info.firmware_version, "SWv_0.1.");
    }

    #[test]
    fn test_panel_power_status_reads_direction_then_level() {
        let mut interface = MockInterface::new();
        interface.reads = vec![0x00DE, 0x96B7];
        let mut driver = IT8951::new(interface, Config::default()).into_state::<Run>();

        assert_eq!(
            driver.get_panel_power_status().unwrap(),
            PanelPowerStatus::Good
        );
        assert_eq!(
            driver.interface.commands,
            [(0x10, vec![0x1E14]), (0x10, vec![0x1E16])]
        );
    }

    /// All values were measured on a Waveshare HAT (B)
    #[test]
    fn test_panel_power_status_of_measured_values() {
        for (level, expected) in [
            (0x8080, PanelPowerStatus::Off),
            (0x9E9F, PanelPowerStatus::Starting),
            (0x96B7, PanelPowerStatus::Good),
            (0x9EBF, PanelPowerStatus::Good),
            (0x9696, PanelPowerStatus::Fault),
            (0x9E9E, PanelPowerStatus::Fault),
        ] {
            let status = PanelPowerStatus::from_registers(0x00DE, level);
            assert_eq!(status, expected, "{level:04x}");
        }
    }

    #[test]
    fn test_panel_power_status_is_unknown_for_other_pin_setup() {
        let status = PanelPowerStatus::from_registers(0x00FF, 0x96B7);
        assert_eq!(status, PanelPowerStatus::Unknown);
    }

    #[test]
    fn test_rotate_area_info_rotate0() {
        let mock = MockInterface::new();
        let driver = IT8951::<_, origin::OriginTopLeft, Off>::new(mock, Config::default());
        let mut driver = driver.into_state::<Run>();
        driver.dev_info = Some(DevInfo {
            panel_width: 1872,
            panel_height: 1404,
            memory_address: 0x001236E0,
            firmware_version: String::try_from("test").unwrap(),
            lut_version: String::try_from("test").unwrap(),
        });

        let area = AreaImgInfo {
            area_x: 100,
            area_y: 200,
            area_w: 50,
            area_h: 75,
        };

        let rotated = driver.rotate_area_info(&area).unwrap();

        assert_eq!(rotated.area_x, 100);
        assert_eq!(rotated.area_y, 200);
        assert_eq!(rotated.area_w, 50);
        assert_eq!(rotated.area_h, 75);
    }

    #[test]
    fn test_rotate_area_info_rotate90() {
        let mock = MockInterface::new();
        let mut config = Config::default();
        config.rotation = Rotation::Rotate90;
        let driver = IT8951::<_, origin::OriginTopLeft, Off>::new(mock, config);
        let mut driver = driver.into_state::<Run>();
        driver.dev_info = Some(DevInfo {
            panel_width: 1872,
            panel_height: 1404,
            memory_address: 0x001236E0,
            firmware_version: String::try_from("test").unwrap(),
            lut_version: String::try_from("test").unwrap(),
        });

        let area = AreaImgInfo {
            area_x: 100,
            area_y: 200,
            area_w: 50,
            area_h: 75,
        };

        let rotated = driver.rotate_area_info(&area).unwrap();

        // Rotate90: (y, ph - w - x, h, w)
        assert_eq!(rotated.area_x, 200);
        assert_eq!(rotated.area_y, 1404 - 50 - 100);
        assert_eq!(rotated.area_w, 75);
        assert_eq!(rotated.area_h, 50);
    }

    #[test]
    fn test_rotate_area_info_rotate180() {
        let mock = MockInterface::new();
        let mut config = Config::default();
        config.rotation = Rotation::Rotate180;
        let driver = IT8951::<_, origin::OriginTopLeft, Off>::new(mock, config);
        let mut driver = driver.into_state::<Run>();
        driver.dev_info = Some(DevInfo {
            panel_width: 1872,
            panel_height: 1404,
            memory_address: 0x001236E0,
            firmware_version: String::try_from("test").unwrap(),
            lut_version: String::try_from("test").unwrap(),
        });

        let area = AreaImgInfo {
            area_x: 100,
            area_y: 200,
            area_w: 50,
            area_h: 75,
        };

        let rotated = driver.rotate_area_info(&area).unwrap();

        // Rotate180: (pw - w - x, ph - h - y, w, h)
        assert_eq!(rotated.area_x, 1872 - 50 - 100);
        assert_eq!(rotated.area_y, 1404 - 75 - 200);
        assert_eq!(rotated.area_w, 50);
        assert_eq!(rotated.area_h, 75);
    }

    #[test]
    fn test_rotate_area_info_rotate270() {
        let mock = MockInterface::new();
        let mut config = Config::default();
        config.rotation = Rotation::Rotate270;
        let driver = IT8951::<_, origin::OriginTopLeft, Off>::new(mock, config);
        let mut driver = driver.into_state::<Run>();
        driver.dev_info = Some(DevInfo {
            panel_width: 1872,
            panel_height: 1404,
            memory_address: 0x001236E0,
            firmware_version: String::try_from("test").unwrap(),
            lut_version: String::try_from("test").unwrap(),
        });

        let area = AreaImgInfo {
            area_x: 100,
            area_y: 200,
            area_w: 50,
            area_h: 75,
        };

        let rotated = driver.rotate_area_info(&area).unwrap();

        // Rotate270: (pw - h - y, x, h, w)
        assert_eq!(rotated.area_x, 1872 - 75 - 200);
        assert_eq!(rotated.area_y, 100);
        assert_eq!(rotated.area_w, 75);
        assert_eq!(rotated.area_h, 50);
    }

    #[test]
    fn test_load_image_area_no_transform_with_rotation() {
        // This test verifies that load_image_area does NOT apply coordinate transformation
        // even when rotation is enabled. The transformation should only happen in display_area.
        let mock = MockInterface::new();
        let mut config = Config::default();
        config.rotation = Rotation::Rotate180; // Enable rotation
        let driver = IT8951::<_, origin::OriginTopLeft, Off>::new(mock, config);
        let mut driver = driver.into_state::<Run>();
        driver.dev_info = Some(DevInfo {
            panel_width: 1872,
            panel_height: 1404,
            memory_address: 0x001236E0,
            firmware_version: String::try_from("test").unwrap(),
            lut_version: String::try_from("test").unwrap(),
        });

        let area = AreaImgInfo {
            area_x: 100,
            area_y: 200,
            area_w: 4,
            area_h: 1,
        };

        let data = [0x00, 0x00, 0x00, 0x00];

        let result =
            driver.load_image_area(0x001236E0, MemoryConverterSetting::default(), &area, &data);

        assert!(result.is_ok());

        // Verify that the command was sent with UNTRANSFORMED coordinates
        // Even though rotation is Rotate180, load_image_area should NOT transform
        // (The old buggy code would have transformed these to: x=1722, y=1129)
        let commands = &driver.interface.commands;
        assert!(
            commands.iter().any(|(cmd, args)| {
                *cmd == command::IT8951_TCON_LD_IMG_AREA &&
            args.len() >= 5 &&
            args[1] == 100 && // area_x unchanged (NOT 1722)
            args[2] == 200 && // area_y unchanged (NOT 1129)
            args[3] == 4 &&   // area_w unchanged
            args[4] == 1 // area_h unchanged
            }),
            "load_image_area should NOT transform coordinates even with rotation enabled"
        );
    }

    #[test]
    fn test_load_image_area_no_origin_transform() {
        // This test verifies that load_image_area does NOT apply TOrigin transformation
        // The old buggy code called TOrigin::transform in load_image_area, which would
        // flip coordinates for OriginTopRight, causing double transformation
        let mock = MockInterface::new();
        let driver = IT8951::<_, origin::OriginTopRight, Off>::new_with_origin(
            mock,
            Config::default(),
            origin::OriginTopRight {},
        );
        let mut driver = driver.into_state::<Run>();
        driver.dev_info = Some(DevInfo {
            panel_width: 1872,
            panel_height: 1404,
            memory_address: 0x001236E0,
            firmware_version: String::try_from("test").unwrap(),
            lut_version: String::try_from("test").unwrap(),
        });

        let area = AreaImgInfo {
            area_x: 100,
            area_y: 200,
            area_w: 50,
            area_h: 1,
        };

        let data = [0x00; 100];

        let result =
            driver.load_image_area(0x001236E0, MemoryConverterSetting::default(), &area, &data);

        assert!(result.is_ok());

        // Verify that coordinates were NOT transformed by TOrigin
        // With OriginTopRight, the old buggy code would have transformed:
        // area_x from 100 to (1872 - 50 - 100) = 1722
        let commands = &driver.interface.commands;
        assert!(
            commands.iter().any(|(cmd, args)| {
                *cmd == command::IT8951_TCON_LD_IMG_AREA
                    && args.len() >= 5
                    && args[1] == 100 // area_x unchanged (NOT 1722)
                    && args[2] == 200 // area_y unchanged
                    && args[3] == 50 // area_w unchanged
                    && args[4] == 1 // area_h unchanged
            }),
            "load_image_area should NOT apply TOrigin transformation"
        );
    }

    #[test]
    fn test_display_area_applies_rotation_once() {
        let mock = MockInterface::new();
        let mut config = Config::default();
        config.rotation = Rotation::Rotate180;
        let driver = IT8951::<_, origin::OriginTopLeft, Off>::new(mock, config);
        let mut driver = driver.into_state::<Run>();
        driver.dev_info = Some(DevInfo {
            panel_width: 1872,
            panel_height: 1404,
            memory_address: 0x001236E0,
            firmware_version: String::try_from("test").unwrap(),
            lut_version: String::try_from("test").unwrap(),
        });

        let area = AreaImgInfo {
            area_x: 100,
            area_y: 200,
            area_w: 50,
            area_h: 75,
        };

        let result = driver.display_area(&area, WaveformMode::GL16);
        assert!(result.is_ok());

        // Verify rotation was applied in display_area
        let commands = &driver.interface.commands;
        assert!(commands.iter().any(|(cmd, args)| {
            *cmd == command::USDEF_I80_CMD_DPY_AREA &&
            args.len() >= 5 &&
            args[0] == 1872 - 50 - 100 && // rotated x
            args[1] == 1404 - 75 - 200 && // rotated y
            args[2] == 50 &&              // w unchanged for 180
            args[3] == 75 // h unchanged for 180
        }));
    }

    #[test]
    fn test_bounds_checking_filters_out_of_bounds() {
        // Test that draw_iter properly filters out-of-bounds pixels
        let mock = MockInterface::new();
        let driver = IT8951::<_, origin::OriginTopLeft, Off>::new(mock, Config::default());
        let mut driver = driver.into_state::<Run>();
        driver.dev_info = Some(DevInfo {
            panel_width: 100,
            panel_height: 100,
            memory_address: 0x001236E0,
            firmware_version: String::try_from("test").unwrap(),
            lut_version: String::try_from("test").unwrap(),
        });

        let pixels = vec![
            Pixel(Point::new(50, 50), Gray4::WHITE),  // Valid
            Pixel(Point::new(-1, 50), Gray4::WHITE),  // Invalid: x < 0
            Pixel(Point::new(50, -1), Gray4::WHITE),  // Invalid: y < 0
            Pixel(Point::new(100, 50), Gray4::WHITE), // Invalid: x >= width
            Pixel(Point::new(50, 100), Gray4::WHITE), // Invalid: y >= height
            Pixel(Point::new(99, 99), Gray4::WHITE),  // Valid: edge case
        ];

        let result = driver.draw_iter(pixels);
        assert!(result.is_ok());

        // Count load_image_area calls - should only be 2 (for valid pixels)
        let load_commands = driver
            .interface
            .commands
            .iter()
            .filter(|(cmd, _)| *cmd == command::IT8951_TCON_LD_IMG_AREA)
            .count();

        assert_eq!(load_commands, 2, "Only 2 valid pixels should be drawn");
    }

    #[test]
    fn test_area_img_info_at_display_edges() {
        let mock = MockInterface::new();
        let driver = IT8951::<_, origin::OriginTopLeft, Off>::new(mock, Config::default());
        let mut driver = driver.into_state::<Run>();
        driver.dev_info = Some(DevInfo {
            panel_width: 1872,
            panel_height: 1404,
            memory_address: 0x001236E0,
            firmware_version: String::try_from("test").unwrap(),
            lut_version: String::try_from("test").unwrap(),
        });

        // Test area at top-left corner
        let area = AreaImgInfo {
            area_x: 0,
            area_y: 0,
            area_w: 10,
            area_h: 10,
        };
        assert!(driver.display_area(&area, WaveformMode::GL16).is_ok());

        // Test area at bottom-right corner
        let area = AreaImgInfo {
            area_x: 1862,
            area_y: 1394,
            area_w: 10,
            area_h: 10,
        };
        assert!(driver.display_area(&area, WaveformMode::GL16).is_ok());
    }

    // Drawing. A word holds 4 pixels in the order [P3 P2, P1 P0]. The first word starts at an x divisible by 4

    /// Colors 1, 2, 3 ...
    fn numbered_colors(count: u8) -> impl Iterator<Item = Gray4> {
        (1..=count).map(Gray4::new)
    }

    fn area(x: i32, y: i32, width: u32, height: u32) -> Rectangle {
        Rectangle::new(Point::new(x, y), Size::new(width, height))
    }

    #[test]
    fn fill_contiguous_sends_the_pixels_in_words() {
        let mut driver = driver_with_origin(OriginTopLeft, Rotation::Rotate0);

        driver
            .fill_contiguous(&area(1, 7, 4, 2), numbered_colors(8))
            .unwrap();

        assert_eq!(
            driver.interface.data,
            [[
                0x32, 0x10, 0x00, 0x04, // first row: 1 to 4
                0x76, 0x50, 0x00, 0x08, // second row: 5 to 8
            ]]
        );
    }

    #[test]
    fn fill_contiguous_mirrors_the_rows_with_origin_top_right() {
        let mut driver = driver_with_origin(origin::OriginTopRight, Rotation::Rotate0);

        driver
            .fill_contiguous(&area(1, 7, 4, 2), numbered_colors(8))
            .unwrap();

        assert_eq!(
            driver.interface.data,
            [[
                0x40, 0x00, 0x01, 0x23, // first row: 4 to 1
                0x80, 0x00, 0x05, 0x67, // second row: 8 to 5
            ]]
        );
    }

    #[test]
    fn drawing_needs_one_load_for_an_area_larger_than_the_buffer() {
        let mut driver = driver_with_origin(OriginTopLeft, Rotation::Rotate0);
        // 936 bytes per row, so only one row fits into the buffer
        let two_rows = area(0, 7, 1872, 2);

        driver
            .fill_contiguous(&two_rows, core::iter::repeat(Gray4::new(5)))
            .unwrap();
        driver.fill_solid(&two_rows, Gray4::new(9)).unwrap();

        let loads: Vec<_> = driver
            .interface
            .commands
            .iter()
            .filter(|(command, _)| *command == command::IT8951_TCON_LD_IMG_AREA)
            .map(|(_, args)| args[1..].to_vec())
            .collect();
        assert_eq!(loads, [[0, 7, 1872, 2], [0, 7, 1872, 2]]);
        assert_eq!(
            driver.interface.data,
            [
                vec![0x55; 936],
                vec![0x55; 936],
                vec![0x99; 1024],
                vec![0x99; 848],
            ]
        );
    }

    #[test]
    fn a_row_of_the_largest_panel_fits_into_the_buffer() {
        let largest_row = area(0, 0, MAX_PANEL_SIZE as u32, 1);

        assert_eq!(bytes_per_row(&largest_row), BUFFER_SIZE);
    }

    #[test]
    fn fill_contiguous_skips_the_colors_outside_of_the_display() {
        let mut driver = driver_with_origin(OriginTopLeft, Rotation::Rotate0);

        // Only the lower right 2 of the 3x2 pixels are visible: the colors 5 and 6
        driver
            .fill_contiguous(&area(-1, -1, 3, 2), numbered_colors(6))
            .unwrap();

        let (_, args) = &driver.interface.commands[driver.interface.commands.len() - 2];
        assert_eq!(args[1..], [0, 0, 2, 1]);
        assert_eq!(driver.interface.data, [[0x00, 0x65]]);
    }

    #[test]
    fn fill_contiguous_draws_only_full_rows_if_there_are_too_few_colors() {
        let mut driver = driver_with_origin(OriginTopLeft, Rotation::Rotate0);

        driver
            .fill_contiguous(&area(0, 0, 4, 3), numbered_colors(6))
            .unwrap();

        assert_eq!(driver.interface.data, [[0x43, 0x21]]);
        let (last_command, _) = driver.interface.commands.last().unwrap();
        assert_eq!(*last_command, command::IT8951_TCON_LD_IMG_END);
    }

    #[test]
    fn nothing_is_sent_for_an_area_outside_of_the_display() {
        let mut driver = driver_with_origin(OriginTopLeft, Rotation::Rotate0);
        let outside = area(-5, 0, 5, 1);

        driver
            .fill_contiguous(&outside, numbered_colors(5))
            .unwrap();
        driver.fill_solid(&outside, Gray4::BLACK).unwrap();

        assert!(driver.interface.commands.is_empty());
        assert!(driver.interface.data.is_empty());
    }
}
