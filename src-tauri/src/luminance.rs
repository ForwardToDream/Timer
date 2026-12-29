//! Lightweight, privacy-first screen ambient luminance sampler.
//!
//! Computes a single scalar perceived relative luminance (`0.0` = pitch dark,
//! `1.0` = peak white) immediately before the break overlay opens so RestPulse
//! can match initial luminance and prevent cross-theme pupil shock (e.g. a dark
//! IDE on a light OS, or a bright white PDF on a dark OS).
//!
//! Pixels are never persisted to disk (except a momentary macOS `screencapture`
//! file when Screen Recording is already granted, deleted immediately) and are
//! discarded right after summarizing the single scalar.

/// Region of the screen to sample for ambient luminance and tint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleRegion {
    /// Whole display (used for fullscreen break overlay and centered settings).
    FullScreen,
    /// Top-right neighborhood behind ambient corner orb (x: 76%..98%, y: 3%..24%).
    TopRight,
    /// Bottom-right neighborhood behind paused-break pill (x: 76%..98%, y: 76%..97%).
    BottomRight,
}

impl SampleRegion {
    fn bounds(self) -> (f32, f32, f32, f32) {
        match self {
            Self::FullScreen => (0.0, 1.0, 0.0, 1.0),
            Self::TopRight => (0.76, 0.98, 0.03, 0.24),
            Self::BottomRight => (0.76, 0.98, 0.76, 0.97),
        }
    }
}

/// Summarized ambient screen reading: perceived luminance plus muted mean RGB tint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AmbientSample {
    pub luminance: f32,
    pub rgb: [u8; 3],
}

/// Compute perceived Rec.709 relative luminance summary in `[0.0, 1.0]`
/// using a robust blend of 70% median + 30% mean, plus average RGB tint.
pub fn summarize_ambient(samples: &[(u8, u8, u8)]) -> Option<AmbientSample> {
    if samples.is_empty() {
        return None;
    }

    let mut lums: Vec<f32> = Vec::with_capacity(samples.len());
    let mut r_sum: u64 = 0;
    let mut g_sum: u64 = 0;
    let mut b_sum: u64 = 0;

    for &(r, g, b) in samples {
        r_sum += r as u64;
        g_sum += g as u64;
        b_sum += b as u64;
        lums.push((0.2126 * (r as f32) + 0.7152 * (g as f32) + 0.0722 * (b as f32)) / 255.0);
    }

    let n = samples.len() as u64;
    let rgb = [(r_sum / n) as u8, (g_sum / n) as u8, (b_sum / n) as u8];

    let mean = lums.iter().copied().sum::<f32>() / (lums.len() as f32);
    lums.sort_by(|a, b| a.total_cmp(b));
    let mid = lums.len() / 2;
    let median = if lums.len() % 2 == 1 {
        lums[mid]
    } else {
        (lums[mid - 1] + lums[mid]) * 0.5
    };

    Some(AmbientSample {
        luminance: (0.7 * median + 0.3 * mean).clamp(0.0, 1.0),
        rgb,
    })
}

#[cfg(test)]
pub fn summarize_luminance(samples: &[(u8, u8, u8)]) -> Option<f32> {
    summarize_ambient(samples).map(|s| s.luminance)
}

/// Sample the current screen's ambient luminance and tint when `enabled` is true.
/// Returns `None` silently if disabled, unsupported, or lacking silent OS access.
pub fn sample_ambient(enabled: bool) -> Option<AmbientSample> {
    sample_ambient_region(enabled, SampleRegion::FullScreen)
}

/// Sample ambient luminance and mean RGB tint for a specific display region.
pub fn sample_ambient_region(enabled: bool, region: SampleRegion) -> Option<AmbientSample> {
    if !enabled {
        return None;
    }

    #[cfg(target_os = "windows")]
    {
        sample_windows_gdi(region)
    }

    #[cfg(target_os = "linux")]
    {
        sample_linux(region)
    }

    #[cfg(target_os = "macos")]
    {
        sample_macos_if_authorized(region)
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = region;
        None
    }
}

