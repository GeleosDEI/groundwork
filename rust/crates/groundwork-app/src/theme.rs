//! Visual style: a dark, rounded theme with an emerald accent.

use eframe::egui::{self, vec2, Color32, FontFamily, FontId, Margin, Rounding, Stroke, TextStyle};
use std::path::{Path, PathBuf};

/// Platform-appropriate primary modifier label for shortcut hints.
pub const CMD_KEY: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

pub const BG: Color32 = Color32::from_rgb(0x0b, 0x0d, 0x11);
pub const PANEL: Color32 = Color32::from_rgb(0x13, 0x16, 0x1c);
pub const SURFACE: Color32 = Color32::from_rgb(0x1a, 0x1e, 0x26);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x23, 0x28, 0x33);
/// Buttons, slider rails and text fields: a step lighter than cards so
/// they stay visible on them.
pub const CONTROL: Color32 = Color32::from_rgb(0x26, 0x2b, 0x36);
pub const CONTROL_HOVER: Color32 = Color32::from_rgb(0x30, 0x36, 0x43);
pub const BORDER: Color32 = Color32::from_rgb(0x27, 0x2c, 0x37);
pub const TEXT: Color32 = Color32::from_rgb(0xe7, 0xe9, 0xef);
pub const MUTED: Color32 = Color32::from_rgb(0x8a, 0x92, 0xa6);
pub const ACCENT: Color32 = Color32::from_rgb(0x34, 0xd3, 0x99);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x12, 0x3d, 0x30);
pub const DANGER: Color32 = Color32::from_rgb(0xf8, 0x71, 0x71);

/// Searches `dir` (and up to `max_depth` nested directories) for a file whose
/// name matches `filename` case-insensitively.
fn find_font_in_dir(dir: &Path, filename: &str, max_depth: usize) -> Option<PathBuf> {
    let direct = dir.join(filename);
    if direct.is_file() {
        return Some(direct);
    }
    if max_depth == 0 {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(filename))
            {
                return Some(path);
            }
        } else if path.is_dir() {
            if let Some(found) = find_font_in_dir(&path, filename, max_depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

/// Finds the first matching font file across `dirs` in priority order of
/// `candidates`.
fn find_first_font(dirs: &[PathBuf], candidates: &[&str], max_depth: usize) -> Option<PathBuf> {
    for filename in candidates {
        for dir in dirs {
            if let Some(path) = find_font_in_dir(dir, filename, max_depth) {
                return Some(path);
            }
        }
    }
    None
}

/// Platform-specific system font directories and candidate filenames
/// `(dirs, text_candidates, symbol_candidates, search_depth)`.
fn platform_font_spec() -> (
    Vec<PathBuf>,
    &'static [&'static str],
    &'static [&'static str],
    usize,
) {
    #[cfg(target_os = "windows")]
    {
        let mut dirs = Vec::new();
        if let Some(windir) = std::env::var_os("WINDIR") {
            dirs.push(PathBuf::from(windir).join("Fonts"));
        } else {
            dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
        }
        (dirs, &["segoeui.ttf", "arial.ttf"], &["seguisym.ttf"], 0)
    }

    #[cfg(target_os = "macos")]
    {
        let mut dirs = vec![
            PathBuf::from("/System/Library/Fonts"),
            PathBuf::from("/System/Library/Fonts/Supplemental"),
            PathBuf::from("/Library/Fonts"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join("Library").join("Fonts"));
        }
        (
            dirs,
            &[
                "SFNS.ttf",
                "SFNSText.ttf",
                "HelveticaNeue.ttc",
                "Helvetica.ttc",
                "Arial.ttf",
            ],
            &["Apple Symbols.ttf"],
            0,
        )
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let mut dirs = Vec::new();
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(
                PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("fonts"),
            );
        }
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        dirs.push(PathBuf::from("/usr/share/fonts"));
        (
            dirs,
            &[
                "Inter-Regular.ttf",
                "Cantarell-Regular.otf",
                "AdwaitaSans-Regular.ttf",
                "Ubuntu-R.ttf",
                "Ubuntu-Regular.ttf",
                "NotoSans-Regular.ttf",
                "DejaVuSans.ttf",
                "LiberationSans-Regular.ttf",
            ],
            &[
                "NotoSansSymbols2-Regular.ttf",
                "NotoSansSymbols-Regular.ttf",
            ],
            3,
        )
    }
}

