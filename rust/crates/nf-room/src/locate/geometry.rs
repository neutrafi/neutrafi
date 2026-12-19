/// Floor-plan geometry of the stereo pair for locating, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairGeometry {
    /// Left speaker on the floor plan (x, y).
    pub left: [f64; 2],
    /// Right speaker on the floor plan (x, y).
    pub right: [f64; 2],
    /// Height of the speakers' acoustic centres above the floor.
    pub speaker_height_m: f64,
    /// Assumed mic height: ear height at the seat.
    pub ear_height_m: f64,
    /// Any point on the listener's side of the speaker line.
    pub listener_side: [f64; 2],
}

/// A mic position solved from two ranges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fix {
    /// Floor-plan x in metres.
    pub x: f64,
    /// Floor-plan y in metres.
    pub y: f64,
    /// How far the two ranges miss a common point, in metres (0 when they meet).
    pub residual_m: f64,
}

/// Largest range mismatch [`solve_two_ranges`] accepts, in metres.
pub const MAX_RANGE_RESIDUAL_M: f64 = 0.25;

/// Solve the mic position from its distances to the left and right speakers.
///
/// Returns `None` for negative or non-finite ranges, speakers closer than
/// 5 cm, or ranges that miss each other by more than
/// [`MAX_RANGE_RESIDUAL_M`]. A smaller miss puts the fix on the speaker line.
pub fn solve_two_ranges(geometry: &PairGeometry, left_m: f64, right_m: f64) -> Option<Fix> {
    if !left_m.is_finite() || !right_m.is_finite() || left_m < 0.0 || right_m < 0.0 {
        return None;
    }
    let [lx, ly] = geometry.left;
    let [rx, ry] = geometry.right;
    let spacing = (rx - lx).hypot(ry - ly);
    if !spacing.is_finite() || spacing < 0.05 {
        return None;
    }
    let (ux, uy) = ((rx - lx) / spacing, (ry - ly) / spacing);
    let dz = geometry.speaker_height_m - geometry.ear_height_m;
    let horizontal = |range: f64| (range * range - dz * dz).max(0.0).sqrt();
    let (rho_l, rho_r) = (horizontal(left_m), horizontal(right_m));
    let along = (rho_l * rho_l - rho_r * rho_r + spacing * spacing) / (2.0 * spacing);
    let h_squared = rho_l * rho_l - along * along;
    let (h, residual_m) = if h_squared >= 0.0 {
        (h_squared.sqrt(), 0.0)
    } else {
        let gap = (spacing - rho_l - rho_r)
            .max((rho_l - rho_r).abs() - spacing)
            .max(0.0);
        (0.0, gap)
    };
    if residual_m > MAX_RANGE_RESIDUAL_M {
        return None;
    }
    let (nx, ny) = (-uy, ux);
    let [sx, sy] = geometry.listener_side;
    let sign = if (sx - lx) * nx + (sy - ly) * ny >= 0.0 {
        1.0
    } else {
        -1.0
    };
    Some(Fix {
        x: lx + along * ux + sign * h * nx,
        y: ly + along * uy + sign * h * ny,
        residual_m,
    })
}
