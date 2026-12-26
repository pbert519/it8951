//! Registers of the IT8951, sorted by address.
//!
//! The controller has 32-bit registers, but the host reads and writes 16 bits at a time. The lower half is at the
//! address itself, the upper half at the address + 2.
//!
//! The names are from ITE's programming guide, unless noted otherwise.

// Registers which the driver does not use yet are kept for reference.
#![allow(dead_code)]

// ---- System (0x0000) ----------------------------------------------------------------------------

/// "Packed mode": 1 = the arguments of a command are sent directly after it, 0 = they are written to registers first
pub const I80CPCR: u16 = 0x0004;

/// Driver strength of the panel. Not described by ITE, the address and value are from Waveshare's code.
/// Not related to the command 0x0038, which switches the panel power.
pub const DRIVER_STRENGTH: u16 = 0x0038;

// ---- Memory converter (0x0200) ------------------------------------------------------------------

/// Settings for loading an image: byte order, bits per pixel and rotation
pub const MCSR: u16 = 0x0200;

/// Memory address to which the next image is loaded (32 bits)
pub const LISAR: u16 = 0x0208;

// ---- Display engine (0x1000) --------------------------------------------------------------------
// A LUT engine updates one area of the panel. LUT0 is the first of them.

/// LUT0: width and height of the area
pub const LUT0EWHR: u16 = 0x1000;
/// LUT0: position of the area
pub const LUT0XYR: u16 = 0x1040;
/// LUT0: memory address
pub const LUT0BADDR: u16 = 0x1080;
/// LUT0: waveform mode and frame number
pub const LUT0MFN: u16 = 0x10C0;
/// LUT0 and LUT1: active or not
pub const LUT01AF: u16 = 0x1114;

/// Settings of an update, part 0
pub const UP0SR: u16 = 0x1134;
/// Settings of an update, part 1. Bit 18 (bit 2 of the upper half) = 1 bit per pixel
pub const UP1SR: u16 = 0x1138;
/// LUT0: values for alpha blending and filling a rectangle
pub const LUT0ABFRV: u16 = 0x113C;
/// Memory address of the update buffer
pub const UPBBADDR: u16 = 0x117C;
/// LUT0: position within the image buffer
pub const LUT0IMXY: u16 = 0x1180;

/// Busy LUT engines, one bit each. 0 = no refresh is running
pub const LUTAFSR: u16 = 0x1224;

/// Grey levels for 1 bit per pixel. High byte: for 0 (background), low byte: for 1 (foreground)
pub const BGVR: u16 = 0x1250;

// ---- GPIO (0x1E00) ------------------------------------------------------------------------------
// The datasheet only names this block. The names and meanings are ours, measured on a Waveshare HAT (B), see
// docs/hardware-findings.md. The pins GPIO8 to GPIO15, one bit each, are connected to the power chip of the panel.

/// GPIO8 to GPIO15: direction in the low byte, 1 = output
pub const GPIO8_15_DIRECTION: u16 = 0x1E14;
/// GPIO8 to GPIO15: level at the pins in the low byte, output of the controller in the high byte
pub const GPIO8_15_LEVEL: u16 = 0x1E16;