/// Probes native system fonts on Windows, macOS, and Linux, keeping egui's
/// bundled fonts as fallbacks so text always renders cleanly.
fn load_fonts(ctx: &egui::Context) {
    let (dirs, text_candidates, symbol_candidates, depth) = platform_font_spec();
    let text_bytes =
        find_first_font(&dirs, text_candidates, depth).and_then(|p| std::fs::read(p).ok());
    let symbol_bytes =
        find_first_font(&dirs, symbol_candidates, depth).and_then(|p| std::fs::read(p).ok());

    if text_bytes.is_none() && symbol_bytes.is_none() {
        return;
    }

    let mut fonts = egui::FontDefinitions::default();
    if let Some(bytes) = text_bytes {
        fonts
            .font_data
            .insert("system-ui".to_owned(), egui::FontData::from_owned(bytes));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "system-ui".to_owned());
    }
    if let Some(bytes) = symbol_bytes {
        fonts.font_data.insert(
            "system-symbols".to_owned(),
            egui::FontData::from_owned(bytes),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .push("system-symbols".to_owned());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("system-symbols".to_owned());
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context) {
    load_fonts(ctx);
    let mut style = (*ctx.style()).clone();
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = SURFACE;
    v.extreme_bg_color = BG;
    v.faint_bg_color = SURFACE;
    v.code_bg_color = BG;
    v.window_rounding = Rounding::same(14.0);
    v.menu_rounding = Rounding::same(10.0);
    v.window_stroke = Stroke::new(1.0f32, BORDER);
    v.window_shadow = egui::epaint::Shadow {
        offset: vec2(0.0, 12.0),
        blur: 32.0,
        spread: 0.0,
        color: Color32::from_black_alpha(140),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: vec2(0.0, 6.0),
        blur: 16.0,
        spread: 0.0,
        color: Color32::from_black_alpha(120),
    };
    v.selection.bg_fill = ACCENT_DIM;
    v.selection.stroke = Stroke::new(1.0f32, ACCENT);
    v.hyperlink_color = ACCENT;
    v.override_text_color = Some(TEXT);

    let w = &mut v.widgets;
    for state in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        state.rounding = Rounding::same(8.0);
        state.expansion = 0.0;
    }
    w.noninteractive.bg_fill = PANEL;
    w.noninteractive.weak_bg_fill = PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0f32, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0f32, TEXT);
    w.inactive.bg_fill = CONTROL;
    w.inactive.weak_bg_fill = CONTROL;
    w.inactive.bg_stroke = Stroke::new(1.0f32, BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0f32, TEXT);
    w.hovered.bg_fill = CONTROL_HOVER;
    w.hovered.weak_bg_fill = CONTROL_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0f32, Color32::from_rgb(0x3a, 0x41, 0x50));
    w.hovered.fg_stroke = Stroke::new(1.0f32, Color32::WHITE);
    w.active.bg_fill = ACCENT_DIM;
    w.active.weak_bg_fill = ACCENT_DIM;
    w.active.bg_stroke = Stroke::new(1.0f32, ACCENT);
    w.active.fg_stroke = Stroke::new(1.0f32, Color32::WHITE);
    w.open = w.hovered;

    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 8.0);
    s.button_padding = vec2(12.0, 6.0);
    s.interact_size.y = 30.0;
    s.slider_width = 150.0;
    s.window_margin = Margin::same(18.0);
    s.combo_width = 180.0;

    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(20.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(14.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(11.5, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        ),
    ]
    .into();
    ctx.set_style(style);
}

/// A rounded card used to group controls in side panels.
pub fn card<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    card_with_header(ui, title, |_| {}, add)
}

/// A rounded card with an optional right-side header area (badges, reset button, etc.).
pub fn card_with_header<R>(
    ui: &mut egui::Ui,
    title: &str,
    header_extra: impl FnOnce(&mut egui::Ui),
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::Frame::none()
        .fill(SURFACE)
        .rounding(Rounding::same(12.0))
        .stroke(Stroke::new(1.0f32, BORDER))
        .inner_margin(Margin::same(14.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(title.to_uppercase())
                        .small()
                        .strong()
                        .color(MUTED),
                );
                header_extra(ui);
            });
            ui.add_space(2.0);
            add(ui)
        })
        .inner
}

/// The emerald call-to-action button.
pub fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(text).strong().color(BG))
            .fill(ACCENT)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(8.0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_font_spec_has_dirs_and_candidates() {
        let (dirs, text, _symbols, _depth) = platform_font_spec();
        assert!(!dirs.is_empty());
        assert!(!text.is_empty());
    }

    #[test]
    fn find_font_in_dir_searches_nested_directories() {
        let root =
            std::env::temp_dir().join(format!("groundwork_font_probe_{}", std::process::id()));
        let nested = root.join("truetype").join("dejavu");
        std::fs::create_dir_all(&nested).unwrap();
        let file = nested.join("DejaVuSans.ttf");
        std::fs::write(&file, b"fake").unwrap();

        assert_eq!(find_font_in_dir(&root, "DejaVuSans.ttf", 0), None);
        assert_eq!(find_font_in_dir(&root, "DejaVuSans.ttf", 3), Some(file));
        let ci = find_font_in_dir(&root, "dejavusans.ttf", 3).expect("case-insensitive match");
        assert_eq!(std::fs::read(ci).unwrap(), b"fake");

        let _ = std::fs::remove_dir_all(&root);
    }
}
