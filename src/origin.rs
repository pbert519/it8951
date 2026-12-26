//! Trait to manage origin of the coordinate system

/// Origin for TopLeft corner
pub struct OriginTopLeft;
/// Origin for TopRight corner
pub struct OriginTopRight;

mod private {
    use core::ops::BitXor;
    use embedded_graphics_core::{prelude::Point, primitives::Rectangle};

    use crate::{AreaImgInfo, Rotation};

    pub trait Sealed {
        /// The x position of an area for the controller
        fn area_x(area: &AreaImgInfo, display_width: u16) -> u16;

        /// The rotation for the controller
        fn rotation(rotation: Rotation) -> Rotation;

        /// Determines the right position in a area image buffer for a given pixel
        fn bit_and_byte_pos(
            area: &Rectangle,
            point: Point,
            nibbles_per_row: usize,
            row: usize,
            start_row: usize,
        ) -> (usize, i32);
    }

    impl Sealed for super::OriginTopLeft {
        #[inline(always)]
        fn area_x(area: &AreaImgInfo, _: u16) -> u16 {
            area.area_x
        }

        #[inline(always)]
        fn rotation(rotation: Rotation) -> Rotation {
            rotation
        }

        #[inline(always)]
        fn bit_and_byte_pos(
            area: &Rectangle,
            point: Point,
            nibbles_per_row: usize,
            row: usize,
            start_row: usize,
        ) -> (usize, i32) {
            let u16_pos = ((point.x - (area.top_left.x / 4 * 4)) / 2) as usize
                + nibbles_per_row * (row - start_row);

            // swap last pixel to map little endian behavior
            let byte_pos = u16_pos.bitxor(0x00001);

            // little endian layout
            // [P3, P2 | P1, P0]
            let bit_pos = (point.x % 2) * 4;

            (byte_pos, bit_pos)
        }
    }

    impl Sealed for super::OriginTopRight {
        #[inline(always)]
        fn area_x(area: &AreaImgInfo, display_width: u16) -> u16 {
            display_width - area.area_x - area.area_w
        }

        #[inline(always)]
        fn rotation(rotation: Rotation) -> Rotation {
            // Seen in a mirror, a quarter turn goes in the other direction
            match rotation {
                Rotation::Rotate90 => Rotation::Rotate270,
                Rotation::Rotate270 => Rotation::Rotate90,
                other => other,
            }
        }

        #[inline(always)]
        fn bit_and_byte_pos(
            area: &Rectangle,
            point: Point,
            nibbles_per_row: usize,
            row: usize,
            start_row: usize,
        ) -> (usize, i32) {
            let u16_pos =
                nibbles_per_row - 1 - ((point.x - (area.top_left.x / 4 * 4)) / 2) as usize
                    + nibbles_per_row * (row - start_row);

            // swap last pixel to map little endian behavior
            let byte_pos = u16_pos.bitxor(0x00001);

            // little endian layout
            // [P3, P2 | P1, P0]
            let bit_pos = ((point.x + 1) % 2) * 4;

            (byte_pos, bit_pos)
        }
    }
}

/// Origin trait to transforrm AreaImgInfo before sending to controller
pub trait Origin: private::Sealed {}

impl Origin for OriginTopLeft {}
impl Origin for OriginTopRight {}
