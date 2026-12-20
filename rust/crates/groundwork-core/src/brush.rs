//! Custom greyscale bitmap brushes loaded from PNG images.
//!
//! Brushes are immutable and shared cheaply across strokes and shapes via
//! `Arc<CustomBrush>`. Pixel intensity is stored normalized in `0.0..=1.0`
//! (luminance multiplied by alpha).

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Maximum pixel count accepted when loading a custom brush image (8192×8192).
const MAX_BRUSH_PIXELS: u64 = 8192 * 8192;

/// Error returned when loading or importing a custom brush PNG.
#[derive(Debug)]
pub enum BrushError {
    Io(std::io::Error),
    Decode(String),
    InvalidDimensions { width: u32, height: u32 },
}

impl fmt::Display for BrushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BrushError::Io(e) => write!(f, "brush I/O error: {e}"),
            BrushError::Decode(msg) => write!(f, "invalid brush PNG: {msg}"),
            BrushError::InvalidDimensions { width, height } => {
                write!(f, "invalid brush dimensions: {width}×{height}")
            }
        }
    }
}

impl std::error::Error for BrushError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            BrushError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for BrushError {
    fn from(e: std::io::Error) -> Self {
        BrushError::Io(e)
    }
}

/// An immutable custom bitmap brush with normalized intensity samples in `0.0..=1.0`.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomBrush {
    pub name: String,
    pub width: u32,
    pub height: u32,
    samples: Vec<f32>,
    pub path: Option<PathBuf>,
}

impl CustomBrush {
    /// Decodes an 8-bit or 16-bit PNG (Gray, GrayAlpha, RGB, RGBA, or Indexed)
    /// into a normalized greyscale brush where each sample is `luminance * alpha`.
    pub fn from_png_bytes(name: impl Into<String>, bytes: &[u8]) -> Result<Self, BrushError> {
        let mut decoder = png::Decoder::new(bytes);
        // Expand paletted images, sub-8-bit depths, and tRNS chunks while preserving 16-bit depth.
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder
            .read_info()
            .map_err(|e| BrushError::Decode(e.to_string()))?;

        let info = reader.info();
        let (width, height) = (info.width, info.height);
        let pixel_count = (width as u64).saturating_mul(height as u64);
        if width == 0 || height == 0 || pixel_count > MAX_BRUSH_PIXELS {
            return Err(BrushError::InvalidDimensions { width, height });
        }

        let mut buf = vec![0u8; reader.output_buffer_size()];
        let out = reader
            .next_frame(&mut buf)
            .map_err(|e| BrushError::Decode(e.to_string()))?;

        let sixteen = match out.bit_depth {
            png::BitDepth::Eight => false,
            png::BitDepth::Sixteen => true,
            other => {
                return Err(BrushError::Decode(format!(
                    "unsupported PNG bit depth: {other:?}"
                )))
            }
        };

        let channels = out.color_type.samples();
        let read_channel = |idx: usize| -> f32 {
            if sixteen {
                u16::from_be_bytes([buf[idx * 2], buf[idx * 2 + 1]]) as f32 / 65535.0
            } else {
                buf[idx] as f32 / 255.0
            }
        };

        let mut samples = Vec::with_capacity(pixel_count as usize);
        for p in 0..pixel_count as usize {
            let base = p * channels;
            let v = match out.color_type {
                png::ColorType::Grayscale => read_channel(base),
                png::ColorType::GrayscaleAlpha => read_channel(base) * read_channel(base + 1),
                png::ColorType::Rgb => {
                    0.2126 * read_channel(base)
                        + 0.7152 * read_channel(base + 1)
                        + 0.0722 * read_channel(base + 2)
                }
                png::ColorType::Rgba => {
                    let lum = 0.2126 * read_channel(base)
                        + 0.7152 * read_channel(base + 1)
                        + 0.0722 * read_channel(base + 2);
                    lum * read_channel(base + 3)
                }
                png::ColorType::Indexed => {
                    return Err(BrushError::Decode(
                        "unexpected unexpanded indexed PNG".to_owned(),
                    ))
                }
            };
            samples.push(v.clamp(0.0, 1.0));
        }

        Ok(CustomBrush {
            name: name.into(),
            width: out.width,
            height: out.height,
            samples,
            path: None,
        })
    }

