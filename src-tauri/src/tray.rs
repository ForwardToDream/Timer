use crate::timer::{Phase, TimerSnapshot};
use std::f32::consts::TAU;
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, Wry,
};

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

pub struct TrayRuntime {
    pub tray: TrayIcon<Wry>,
    pub status_item: MenuItem<Wry>,
    pub toggle_pause_item: MenuItem<Wry>,
    pub skip_item: MenuItem<Wry>,
    pub reset_item: MenuItem<Wry>,
    pub last_icon_key: Option<TrayIconKey>,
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
        (255.0_f32, 159.0_f32, 10.0_f32) // Apple SF Amber
    } else {
        match phase {
            Phase::Working => (10.0, 132.0, 255.0),  // Apple SF Blue
            Phase::Breaking => (48.0, 209.0, 88.0), // Apple SF Green
        }
    };

    for y in 0..size {
        let dy = y as f32 + 0.5 - center;
        for x in 0..size {
            let dx = x as f32 + 0.5 - center;
            let dist = dx.hypot(dy);

            // Dark translucent circular pill backdrop for guaranteed contrast
            let bg_alpha = (1.0 - smoothstep(bg_radius - 0.9, bg_radius + 0.9, dist)) * 0.90;
            if bg_alpha <= 0.001 {
                continue;
            }
            blend_pixel(&mut buf, x as i32, y as i32, 24.0, 26.0, 32.0, bg_alpha);

            // Outer ring track & active countdown arc
            let ring_dist = (dist - ring_radius).abs();
            let ring_cov = 1.0 - smoothstep(ring_half_w - 0.75, ring_half_w + 0.75, ring_dist);
            if ring_cov > 0.001 {
                // Subtle track
                blend_pixel(&mut buf, x as i32, y as i32, 255.0, 255.0, 255.0, 0.20 * ring_cov);

                if ratio > 0.001 {
                    let mut ang = dx.atan2(-dy);
                    if ang < 0.0 {
                        ang += TAU;
                    }
                    let mut arc_cov = if ang <= active_angle {
                        ring_cov
                    } else {
                        0.0
                    };
                    // Rounded end caps at 12 o'clock and active_angle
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
        let total_w = digits.len() as f32 * glyph_w + (digits.len().saturating_sub(1)) as f32 * gap;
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

pub fn format_mm_ss(secs: u32) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

pub fn init_tray(app: &AppHandle, initial: &TimerSnapshot) -> Result<(), String> {
    let status_item = MenuItem::with_id(app, "status", "工作中 · 30:00", false, None::<&str>)
        .map_err(|e| format!("create status menu item: {e}"))?;
    let sep1 = PredefinedMenuItem::separator(app)
        .map_err(|e| format!("create separator: {e}"))?;
    let toggle_pause_item =
        MenuItem::with_id(app, "toggle_pause", "暂停计时", true, None::<&str>)
            .map_err(|e| format!("create pause menu item: {e}"))?;
    let break_now_item =
        MenuItem::with_id(app, "break_now", "立即开始休息", true, None::<&str>)
            .map_err(|e| format!("create break_now menu item: {e}"))?;
    let skip_item = MenuItem::with_id(app, "skip_phase", "跳过当前阶段", true, None::<&str>)
        .map_err(|e| format!("create skip menu item: {e}"))?;
    let reset_item = MenuItem::with_id(app, "reset_cycle", "重置工作周期", true, None::<&str>)
        .map_err(|e| format!("create reset menu item: {e}"))?;
    let sep2 = PredefinedMenuItem::separator(app)
        .map_err(|e| format!("create separator 2: {e}"))?;
    let settings_item = MenuItem::with_id(app, "settings", "偏好设置…", true, None::<&str>)
        .map_err(|e| format!("create settings menu item: {e}"))?;
    let quit_item = MenuItem::with_id(app, "quit", "退出 RestPulse", true, None::<&str>)
        .map_err(|e| format!("create quit menu item: {e}"))?;

    let menu = Menu::with_items(
        app,
        &[
            &status_item,
            &sep1,
            &toggle_pause_item,
            &break_now_item,
            &skip_item,
            &reset_item,
            &sep2,
            &settings_item,
            &quit_item,
        ],
    )
    .map_err(|e| format!("build tray menu: {e}"))?;

    let (rgba, w, h) = render_tray_icon(
        initial.remaining_secs,
        initial.total_secs,
        initial.phase,
        initial.paused,
    );
    let tray_image = Image::new_owned(rgba, w, h);

    let tray = TrayIconBuilder::with_id("restpulse-tray")
        .icon(tray_image)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("RestPulse")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "toggle_pause" => {
                let _ = crate::handle_toggle_pause(app);
            }
            "break_now" => {
                crate::handle_start_break_now(app);
            }
            "skip_phase" => {
                let _ = crate::handle_skip_phase(app, false);
            }
            "reset_cycle" => {
                let _ = crate::handle_reset_cycle(app);
            }
            "settings" => {
                crate::windows::open_settings_window(app);
            }
            "quit" => {
                crate::request_quit(app);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            }
            | TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } => {
                crate::windows::open_settings_window(tray.app_handle());
            }
            _ => {}
        })
        .build(app)
        .map_err(|e| format!("build tray icon: {e}"))?;

    let runtime = TrayRuntime {
        tray,
        status_item,
        toggle_pause_item,
        skip_item,
        reset_item,
        last_icon_key: None,
    };

    {
        let state = app.state::<crate::AppState>();
        let mut guard = state.tray.lock().unwrap_or_else(|p| p.into_inner());
        *guard = Some(runtime);
    }

    sync_tray(app, initial);
    Ok(())
}

pub fn sync_tray(app: &AppHandle, snap: &TimerSnapshot) {
    let state = app.state::<crate::AppState>();
    let mut guard = state.tray.lock().unwrap_or_else(|p| p.into_inner());
    let Some(rt) = guard.as_mut() else {
        return;
    };

    let mm_ss = format_mm_ss(snap.remaining_secs);
    let status_text = if snap.paused {
        format!("已暂停 · {mm_ss}")
    } else {
        match snap.phase {
            Phase::Working => format!("工作中 · {mm_ss}"),
            Phase::Breaking => format!("休息中 · {mm_ss}"),
        }
    };

    let _ = rt.status_item.set_text(&status_text);
    let _ = rt
        .toggle_pause_item
        .set_text(if snap.paused { "继续计时" } else { "暂停计时" });

    let strict_locked = snap.phase == Phase::Breaking && snap.strict_mode;
    let _ = rt.toggle_pause_item.set_enabled(!strict_locked);
    let _ = rt.skip_item.set_enabled(!strict_locked);
    let _ = rt.reset_item.set_enabled(!strict_locked);

    let _ = rt.tray.set_tooltip(Some(&format!("RestPulse · {status_text}")));

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let short_label = if snap.paused {
            format!("停 {mm_ss}")
        } else {
            match snap.phase {
                Phase::Working => mm_ss.clone(),
                Phase::Breaking => format!("休 {mm_ss}"),
            }
        };
        let _ = rt.tray.set_title(Some(&short_label));
    }

    let key = TrayIconKey::from_snapshot(snap);
    if rt.last_icon_key != Some(key) {
        let (rgba, w, h) = render_tray_icon(
            snap.remaining_secs,
            snap.total_secs,
            snap.phase,
            snap.paused,
        );
        let _ = rt.tray.set_icon(Some(Image::new_owned(rgba, w, h)));
        rt.last_icon_key = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
