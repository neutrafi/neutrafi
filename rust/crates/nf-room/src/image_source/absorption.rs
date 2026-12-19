use super::RoomError;

/// Energy absorption coefficients for the six walls, in `[0, 1)`.
///
/// The names are axis-aligned: `x0`/`x1` are the walls at `x = 0` and
/// `x = length`, and so on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallAbsorption {
    /// Wall at x = 0.
    pub x0: f64,
    /// Wall at x = length.
    pub x1: f64,
    /// Wall at y = 0.
    pub y0: f64,
    /// Wall at y = width.
    pub y1: f64,
    /// Floor.
    pub z0: f64,
    /// Ceiling.
    pub z1: f64,
}

impl WallAbsorption {
    /// The same absorption on every wall.
    pub const fn uniform(alpha: f64) -> Self {
        Self {
            x0: alpha,
            x1: alpha,
            y0: alpha,
            y1: alpha,
            z0: alpha,
            z1: alpha,
        }
    }

    pub(crate) fn validate(self) -> Result<(), RoomError> {
        for (name, value) in [
            ("x0", self.x0),
            ("x1", self.x1),
            ("y0", self.y0),
            ("y1", self.y1),
            ("z0", self.z0),
            ("z1", self.z1),
        ] {
            if !value.is_finite() || !(0.0..0.999).contains(&value) {
                return Err(RoomError::InvalidAbsorption { name, value });
            }
        }
        Ok(())
    }

    pub(crate) fn average(self) -> f64 {
        (self.x0 + self.x1 + self.y0 + self.y1 + self.z0 + self.z1) / 6.0
    }
}