    /// Loads a custom brush from a PNG file on disk, deriving its name from the file stem.
    pub fn load_png(path: impl AsRef<Path>) -> Result<Self, BrushError> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)?;
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("brush")
            .to_owned();
        let mut brush = Self::from_png_bytes(name, &bytes)?;
        brush.path = Some(path.to_path_buf());
        Ok(brush)
    }

    /// Raw row-major intensity samples in `0.0..=1.0`.
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// Samples the brush at offset `(dx, dy)` from its centre, mapping
    /// `[-radius, +radius]` onto the image rotated by `-rotation_deg` with
    /// bilinear interpolation. Returns `0.0` outside bounds.
    pub fn sample(&self, dx: f32, dy: f32, radius: f32, rotation_deg: f32) -> f32 {
        if self.width == 0 || self.height == 0 || radius < 0.0 {
            return 0.0;
        }
        if radius == 0.0 {
            return if dx == 0.0 && dy == 0.0 {
                self.sample_uv(0.5, 0.5)
            } else {
                0.0
            };
        }
        let nx = dx / radius;
        let ny = dy / radius;
        let angle = -rotation_deg.to_radians();
        let (sin, cos) = angle.sin_cos();
        let rx = nx * cos - ny * sin;
        let ry = nx * sin + ny * cos;
        if !(-1.0..=1.0).contains(&rx) || !(-1.0..=1.0).contains(&ry) {
            return 0.0;
        }
        let u = (rx + 1.0) * 0.5;
        let v = (ry + 1.0) * 0.5;
        self.sample_uv(u, v)
    }

    /// Generates an opaque `size × size` RGBA8 greyscale thumbnail for UI previews.
    pub fn thumbnail_rgba(&self, size: u32) -> Vec<u8> {
        if size == 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity((size as usize) * (size as usize) * 4);
        let denom = size as f32;
        for py in 0..size {
            let v = (py as f32 + 0.5) / denom;
            for px in 0..size {
                let u = (px as f32 + 0.5) / denom;
                let s = self.sample_uv(u, v).clamp(0.0, 1.0);
                let byte = (s * 255.0).round() as u8;
                out.extend_from_slice(&[byte, byte, byte, 255]);
            }
        }
        out
    }

    fn sample_uv(&self, u: f32, v: f32) -> f32 {
        let px = (u.clamp(0.0, 1.0)) * (self.width - 1) as f32;
        let py = (v.clamp(0.0, 1.0)) * (self.height - 1) as f32;
        let x0 = (px.floor() as u32).min(self.width - 1);
        let y0 = (py.floor() as u32).min(self.height - 1);
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let fx = px - x0 as f32;
        let fy = py - y0 as f32;
        let at = |x: u32, y: u32| self.samples[(y * self.width + x) as usize];
        let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
        let bottom = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
        top * (1.0 - fy) + bottom * fy
    }
}

/// Platform-appropriate user directory for persisted custom brushes:
/// - Windows: `%APPDATA%\Groundwork\brushes`
/// - macOS: `$HOME/Library/Application Support/Groundwork/brushes`
/// - Linux/Unix: `$XDG_DATA_HOME/groundwork/brushes` or `$HOME/.local/share/groundwork/brushes`
pub fn default_brushes_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(|p| PathBuf::from(p).join("Groundwork").join("brushes"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").filter(|v| !v.is_empty()).map(|p| {
            PathBuf::from(p)
                .join("Library")
                .join("Application Support")
                .join("Groundwork")
                .join("brushes")
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(xdg).join("groundwork").join("brushes"));
        }
        std::env::var_os("HOME").filter(|v| !v.is_empty()).map(|p| {
            PathBuf::from(p)
                .join(".local")
                .join("share")
                .join("groundwork")
                .join("brushes")
        })
    }
}

