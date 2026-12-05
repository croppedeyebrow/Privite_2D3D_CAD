//! Analytic extrude of one rectangle.
//!
//! The profile lies in the XY plane with its corner at the origin. Extrusion
//! travels along +Z. Lengths are millimetres. The solid is the three edge
//! lengths, not a mesh.

#![forbid(unsafe_code)]

use std::fmt;

/// Width and height of a rectangle in the XY plane, in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectangleProfile {
    pub width_mm: f64,
    pub height_mm: f64,
}

/// Axis-aligned box from the origin to `(width, height, distance)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// Box produced by extruding a [`RectangleProfile`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtrudedRectangle {
    width: f64,
    height: f64,
    distance: f64,
}

impl ExtrudedRectangle {
    /// Volume in cubic millimetres.
    #[must_use]
    pub fn volume_mm3(self) -> f64 {
        self.width * self.height * self.distance
    }

    /// Inclusive corner box. The minimum corner is the origin.
    #[must_use]
    pub fn bounding_box(self) -> BoundingBox {
        BoundingBox {
            min: [0.0, 0.0, 0.0],
            max: [self.width, self.height, self.distance],
        }
    }
}

/// Why an extrude did not produce a solid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelError {
    /// Width or height is not a positive finite length.
    InvalidProfile,
    /// Extrude distance is not a positive finite length.
    InvalidDistance,
}

impl fmt::Display for KernelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProfile => {
                write!(formatter, "profile width and height must be positive")
            }
            Self::InvalidDistance => write!(formatter, "extrude distance must be positive"),
        }
    }
}

impl std::error::Error for KernelError {}

/// Solid kernel. S0 has one operation: extrude a rectangle.
pub trait Kernel {
    /// Extrude `profile` by `distance_mm` along +Z.
    ///
    /// # Errors
    ///
    /// Returns [`KernelError::InvalidProfile`] or [`KernelError::InvalidDistance`]
    /// when a length is not finite and greater than zero.
    fn extrude(
        &self,
        profile: RectangleProfile,
        distance_mm: f64,
    ) -> Result<ExtrudedRectangle, KernelError>;
}

/// Pure-Rust kernel. It stores no document and builds no mesh.
#[derive(Clone, Copy, Debug, Default)]
pub struct PureKernel;

impl Kernel for PureKernel {
    fn extrude(
        &self,
        profile: RectangleProfile,
        distance_mm: f64,
    ) -> Result<ExtrudedRectangle, KernelError> {
        if !is_positive_length(profile.width_mm) || !is_positive_length(profile.height_mm) {
            return Err(KernelError::InvalidProfile);
        }
        if !is_positive_length(distance_mm) {
            return Err(KernelError::InvalidDistance);
        }
        Ok(ExtrudedRectangle {
            width: profile.width_mm,
            height: profile.height_mm,
            distance: distance_mm,
        })
    }
}

fn is_positive_length(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate(kernel: &dyn Kernel) -> ExtrudedRectangle {
        kernel
            .extrude(
                RectangleProfile {
                    width_mm: 100.0,
                    height_mm: 60.0,
                },
                10.0,
            )
            .unwrap()
    }

    #[test]
    fn extruded_plate_has_width_times_height_times_distance() {
        let solid = plate(&PureKernel);
        assert!((solid.volume_mm3() - 60_000.0).abs() < 1.0e-9);
        assert_eq!(
            solid.bounding_box(),
            BoundingBox {
                min: [0.0, 0.0, 0.0],
                max: [100.0, 60.0, 10.0],
            }
        );
    }

    #[test]
    fn zero_and_non_finite_lengths_are_rejected() {
        let kernel = PureKernel;
        let profile = RectangleProfile {
            width_mm: 2.0,
            height_mm: 3.0,
        };
        assert_eq!(
            kernel.extrude(profile, 0.0).unwrap_err(),
            KernelError::InvalidDistance
        );
        assert_eq!(
            kernel.extrude(profile, f64::NAN).unwrap_err(),
            KernelError::InvalidDistance
        );
        assert_eq!(
            kernel
                .extrude(
                    RectangleProfile {
                        width_mm: 0.0,
                        height_mm: 3.0,
                    },
                    4.0,
                )
                .unwrap_err(),
            KernelError::InvalidProfile
        );
        assert_eq!(
            kernel
                .extrude(
                    RectangleProfile {
                        width_mm: f64::INFINITY,
                        height_mm: 3.0,
                    },
                    4.0,
                )
                .unwrap_err(),
            KernelError::InvalidProfile
        );
    }
}
