//! Trait to manage origin of the coordinate system

/// Origin for TopLeft corner
pub struct OriginTopLeft;
/// Origin for TopRight corner
pub struct OriginTopRight;

mod private {
    use embedded_graphics_core::primitives::Rectangle;

    use crate::{AreaImgInfo, Rotation};

    pub trait Sealed {
        /// The x position of an area for the controller
        fn area_x(area: &AreaImgInfo, display_width: u16) -> u16;

        /// The rotation for the controller
        fn rotation(rotation: Rotation) -> Rotation;

        /// Byte and shift of the pixel at `x` in the data of one row of `area`
        fn position_in_row(area: &Rectangle, x: i32, bytes_per_row: usize) -> (usize, u32);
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
        fn position_in_row(area: &Rectangle, x: i32, _: usize) -> (usize, u32) {
            let pixel = (x - area.top_left.x / 4 * 4) as usize;
            // little endian layout: [P3, P2 | P1, P0]
            ((pixel / 2) ^ 1, (pixel as u32 % 2) * 4)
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
        fn position_in_row(area: &Rectangle, x: i32, bytes_per_row: usize) -> (usize, u32) {
            let pixel = (x - area.top_left.x / 4 * 4) as usize;
            // The row is mirrored: the first pixel comes last
            let pixel = 2 * bytes_per_row - 1 - pixel;
            // little endian layout: [P3, P2 | P1, P0]
            ((pixel / 2) ^ 1, (pixel as u32 % 2) * 4)
        }
    }
}

/// Origin trait to transforrm AreaImgInfo before sending to controller
pub trait Origin: private::Sealed {}

impl Origin for OriginTopLeft {}
impl Origin for OriginTopRight {}