/// Loads all valid `.png` custom brushes from `dir`, sorted deterministically by filename.
/// Returns an empty list if `dir` does not exist or cannot be read; unreadable PNGs are skipped.
pub fn load_brushes_from_dir(dir: &Path) -> Vec<Arc<CustomBrush>> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        })
        .collect();
    paths.sort_by(|a, b| {
        let an = a
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let bn = b
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        an.cmp(&bn).then_with(|| a.cmp(b))
    });
    paths
        .into_iter()
        .filter_map(|p| CustomBrush::load_png(&p).ok().map(Arc::new))
        .collect()
}

/// Validates a source PNG, copies it into `brushes_dir` under a sanitized unique
/// `.png` filename, and returns the loaded brush.
pub fn import_brush_png(src: &Path, brushes_dir: &Path) -> Result<Arc<CustomBrush>, BrushError> {
    let bytes = std::fs::read(src)?;
    let raw_stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("brush");
    let stem = sanitize_stem(raw_stem);

    // Validate before touching the destination directory.
    let mut brush = CustomBrush::from_png_bytes(stem.clone(), &bytes)?;

    std::fs::create_dir_all(brushes_dir)?;
    let (dest_stem, dest_path) = unique_png_path(brushes_dir, &stem);
    std::fs::write(&dest_path, &bytes)?;

    brush.name = dest_stem;
    brush.path = Some(dest_path);
    Ok(Arc::new(brush))
}

fn sanitize_stem(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut last_underscore = false;
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
            last_underscore = c == '_';
        } else if !last_underscore && !out.is_empty() {
            out.push('_');
            last_underscore = true;
        }
    }
    let trimmed = out.trim_matches('_').to_owned();
    if trimmed.is_empty() {
        return "brush".to_owned();
    }
    // Avoid Windows reserved device names regardless of host OS for cross-platform safety.
    let upper = trimmed.to_ascii_uppercase();
    let is_reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_reserved {
        format!("_{trimmed}")
    } else {
        trimmed
    }
}

