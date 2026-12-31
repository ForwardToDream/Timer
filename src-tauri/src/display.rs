//! Pure Layer-0 primary-display geometry and HiDPI scaling utilities.
//!
//! Centralizes physical-to-logical coordinate conversion, monitor bounds
//! clamping, and window placement so every window in `windows.rs` shares one
//! resolution-adaptation source of truth without ad-hoc `scale_factor` patches.

/// Normalized logical geometry for the primary display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayMetrics {
    pub origin_x: f64,
    pub origin_y: f64,
    pub logical_w: f64,
    pub logical_h: f64,
    pub work_x: f64,
    pub work_y: f64,
    pub work_w: f64,
    pub work_h: f64,
    pub scale_factor: f64,
}

impl DisplayMetrics {
    /// Normalize raw physical monitor coordinates and OS scale factor into logical units.
    pub fn from_physical(
        phys_x: i32,
        phys_y: i32,
        phys_w: u32,
        phys_h: u32,
        scale_factor: f64,
    ) -> Self {
        let scale = normalize_scale(scale_factor);
        let origin_x = f64::from(phys_x) / scale;
        let origin_y = f64::from(phys_y) / scale;
        let logical_w = (f64::from(phys_w) / scale).max(1.0);
        let logical_h = (f64::from(phys_h) / scale).max(1.0);
        Self {
            origin_x,
            origin_y,
            logical_w,
            logical_h,
            work_x: origin_x,
            work_y: origin_y,
            work_w: logical_w,
            work_h: logical_h,
            scale_factor: scale,
        }
    }

    /// Apply OS work-area bounds (excluding taskbars, docks, and top menu bars).
    pub fn with_work_area(mut self, phys_x: i32, phys_y: i32, phys_w: u32, phys_h: u32) -> Self {
        let scale = self.scale_factor;
        let wx = f64::from(phys_x) / scale;
        let wy = f64::from(phys_y) / scale;
        let ww = f64::from(phys_w) / scale;
        let wh = f64::from(phys_h) / scale;
        if ww >= 100.0 && wh >= 100.0 {
            self.work_x = wx;
            self.work_y = wy;
            self.work_w = ww;
            self.work_h = wh;
        }
        self
    }

    /// Exact logical rectangle covering the primary display.
    pub fn fullscreen_rect(&self) -> (f64, f64, f64, f64) {
        (self.origin_x, self.origin_y, self.logical_w, self.logical_h)
    }

    /// Clamp a preferred window height to fit comfortably inside the primary display.
    pub fn fit_height(&self, preferred_h: f64, min_h: f64, vertical_margin: f64) -> f64 {
        preferred_h.min((self.logical_h - vertical_margin).max(min_h))
    }

    /// Anchor a window near the top-right corner of the primary display.
    pub fn top_right(&self, width: f64, margin_right: f64, offset_top: f64) -> (f64, f64) {
        (
            self.origin_x + (self.logical_w - width - margin_right).max(0.0),
            self.origin_y + offset_top,
        )
    }

    /// Anchor a window near the bottom-right corner of the primary display.
    pub fn bottom_right(
        &self,
        width: f64,
        height: f64,
        margin_right: f64,
        margin_bottom: f64,
    ) -> (f64, f64) {
        (
            self.origin_x + (self.logical_w - width - margin_right).max(0.0),
            self.origin_y + (self.logical_h - height - margin_bottom).max(0.0),
        )
    }

