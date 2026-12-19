use super::RoomError;

/// A point or vector in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec3 {
    /// x (length axis).
    pub x: f64,
    /// y (width axis).
    pub y: f64,
    /// z (height axis).
    pub z: f64,
}

impl Vec3 {
    /// Construct a point.
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    /// Euclidean distance to another point.
    pub fn distance(self, other: Self) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// Shoe-box dimensions in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoeboxDimensions {
    /// Length (x axis) in metres.
    pub length: f64,
    /// Width (y axis) in metres.
    pub width: f64,
    /// Height (z axis) in metres.
    pub height: f64,
}

impl ShoeboxDimensions {
    /// Construct dimensions.
    pub const fn new(length: f64, width: f64, height: f64) -> Self {
        Self {
            length,
            width,
            height,
        }
    }

    /// Room volume in m³.
    pub fn volume(self) -> f64 {
        self.length * self.width * self.height
    }

    /// Total interior surface area in m².
    pub fn surface_area(self) -> f64 {
        2.0 * (self.length * self.width + self.length * self.height + self.width * self.height)
    }

    pub(crate) fn validate(self) -> Result<(), RoomError> {
        for (name, value) in [
            ("length", self.length),
            ("width", self.width),
            ("height", self.height),
        ] {
            if !(0.1..=100.0).contains(&value) {
                return Err(RoomError::InvalidDimension { name, value });
            }
        }
        Ok(())
    }
}