/// Parse a binary PPM (`P6`) image buffer and stride-sample up to ~32x18 pixels within `region`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn sample_ppm_p6(bytes: &[u8], region: SampleRegion) -> Option<AmbientSample> {
    if bytes.len() < 12 || &bytes[0..2] != b"P6" {
        return None;
    }
    let mut i = 2usize;
    let mut tokens = Vec::with_capacity(3);
    while tokens.len() < 3 && i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'#' {
            i += 1;
        }
        if i > start {
            let s = std::str::from_utf8(&bytes[start..i]).ok()?;
            tokens.push(s.parse::<usize>().ok()?);
        }
    }
    if tokens.len() < 3 || i >= bytes.len() {
        return None;
    }
    // Skip single whitespace byte separating header from binary pixel data.
    i += 1;
    let (w, h, maxval) = (tokens[0], tokens[1], tokens[2]);
    if w == 0 || h == 0 || maxval != 255 {
        return None;
    }
    let pixel_data = bytes.get(i..)?;
    if pixel_data.len() < w.saturating_mul(h).saturating_mul(3) {
        return None;
    }

    let (x0f, x1f, y0f, y1f) = region.bounds();
    let x0 = ((w as f32) * x0f).floor() as usize;
    let x1 = (((w as f32) * x1f).ceil() as usize).clamp(x0 + 1, w);
    let y0 = ((h as f32) * y0f).floor() as usize;
    let y1 = (((h as f32) * y1f).ceil() as usize).clamp(y0 + 1, h);
    let rw = x1 - x0;
    let rh = y1 - y0;

    let cols = rw.min(32);
    let rows = rh.min(18);
    let mut samples = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let y = y0 + (r * rh + rh / 2) / rows;
        for c in 0..cols {
            let x = x0 + (c * rw + rw / 2) / cols;
            let idx = (y * w + x) * 3;
            samples.push((pixel_data[idx], pixel_data[idx + 1], pixel_data[idx + 2]));
        }
    }
    summarize_ambient(&samples)
}

/// Parse an uncompressed 24-bit or 32-bit BMP buffer and stride-sample up to ~32x18 pixels within `region`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn sample_bmp(bytes: &[u8], region: SampleRegion) -> Option<AmbientSample> {
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return None;
    }
    let offset = u32::from_le_bytes(bytes[10..14].try_into().ok()?) as usize;
    let width = i32::from_le_bytes(bytes[18..22].try_into().ok()?);
    let height = i32::from_le_bytes(bytes[22..26].try_into().ok()?);
    let bpp = u16::from_le_bytes(bytes[28..30].try_into().ok()?) as usize;
    let compression = u32::from_le_bytes(bytes[30..34].try_into().ok()?);

    if width <= 0 || height == 0 || (bpp != 24 && bpp != 32) || (compression != 0 && compression != 3)
    {
        return None;
    }

    let w = width as usize;
    let h = height.unsigned_abs() as usize;
    let bpp_bytes = bpp / 8;
    let row_stride = ((w * bpp_bytes) + 3) & !3;
    let data = bytes.get(offset..)?;
    if data.len() < row_stride.saturating_mul(h) {
        return None;
    }

    let top_down = height < 0;
    let (x0f, x1f, y0f, y1f) = region.bounds();
    let x0 = ((w as f32) * x0f).floor() as usize;
    let x1 = (((w as f32) * x1f).ceil() as usize).clamp(x0 + 1, w);
    let y0 = ((h as f32) * y0f).floor() as usize;
    let y1 = (((h as f32) * y1f).ceil() as usize).clamp(y0 + 1, h);
    let rw = x1 - x0;
    let rh = y1 - y0;

    let cols = rw.min(32);
    let rows = rh.min(18);
    let mut samples = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let screen_y = y0 + (r * rh + rh / 2) / rows;
        let bmp_y = if top_down { screen_y } else { h - 1 - screen_y };
        let row_start = bmp_y * row_stride;
        for c in 0..cols {
            let x = x0 + (c * rw + rw / 2) / cols;
            let px = row_start + x * bpp_bytes;
            let b = data[px];
            let g = data[px + 1];
            let r_ch = data[px + 2];
            samples.push((r_ch, g, b));
        }
    }
    summarize_ambient(&samples)
}