fn unique_png_path(dir: &Path, stem: &str) -> (String, PathBuf) {
    let first = dir.join(format!("{stem}.png"));
    if !first.exists() {
        return (stem.to_owned(), first);
    }
    let mut n = 2u32;
    loop {
        let candidate_stem = format!("{stem}_{n}");
        let candidate = dir.join(format!("{candidate_stem}.png"));
        if !candidate.exists() {
            return (candidate_stem, candidate);
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_png(
        width: u32,
        height: u32,
        color: png::ColorType,
        depth: png::BitDepth,
        data: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, width, height);
            enc.set_color(color);
            enc.set_depth(depth);
            enc.write_header().unwrap().write_image_data(data).unwrap();
        }
        out
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "groundwork_brush_test_{}_{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loads_8bit_and_16bit_gray_grayalpha_rgb_rgba() {
        // 8-bit Grayscale
        let gray8 = encode_png(
            2,
            1,
            png::ColorType::Grayscale,
            png::BitDepth::Eight,
            &[0, 255],
        );
        let b = CustomBrush::from_png_bytes("gray8", &gray8).unwrap();
        assert_eq!((b.width, b.height), (2, 1));
        assert_eq!(b.samples(), &[0.0, 1.0]);

        // 16-bit Grayscale
        let mut g16_data = Vec::new();
        g16_data.extend_from_slice(&0u16.to_be_bytes());
        g16_data.extend_from_slice(&32768u16.to_be_bytes());
        g16_data.extend_from_slice(&65535u16.to_be_bytes());
        let gray16 = encode_png(
            3,
            1,
            png::ColorType::Grayscale,
            png::BitDepth::Sixteen,
            &g16_data,
        );
        let b = CustomBrush::from_png_bytes("gray16", &gray16).unwrap();
        assert!((b.samples()[0] - 0.0).abs() < 1e-5);
        assert!((b.samples()[1] - 32768.0 / 65535.0).abs() < 1e-5);
        assert!((b.samples()[2] - 1.0).abs() < 1e-5);

        // 8-bit GrayscaleAlpha: white with 50% alpha -> ~0.5
        let ga8 = encode_png(
            2,
            1,
            png::ColorType::GrayscaleAlpha,
            png::BitDepth::Eight,
            &[255, 0, 255, 128],
        );
        let b = CustomBrush::from_png_bytes("ga8", &ga8).unwrap();
        assert_eq!(b.samples()[0], 0.0);
        assert!((b.samples()[1] - 128.0 / 255.0).abs() < 1e-5);

        // 8-bit RGB: pure green -> 0.7152
        let rgb8 = encode_png(
            1,
            1,
            png::ColorType::Rgb,
            png::BitDepth::Eight,
            &[0, 255, 0],
        );
        let b = CustomBrush::from_png_bytes("rgb8", &rgb8).unwrap();
        assert!((b.samples()[0] - 0.7152).abs() < 1e-4);

        // 16-bit RGBA: pure white with half alpha
        let mut rgba16_data = Vec::new();
        for ch in [65535u16, 65535, 65535, 32768] {
            rgba16_data.extend_from_slice(&ch.to_be_bytes());
        }
        let rgba16 = encode_png(
            1,
            1,
            png::ColorType::Rgba,
            png::BitDepth::Sixteen,
            &rgba16_data,
        );
        let b = CustomBrush::from_png_bytes("rgba16", &rgba16).unwrap();
        assert!((b.samples()[0] - 32768.0 / 65535.0).abs() < 1e-4);
    }

    #[test]
    fn loads_indexed_png_with_trns() {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 3, 1);
            enc.set_color(png::ColorType::Indexed);
            enc.set_depth(png::BitDepth::Eight);
            // Palette: index 0 = black, index 1 = white, index 2 = white
            enc.set_palette(vec![0, 0, 0, 255, 255, 255, 255, 255, 255]);
            // Alpha per palette entry: 255, 255, 128
            enc.set_trns(vec![255, 255, 128]);
            enc.write_header()
                .unwrap()
                .write_image_data(&[0, 1, 2])
                .unwrap();
        }
        let b = CustomBrush::from_png_bytes("indexed", &out).unwrap();
        assert_eq!(b.samples()[0], 0.0);
        assert!((b.samples()[1] - 1.0).abs() < 1e-5);
        assert!((b.samples()[2] - 128.0 / 255.0).abs() < 1e-4);
    }

    #[test]
    fn sample_bilinear_bounds_and_rotation() {
        // 2×2 brush: left column = 0.0, right column = 1.0 (horizontal gradient).
        let bytes = encode_png(
            2,
            2,
            png::ColorType::Grayscale,
            png::BitDepth::Eight,
            &[0, 255, 0, 255],
        );
        let brush = CustomBrush::from_png_bytes("grad", &bytes).unwrap();

        // Unrotated (0°): -radius is 0.0, centre is 0.5, +radius is 1.0, outside is 0.0.
        assert!((brush.sample(-10.0, 0.0, 10.0, 0.0) - 0.0).abs() < 1e-5);
        assert!((brush.sample(0.0, 0.0, 10.0, 0.0) - 0.5).abs() < 1e-5);
        assert!((brush.sample(5.0, 0.0, 10.0, 0.0) - 0.75).abs() < 1e-5);
        assert!((brush.sample(10.0, 0.0, 10.0, 0.0) - 1.0).abs() < 1e-5);
        assert_eq!(brush.sample(10.1, 0.0, 10.0, 0.0), 0.0);
        assert_eq!(brush.sample(0.0, -10.1, 10.0, 0.0), 0.0);

        // Rotated +90° clockwise: bright East edge moves to South (+y).
        assert!((brush.sample(0.0, 10.0, 10.0, 90.0) - 1.0).abs() < 1e-5);
        assert!((brush.sample(0.0, -10.0, 10.0, 90.0) - 0.0).abs() < 1e-5);
        assert!((brush.sample(0.0, 0.0, 10.0, 90.0) - 0.5).abs() < 1e-5);

        // Rotated 45°: corner reaches sqrt(2) * radius along the x-axis.
        let corner = 10.0 * std::f32::consts::SQRT_2 - 1e-4;
        assert!((brush.sample(corner, 0.0, 10.0, 45.0) - 1.0).abs() < 1e-3);
        assert_eq!(
            brush.sample(10.0 * std::f32::consts::SQRT_2 + 0.5, 0.0, 10.0, 45.0),
            0.0
        );

        // Zero radius samples centre only.
        assert!((brush.sample(0.0, 0.0, 0.0, 0.0) - 0.5).abs() < 1e-5);
        assert_eq!(brush.sample(1.0, 0.0, 0.0, 0.0), 0.0);
    }

    #[test]
    fn thumbnail_rgba_dimensions_and_values() {
        let bytes = encode_png(
            2,
            2,
            png::ColorType::Grayscale,
            png::BitDepth::Eight,
            &[0, 255, 0, 255],
        );
        let brush = CustomBrush::from_png_bytes("thumb", &bytes).unwrap();
        let rgba = brush.thumbnail_rgba(8);
        assert_eq!(rgba.len(), 8 * 8 * 4);
        // Leftmost pixel is darker than rightmost pixel, all opaque.
        assert!(rgba[0] < rgba[7 * 4]);
        assert!(rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        assert!(brush.thumbnail_rgba(0).is_empty());
    }

    #[test]
    fn import_and_load_brushes_from_dir() {
        let src_dir = temp_dir("src");
        let dst_dir = temp_dir("dst");
        let bytes = encode_png(
            2,
            2,
            png::ColorType::Grayscale,
            png::BitDepth::Eight,
            &[255, 255, 255, 255],
        );

        let src_file = src_dir.join("My Mountain! (1).png");
        std::fs::write(&src_file, &bytes).unwrap();

        let first = import_brush_png(&src_file, &dst_dir).unwrap();
        assert_eq!(first.name, "My_Mountain_1");
        assert!(first.path.as_ref().unwrap().exists());

        // Second import gets a unique filename without clobbering the first.
        let second = import_brush_png(&src_file, &dst_dir).unwrap();
        assert_eq!(second.name, "My_Mountain_1_2");
        assert_ne!(first.path, second.path);

        // Invalid PNG fails and does not create a file.
        let bad_file = src_dir.join("not_a_png.png");
        std::fs::write(&bad_file, b"hello world").unwrap();
        assert!(import_brush_png(&bad_file, &dst_dir).is_err());
        assert!(!dst_dir.join("not_a_png.png").exists());

        // Drop a corrupt .png and a non-png into dst_dir; loader skips them gracefully.
        std::fs::write(dst_dir.join("corrupt.png"), b"bad").unwrap();
        std::fs::write(dst_dir.join("readme.txt"), b"ignore").unwrap();

        let loaded = load_brushes_from_dir(&dst_dir);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].name, "My_Mountain_1");
        assert_eq!(loaded[1].name, "My_Mountain_1_2");

        let _ = std::fs::remove_dir_all(&src_dir);
        let _ = std::fs::remove_dir_all(&dst_dir);
    }

    #[test]
    fn sanitize_handles_reserved_and_symbols() {
        assert_eq!(sanitize_stem("CON"), "_CON");
        assert_eq!(sanitize_stem("..///"), "brush");
        assert_eq!(sanitize_stem("ridge-01_soft"), "ridge-01_soft");
    }
}