    /// Clamp an arbitrary logical `(x, y)` position so a `(width, height)` window
    /// stays fully inside the primary display with optional edge padding.
    pub fn clamp_pos(
        &self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        pad_x: f64,
        pad_y: f64,
    ) -> (f64, f64) {
        let min_x = self.origin_x + pad_x;
        let max_x = (self.origin_x + self.logical_w - width - pad_x).max(min_x);
        let min_y = self.origin_y + pad_y;
        let max_y = (self.origin_y + self.logical_h - height - pad_y).max(min_y);
        (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
    }

    /// Position a popover near an optional tray click anchor (physical or logical),
    /// staying strictly clear of the OS taskbar/menu bar work area.
    pub fn anchor_popover(
        &self,
        anchor: Option<(f64, f64, bool)>,
        width: f64,
        height: f64,
    ) -> ((f64, f64), bool) {
        let min_x = self.work_x + 4.0;
        let max_x = (self.work_x + self.work_w - width - 4.0).max(min_x);
        let min_y = self.work_y + 4.0;
        let max_y = (self.work_y + self.work_h - height - 4.0).max(min_y);

        match anchor {
            Some((ax, ay, is_physical)) => {
                let lx = if is_physical {
                    ax / self.scale_factor
                } else {
                    ax
                };
                let ly = if is_physical {
                    ay / self.scale_factor
                } else {
                    ay
                };
                let is_top = ly < self.origin_y + self.logical_h * 0.5;
                let raw_x = lx - width * 0.5;
                let raw_y = if is_top {
                    (ly + 4.0).max(min_y)
                } else {
                    (ly - height - 6.0).min(max_y)
                };
                ((raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y)), is_top)
            }
            None => {
                let x = (self.work_x + self.work_w - width - 6.0).clamp(min_x, max_x);
                let y = (self.work_y + 8.0).clamp(min_y, max_y);
                ((x, y), true)
            }
        }
    }
}

/// Sanitize OS scale factors so zero, negative, or non-finite values never cause NaN/Inf.
pub fn normalize_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Convert a physical window coordinate into rounded logical coordinates using a sanitized scale.
pub fn physical_to_logical_point(phys_x: i32, phys_y: i32, scale_factor: f64) -> (i32, i32) {
    let scale = normalize_scale(scale_factor);
    (
        (f64::from(phys_x) / scale).round() as i32,
        (f64::from(phys_y) / scale).round() as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_4k_hidpi_primary_display() {
        let d = DisplayMetrics::from_physical(0, 2160, 3840, 2160, 2.0);
        assert_eq!(d.fullscreen_rect(), (0.0, 1080.0, 1920.0, 1080.0));
        assert_eq!(d.fit_height(768.0, 520.0, 72.0), 768.0);
        assert_eq!(d.top_right(120.0, 20.0, 44.0), (1780.0, 1124.0));
        assert_eq!(d.bottom_right(196.0, 50.0, 24.0, 68.0), (1700.0, 2042.0));
    }

    #[test]
    fn fits_compact_720p_display_height_safely() {
        let d = DisplayMetrics::from_physical(0, 0, 1280, 720, 1.0);
        assert_eq!(d.fit_height(768.0, 520.0, 72.0), 648.0);
    }

    #[test]
    fn clamps_restored_pill_within_bounds() {
        let d = DisplayMetrics::from_physical(0, 0, 2560, 1440, 1.25);
        assert!((d.logical_w - 2048.0).abs() < 0.01);
        let (x, y) = d.clamp_pos(9999.0, -50.0, 196.0, 50.0, 8.0, 8.0);
        assert!((x - (2048.0 - 196.0 - 8.0)).abs() < 0.01);
        assert_eq!(y, 8.0);
    }

    #[test]
    fn anchors_tray_popover_for_physical_4k_bottom_taskbar() {
        // 4K 2x display (1920x1080 logical) with 48px Windows bottom taskbar (work_h = 1032)
        let d = DisplayMetrics::from_physical(0, 0, 3840, 2160, 2.0)
            .with_work_area(0, 0, 3840, 2064);
        let ((x, y), is_top) = d.anchor_popover(Some((3600.0, 2120.0, true)), 240.0, 306.0);
        assert!(!is_top);
        assert_eq!(x, 1920.0 - 240.0 - 4.0);
        // Must stay strictly above the 48px taskbar (y + 306 <= 1032 - 4)
        assert_eq!(y, 1032.0 - 306.0 - 4.0);
    }

    #[test]
    fn handles_invalid_scale_factors_gracefully() {
        assert_eq!(normalize_scale(0.0), 1.0);
        assert_eq!(normalize_scale(-2.0), 1.0);
        assert_eq!(normalize_scale(f64::NAN), 1.0);
        let d = DisplayMetrics::from_physical(0, 0, 1920, 1080, 0.0);
        assert_eq!(d.logical_w, 1920.0);
    }
}
