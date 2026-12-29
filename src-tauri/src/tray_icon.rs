use crate::timer::{Phase, TimerSnapshot};
use std::f32::consts::TAU;

const ICON_SIZE: u32 = 64;

/// Minimal geometric 5x7 bitmap font for digits 0..=9.
const DIGITS_5X7: [[u8; 7]; 10] = [
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110], // 0
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110], // 1
    [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111], // 2
    [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110], // 3
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010], // 4
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110], // 5
    [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110], // 6
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000], // 7
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110], // 8
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110], // 9
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayIconKey {
    phase: Phase,
    paused: bool,
    display_num: u32,
    is_seconds: bool,
    ring_step: u8,
}

impl TrayIconKey {
    pub fn from_snapshot(snap: &TimerSnapshot) -> Self {
        let is_seconds = snap.remaining_secs < 60;
        let display_num = if is_seconds {
            snap.remaining_secs
        } else {
            (snap.remaining_secs / 60).min(999)
        };
        let total = snap.total_secs.max(1) as f32;
        let ratio = (snap.remaining_secs as f32 / total).clamp(0.0, 1.0);
        let ring_step = (ratio * 36.0).round() as u8;
        Self {
            phase: snap.phase,
            paused: snap.paused,
            display_num,
            is_seconds,
            ring_step,
        }
    }
}

pub fn format_mm_ss(secs: u32) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = clamp01((x - edge0) / (edge1 - edge0));
    t * t * (3.0 - 2.0 * t)
}

fn blend_pixel(buf: &mut [u8], x: i32, y: i32, r: f32, g: f32, b: f32, a: f32) {
    if x < 0 || y < 0 || x >= ICON_SIZE as i32 || y >= ICON_SIZE as i32 || a <= 0.001 {
        return;
    }
    let idx = ((y as u32 * ICON_SIZE + x as u32) * 4) as usize;
    let src_a = clamp01(a);
    let dst_r = buf[idx] as f32;
    let dst_g = buf[idx + 1] as f32;
    let dst_b = buf[idx + 2] as f32;
    let dst_a = buf[idx + 3] as f32 / 255.0;

    let out_a = src_a + dst_a * (1.0 - src_a);
    if out_a <= 0.0001 {
        return;
    }
    let out_r = (r * src_a + dst_r * dst_a * (1.0 - src_a)) / out_a;
    let out_g = (g * src_a + dst_g * dst_a * (1.0 - src_a)) / out_a;
    let out_b = (b * src_a + dst_b * dst_a * (1.0 - src_a)) / out_a;

    buf[idx] = out_r.round().clamp(0.0, 255.0) as u8;
    buf[idx + 1] = out_g.round().clamp(0.0, 255.0) as u8;
    buf[idx + 2] = out_b.round().clamp(0.0, 255.0) as u8;
    buf[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn draw_filled_rounded_rect(
    buf: &mut [u8],
    x0: f32,
    y0: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: (f32, f32, f32, f32),
) {
    let min_x = (x0 - 1.5).floor() as i32;
    let max_x = (x0 + w + 1.5).ceil() as i32;
    let min_y = (y0 - 1.5).floor() as i32;
    let max_y = (y0 + h + 1.5).ceil() as i32;
    let cx = x0 + w * 0.5;
    let cy = y0 + h * 0.5;
    let hx = (w * 0.5 - radius).max(0.0);
    let hy = (h * 0.5 - radius).max(0.0);

    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let dx = (px as f32 + 0.5 - cx).abs() - hx;
            let dy = (py as f32 + 0.5 - cy).abs() - hy;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            let cov = 1.0 - smoothstep(-0.7, 0.7, dist);
            if cov > 0.001 {
                blend_pixel(buf, px, py, color.0, color.1, color.2, color.3 * cov);
            }
        }
    }
}

fn draw_digit(
    buf: &mut [u8],
    digit: usize,
    ox: f32,
    oy: f32,
    scale: f32,
    color: (f32, f32, f32),
) {
    let glyph = DIGITS_5X7[digit.min(9)];
    let pad = scale * 0.06;
    let cell = scale - pad;
    let r = (cell * 0.25).max(0.5);
    for (row_idx, row_bits) in glyph.iter().enumerate() {
        for col_idx in 0..5 {
            if (row_bits >> (4 - col_idx)) & 1 == 1 {
                let x = ox + col_idx as f32 * scale + pad * 0.5;
                let y = oy + row_idx as f32 * scale + pad * 0.5;
                draw_filled_rounded_rect(buf, x, y, cell, cell, r, (color.0, color.1, color.2, 0.98));
            }
        }
    }
}