// ==================== Windows: Zero-Crate GDI32 32x18 Downsample ====================
#[cfg(target_os = "windows")]
fn sample_windows_gdi(region: SampleRegion) -> Option<AmbientSample> {
    use std::ffi::c_void;
    use std::ptr;

    type Handle = *mut c_void;
    type Hdc = Handle;
    type Hbitmap = Handle;

    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const DESKTOPVERTRES: i32 = 117;
    const DESKTOPHORZRES: i32 = 118;
    const SRCCOPY: u32 = 0x00CC_0020;
    const HALFTONE: i32 = 4;
    const DIB_RGB_COLORS: u32 = 0;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct BitmapInfoHeader {
        biSize: u32,
        biWidth: i32,
        biHeight: i32,
        biPlanes: u16,
        biBitCount: u16,
        biCompression: u32,
        biSizeImage: u32,
        biXPelsPerMeter: i32,
        biYPelsPerMeter: i32,
        biClrUsed: u32,
        biClrImportant: u32,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct BitmapInfo {
        bmiHeader: BitmapInfoHeader,
        bmiColors: [u32; 1],
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetDC(hwnd: Handle) -> Hdc;
        fn ReleaseDC(hwnd: Handle, hdc: Hdc) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn GetDeviceCaps(hdc: Hdc, index: i32) -> i32;
        fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
        fn CreateCompatibleBitmap(hdc: Hdc, cx: i32, cy: i32) -> Hbitmap;
        fn SelectObject(hdc: Hdc, h: Handle) -> Handle;
        fn SetStretchBltMode(hdc: Hdc, mode: i32) -> i32;
        fn StretchBlt(
            hdc_dest: Hdc,
            x_dest: i32,
            y_dest: i32,
            w_dest: i32,
            h_dest: i32,
            hdc_src: Hdc,
            x_src: i32,
            y_src: i32,
            w_src: i32,
            h_src: i32,
            rop: u32,
        ) -> i32;
        fn GetDIBits(
            hdc: Hdc,
            hbm: Hbitmap,
            start: u32,
            lines: u32,
            bits: *mut c_void,
            bmi: *mut BitmapInfo,
            usage: u32,
        ) -> i32;
        fn DeleteObject(ho: Handle) -> i32;
        fn DeleteDC(hdc: Hdc) -> i32;
    }

    const DST_W: i32 = 32;
    const DST_H: i32 = 18;

    unsafe {
        let screen_dc = GetDC(ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }
        // Prefer true physical framebuffer dimensions (DESKTOPHORZRES/VERTRES) so
        // TopRight sampling stays exact across 125%/150%/200% Windows DPI scaling.
        let mut src_w = GetDeviceCaps(screen_dc, DESKTOPHORZRES);
        let mut src_h = GetDeviceCaps(screen_dc, DESKTOPVERTRES);
        if src_w <= 0 || src_h <= 0 {
            src_w = GetSystemMetrics(SM_CXSCREEN);
            src_h = GetSystemMetrics(SM_CYSCREEN);
        }
        if src_w <= 0 || src_h <= 0 {
            ReleaseDC(ptr::null_mut(), screen_dc);
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(ptr::null_mut(), screen_dc);
            return None;
        }
        let bmp = CreateCompatibleBitmap(screen_dc, DST_W, DST_H);
        if bmp.is_null() {
            DeleteDC(mem_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
            return None;
        }

        let (x0f, x1f, y0f, y1f) = region.bounds();
        let src_x = ((src_w as f32) * x0f).floor() as i32;
        let src_y = ((src_h as f32) * y0f).floor() as i32;
        let reg_w = (((src_w as f32) * (x1f - x0f)).ceil() as i32).max(1);
        let reg_h = (((src_h as f32) * (y1f - y0f)).ceil() as i32).max(1);

        let prev = SelectObject(mem_dc, bmp);
        SetStretchBltMode(mem_dc, HALFTONE);
        let ok = StretchBlt(
            mem_dc, 0, 0, DST_W, DST_H, screen_dc, src_x, src_y, reg_w, reg_h, SRCCOPY,
        );

        let mut buf = vec![0u8; (DST_W * DST_H * 4) as usize];
        let mut bmi = BitmapInfo {
            bmiHeader: BitmapInfoHeader {
                biSize: std::mem::size_of::<BitmapInfoHeader>() as u32,
                biWidth: DST_W,
                biHeight: -DST_H,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                biSizeImage: buf.len() as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [0],
        };

        let lines = if ok != 0 {
            GetDIBits(
                mem_dc,
                bmp,
                0,
                DST_H as u32,
                buf.as_mut_ptr() as *mut c_void,
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };

        SelectObject(mem_dc, prev);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
        ReleaseDC(ptr::null_mut(), screen_dc);

        if lines <= 0 {
            return None;
        }

        let samples: Vec<(u8, u8, u8)> = buf
            .chunks_exact(4)
            .map(|px| (px[2], px[1], px[0])) // BGRA -> RGB
            .collect();
        summarize_ambient(&samples)
    }
}

// ==================== Linux: Silent X11 Sparse Grid / wlroots `grim` ====================
#[cfg(target_os = "linux")]
fn sample_linux(region: SampleRegion) -> Option<AmbientSample> {
    let is_wayland = std::env::var("XDG_SESSION_TYPE")
        .map(|v| v.eq_ignore_ascii_case("wayland"))
        .unwrap_or(false)
        || std::env::var_os("WAYLAND_DISPLAY").is_some();

    if is_wayland {
        // Silent capture on wlroots compositors (Sway/Hyprland) when `grim` is installed;
        // never triggers an interactive GNOME/KDE portal screenshot popup.
        if let Some(sample) = sample_wayland_grim(region) {
            return Some(sample);
        }
        return None;
    }

    sample_linux_x11(region)
}

#[cfg(target_os = "linux")]
fn grim_available() -> bool {
    static HAS_GRIM: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS_GRIM.get_or_init(|| {
        std::env::var_os("PATH")
            .map(|paths| {
                std::env::split_paths(&paths).any(|dir| {
                    let candidate = dir.join("grim");
                    candidate.is_file()
                })
            })
            .unwrap_or(false)
    })
}

#[cfg(target_os = "linux")]
fn sample_wayland_grim(region: SampleRegion) -> Option<AmbientSample> {
    if !grim_available() {
        return None;
    }
    use std::process::Command;

    let out = Command::new("grim").args(["-t", "ppm", "-"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    sample_ppm_p6(&out.stdout, region)
}

#[cfg(target_os = "linux")]
fn sample_linux_x11(region: SampleRegion) -> Option<AmbientSample> {
    use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
    use std::ptr;

    const RTLD_LAZY: c_int = 1;
    const ZPIXMAP: c_int = 2;
    const ALL_PLANES: c_ulong = !0;

    #[repr(C)]
    struct XWindowAttributes {
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        _rest: [u8; 256],
    }

    #[repr(C)]
    struct XImage {
        width: c_int,
        height: c_int,
        xoffset: c_int,
        format: c_int,
        data: *mut c_char,
        byte_order: c_int,
        bitmap_unit: c_int,
        bitmap_bit_order: c_int,
        bitmap_pad: c_int,
        depth: c_int,
        bytes_per_line: c_int,
        bits_per_pixel: c_int,
        red_mask: c_ulong,
        green_mask: c_ulong,
        blue_mask: c_ulong,
    }

    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }

    type FnOpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    type FnCloseDisplay = unsafe extern "C" fn(*mut c_void) -> c_int;
    type FnDefaultRoot = unsafe extern "C" fn(*mut c_void) -> c_ulong;
    type FnGetAttrs = unsafe extern "C" fn(*mut c_void, c_ulong, *mut XWindowAttributes) -> c_int;
    type FnGetImage = unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        c_int,
        c_int,
        c_uint,
        c_uint,
        c_ulong,
        c_int,
    ) -> *mut XImage;
    type FnGetPixel = unsafe extern "C" fn(*mut XImage, c_int, c_int) -> c_ulong;
    type FnDestroyImage = unsafe extern "C" fn(*mut XImage) -> c_int;

    fn extract_channel(pixel: c_ulong, mask: c_ulong) -> u8 {
        if mask == 0 {
            return 0;
        }
        let shift = mask.trailing_zeros();
        let max = mask >> shift;
        if max == 0 {
            return 0;
        }
        let val = (pixel & mask) >> shift;
        ((val * 255) / max).min(255) as u8
    }

    unsafe {
        let lib = dlopen(c"libX11.so.6".as_ptr(), RTLD_LAZY);
        if lib.is_null() {
            return None;
        }

        let open_sym = dlsym(lib, c"XOpenDisplay".as_ptr());
        let close_sym = dlsym(lib, c"XCloseDisplay".as_ptr());
        let root_sym = dlsym(lib, c"XDefaultRootWindow".as_ptr());
        let attrs_sym = dlsym(lib, c"XGetWindowAttributes".as_ptr());
        let img_sym = dlsym(lib, c"XGetImage".as_ptr());
        let px_sym = dlsym(lib, c"XGetPixel".as_ptr());
        let destroy_sym = dlsym(lib, c"XDestroyImage".as_ptr());

        if open_sym.is_null()
            || close_sym.is_null()
            || root_sym.is_null()
            || attrs_sym.is_null()
            || img_sym.is_null()
            || px_sym.is_null()
            || destroy_sym.is_null()
        {
            dlclose(lib);
            return None;
        }

        let x_open: FnOpenDisplay = std::mem::transmute(open_sym);
        let x_close: FnCloseDisplay = std::mem::transmute(close_sym);
        let x_root: FnDefaultRoot = std::mem::transmute(root_sym);
        let x_attrs: FnGetAttrs = std::mem::transmute(attrs_sym);
        let x_get_image: FnGetImage = std::mem::transmute(img_sym);
        let x_get_pixel: FnGetPixel = std::mem::transmute(px_sym);
        let x_destroy: FnDestroyImage = std::mem::transmute(destroy_sym);

        let dpy = x_open(ptr::null());
        if dpy.is_null() {
            dlclose(lib);
            return None;
        }

        let root = x_root(dpy);
        let mut attrs: XWindowAttributes = std::mem::zeroed();
        let ok = x_attrs(dpy, root, &mut attrs);
        let mut samples = Vec::with_capacity(40);

        if ok != 0 && attrs.width > 0 && attrs.height > 0 {
            let (x0f, x1f, y0f, y1f) = region.bounds();
            let rx0 = ((attrs.width as f32) * x0f).floor() as c_int;
            let ry0 = ((attrs.height as f32) * y0f).floor() as c_int;
            let rw = (((attrs.width as f32) * (x1f - x0f)).ceil() as c_int).max(1);
            let rh = (((attrs.height as f32) * (y1f - y0f)).ceil() as c_int).max(1);

            const COLS: c_int = 6;
            const ROWS: c_int = 5;
            for r in 0..ROWS {
                let y = (ry0 + (r * rh + rh / 2) / ROWS).clamp(0, attrs.height - 1);
                for c in 0..COLS {
                    let x = (rx0 + (c * rw + rw / 2) / COLS).clamp(0, attrs.width - 1);
                    let img = x_get_image(dpy, root, x, y, 1, 1, ALL_PLANES, ZPIXMAP);
                    if !img.is_null() {
                        let px = x_get_pixel(img, 0, 0);
                        let red = extract_channel(px, (*img).red_mask);
                        let green = extract_channel(px, (*img).green_mask);
                        let blue = extract_channel(px, (*img).blue_mask);
                        samples.push((red, green, blue));
                        x_destroy(img);
                    }
                }
            }
        }

        x_close(dpy);
        dlclose(lib);
        summarize_ambient(&samples)
    }
}

// ==================== macOS: Preflight-Gated Native Screencapture ====================
#[cfg(target_os = "macos")]
fn sample_macos_if_authorized(region: SampleRegion) -> Option<AmbientSample> {
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }

    // Never prompt the user for Screen Recording permission automatically.
    if !unsafe { CGPreflightScreenCaptureAccess() } {
        return None;
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = std::env::temp_dir().join(format!("restpulse_lum_{nanos}.bmp"));

    let status = Command::new("/usr/sbin/screencapture")
        .args(["-x", "-m", "-t", "bmp"])
        .arg(&tmp)
        .status()
        .ok()?;
    if !status.success() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }

    let bytes = std::fs::read(&tmp).ok();
    let _ = std::fs::remove_file(&tmp);
    bytes.as_deref().and_then(|b| sample_bmp(b, region))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarize_luminance_extremes_and_median_robustness() {
        assert_eq!(summarize_luminance(&[]), None);
        assert_eq!(summarize_luminance(&[(0, 0, 0)]), Some(0.0));
        let white = summarize_luminance(&[(255, 255, 255)]).unwrap();
        assert!((white - 1.0).abs() < 0.001);

        // Dark IDE (9 dark pixels) + 1 bright white titlebar pixel:
        // Median stays dark (~0.08), preventing false bright classification.
        let mut samples = vec![(20, 22, 24); 9];
        samples.push((255, 255, 255));
        let lum = summarize_luminance(&samples).unwrap();
        assert!(lum < 0.25, "expected dark median-weighted lum, got {lum}");
    }

    #[test]
    fn parses_ppm_p6_and_bmp_buffers() {
        // Minimal 2x2 P6 PPM with medium grey pixels
        let mut ppm = b"P6\n# comment\n2 2\n255\n".to_vec();
        ppm.extend_from_slice(&[128, 128, 128].repeat(4));
        let ppm_sample = sample_ppm_p6(&ppm, SampleRegion::FullScreen).unwrap();
        assert!((ppm_sample.luminance - (128.0 / 255.0)).abs() < 0.01);
        assert_eq!(ppm_sample.rgb, [128, 128, 128]);

        // 10x10 PPM: mostly dark (10,10,10), top-right quadrant warm bright (230,200,170)
        let mut reg_ppm = b"P6\n10 10\n255\n".to_vec();
        for y in 0..10 {
            for x in 0..10 {
                if x >= 7 && y <= 3 {
                    reg_ppm.extend_from_slice(&[230, 200, 170]);
                } else {
                    reg_ppm.extend_from_slice(&[10, 10, 10]);
                }
            }
        }
        let tr = sample_ppm_p6(&reg_ppm, SampleRegion::TopRight).unwrap();
        assert!(tr.luminance > 0.7, "expected bright top-right sample, got {}", tr.luminance);
        assert_eq!(tr.rgb, [230, 200, 170]);

        // Minimal 2x2 24-bit BMP with bright pixels (200, 200, 200)
        let row_stride = 8; // 2*3 = 6 padded to 8
        let mut bmp = vec![0u8; 54 + row_stride * 2];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&2i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&2i32.to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        for y in 0..2 {
            for x in 0..2 {
                let p = 54 + y * row_stride + x * 3;
                bmp[p] = 200;
                bmp[p + 1] = 200;
                bmp[p + 2] = 200;
            }
        }
        let bmp_sample = sample_bmp(&bmp, SampleRegion::FullScreen).unwrap();
        assert!((bmp_sample.luminance - (200.0 / 255.0)).abs() < 0.01);
        assert_eq!(bmp_sample.rgb, [200, 200, 200]);
    }

    #[test]
    fn perf_budget_500_ambient_summaries_under_150ms() {
        let grid: Vec<(u8, u8, u8)> = (0..(32 * 18))
            .map(|i| ((i * 7 % 256) as u8, (i * 13 % 256) as u8, (i * 29 % 256) as u8))
            .collect();
        let start = std::time::Instant::now();
        for _ in 0..500 {
            let s = summarize_ambient(&grid).unwrap();
            assert!((0.0..=1.0).contains(&s.luminance));
        }
        let elapsed = start.elapsed();
        assert!(
            elapsed.as_millis() < 150,
            "500 32x18 ambient summaries took {}ms (budget < 150ms)",
            elapsed.as_millis()
        );
    }
}