/// Render a crisp 64x64 RGBA countdown ring + centered number (or pause bars) for the OS tray.
pub fn render_tray_icon(
    remaining_secs: u32,
    total_secs: u32,
    phase: Phase,
    paused: bool,
) -> (Vec<u8>, u32, u32) {
    let size = ICON_SIZE;
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let center = size as f32 * 0.5;

    let bg_radius = 30.2_f32;
    let ring_radius = 26.8_f32;
    let ring_half_w = 2.65_f32;

    let ratio = (remaining_secs as f32 / total_secs.max(1) as f32).clamp(0.0, 1.0);
    let active_angle = ratio * TAU;

    let accent = if paused {
        (255.0_f32, 159.0_f32, 10.0_f32)
    } else {
        match phase {
            Phase::Working => (10.0, 132.0, 255.0),
            Phase::Breaking => (48.0, 209.0, 88.0),
        }
    };

    for y in 0..size {
        let dy = y as f32 + 0.5 - center;
        for x in 0..size {
            let dx = x as f32 + 0.5 - center;
            let dist = dx.hypot(dy);

            let bg_alpha = (1.0 - smoothstep(bg_radius - 0.9, bg_radius + 0.9, dist)) * 0.90;
            if bg_alpha <= 0.001 {
                continue;
            }
            blend_pixel(&mut buf, x as i32, y as i32, 24.0, 26.0, 32.0, bg_alpha);

            let ring_dist = (dist - ring_radius).abs();
            let ring_cov = 1.0 - smoothstep(ring_half_w - 0.75, ring_half_w + 0.75, ring_dist);
            if ring_cov > 0.001 {
                blend_pixel(&mut buf, x as i32, y as i32, 255.0, 255.0, 255.0, 0.20 * ring_cov);

                if ratio > 0.001 {
                    let mut ang = dx.atan2(-dy);
                    if ang < 0.0 {
                        ang += TAU;
                    }
                    let mut arc_cov = if ang <= active_angle { ring_cov } else { 0.0 };
                    if ratio < 0.999 {
                        for cap_ang in [0.0_f32, active_angle] {
                            let cx = ring_radius * cap_ang.sin();
                            let cy = -ring_radius * cap_ang.cos();
                            let cd = (dx - cx).hypot(dy - cy);
                            let cap = 1.0 - smoothstep(ring_half_w - 0.75, ring_half_w + 0.75, cd);
                            if cap > arc_cov {
                                arc_cov = cap;
                            }
                        }
                    }
                    if arc_cov > 0.001 {
                        blend_pixel(
                            &mut buf,
                            x as i32,
                            y as i32,
                            accent.0,
                            accent.1,
                            accent.2,
                            0.98 * arc_cov,
                        );
                    }
                }
            }
        }
    }

    if paused {
        let bar_w = 5.5_f32;
        let bar_h = 20.0_f32;
        let gap = 5.5_f32;
        let top = center - bar_h * 0.5;
        let left_x = center - gap * 0.5 - bar_w;
        let right_x = center + gap * 0.5;
        draw_filled_rounded_rect(
            &mut buf,
            left_x,
            top,
            bar_w,
            bar_h,
            2.2,
            (255.0, 200.0, 90.0, 0.98),
        );
        draw_filled_rounded_rect(
            &mut buf,
            right_x,
            top,
            bar_w,
            bar_h,
            2.2,
            (255.0, 200.0, 90.0, 0.98),
        );
    } else {
        let is_seconds = remaining_secs < 60;
        let text = if is_seconds {
            format!("{:02}", remaining_secs)
        } else {
            format!("{}", (remaining_secs / 60).min(999))
        };
        let digits: Vec<usize> = text
            .chars()
            .filter_map(|c| c.to_digit(10).map(|d| d as usize))
            .collect();

        let (scale, gap) = match digits.len() {
            1 => (4.0_f32, 0.0_f32),
            2 => (3.5_f32, 2.5_f32),
            _ => (2.6_f32, 1.8_f32),
        };
        let glyph_w = 5.0 * scale;
        let glyph_h = 7.0 * scale;
        let total_w =
            digits.len() as f32 * glyph_w + (digits.len().saturating_sub(1)) as f32 * gap;
        let start_x = center - total_w * 0.5;
        let start_y = center - glyph_h * 0.5;

        let text_color = if is_seconds {
            match phase {
                Phase::Working => (130.0, 225.0, 255.0),
                Phase::Breaking => (140.0, 245.0, 175.0),
            }
        } else {
            (255.0, 255.0, 255.0)
        };

        for (i, d) in digits.iter().enumerate() {
            let ox = start_x + i as f32 * (glyph_w + gap);
            draw_digit(&mut buf, *d, ox, start_y, scale, text_color);
        }
    }

    (buf, size, size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::timer::TimerEngine;

    #[test]
    fn render_tray_icon_dimensions_and_alpha() {
        let cases = [
            (1800, 1800, Phase::Working, false),
            (60, 1800, Phase::Working, false),
            (7200, 7200, Phase::Working, false),
            (45, 600, Phase::Breaking, false),
            (0, 600, Phase::Breaking, false),
            (900, 1800, Phase::Working, true),
        ];

        for (rem, total, phase, paused) in cases {
            let (rgba, w, h) = render_tray_icon(rem, total, phase, paused);
            assert_eq!(w, 64);
            assert_eq!(h, 64);
            assert_eq!(rgba.len(), 64 * 64 * 4);
            let non_zero_alpha = rgba.iter().skip(3).step_by(4).filter(|&&a| a > 0).count();
            assert!(non_zero_alpha > 1000, "expected visible icon for {rem}/{total}");
        }
    }

    #[test]
    fn tray_icon_key_and_mm_ss_formatting() {
        assert_eq!(format_mm_ss(0), "00:00");
        assert_eq!(format_mm_ss(65), "01:05");
        assert_eq!(format_mm_ss(1800), "30:00");

        let engine = TimerEngine::new(AppConfig::default());
        let k1 = TrayIconKey::from_snapshot(&engine.snapshot(false));
        let k2 = TrayIconKey::from_snapshot(&engine.snapshot(false));
        assert_eq!(k1, k2);
    }
}
