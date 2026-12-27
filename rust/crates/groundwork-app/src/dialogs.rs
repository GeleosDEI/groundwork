//! Modal dialogs: new world, export, and confirming lost changes.

use crate::icons::{self, Icon};
use crate::theme;
use crate::widgets::{self, terrain_picker};
use eframe::egui::{self, vec2, RichText};
use groundwork_core::custom::DEFAULT_OBJECT_SPARSITY;
use groundwork_core::generate::GenerateOptions;
use groundwork_core::layers::{OverlayPattern, OverlayStyle};
use groundwork_core::{
    BlockSpec, CustomLayer, CustomObject, CustomObjectLayer, CustomTerrain, DimensionKind,
    EdgeShape, GroundCoverLayer, MaterialMode, MaterialRow, MixedMaterial, PlantEntry,
    PlantSpecies, PlantsLayer, Terrain,
};
use groundwork_export::{ImportOptions, McVersion, MergeOptions, Outside, ReadOnlyMode};
use std::path::{Path, PathBuf};

pub enum Dialog {
    NewWorld(NewWorldForm),
    World,
    Export(ExportForm),
    ImportMinecraft(ImportMcForm),
    MergeMinecraft(MergeMcForm),
    ImportHeightMap(HeightMapForm),
    Confirm(PendingAction),
    CustomTerrain(CustomTerrainForm),
    CustomObjectLayer(CustomObjectLayerForm),
    GroundCoverLayer(GroundCoverLayerForm),
    PlantsLayer(PlantsLayerForm),
}

#[derive(Debug, Clone)]
pub enum PendingAction {
    New,
    Open,
    ImportMinecraft,
    ImportHeightMap(Box<HeightMapForm>),
    Quit,
}

pub enum Outcome<T> {
    Open,
    Cancel,
    Accept(T),
}

/// Outcome returned by create/edit/delete modal dialogs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrudOutcome {
    Open,
    Cancel,
    Save,
    Delete,
}

/// Shows `add` in a centred, non-collapsible window over a dimmed backdrop.
pub fn modal<R>(
    ctx: &egui::Context,
    title: &str,
    width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    draw_backdrop(ctx);
    egui::Window::new(RichText::new(title).heading().strong())
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([width, 0.0])
        .show(ctx, add)
        .and_then(|r| r.inner)
}

/// Like [`modal`], with a window title-bar close button wired to `open`.
pub fn modal_closable<R>(
    ctx: &egui::Context,
    title: &str,
    width: f32,
    open: &mut bool,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    draw_backdrop(ctx);
    egui::Window::new(RichText::new(title).heading().strong())
        .open(open)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([width, 0.0])
        .show(ctx, add)
        .and_then(|r| r.inner)
}

fn draw_backdrop(ctx: &egui::Context) {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("modal_backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            ui.painter()
                .rect_filled(screen, 0.0, egui::Color32::from_black_alpha(150));
            ui.allocate_rect(screen, egui::Sense::click());
        });
}

/// Replaces characters that are invalid in file or directory names across
/// Windows, macOS, and Linux, falling back to `"world"` when blank.
pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned.chars().all(|c| c == '.') {
        "world".to_owned()
    } else {
        cleaned
    }
}

// ------------------------------------------------------------- new world --

#[derive(Debug, Clone)]
pub struct NewWorldForm {
    pub name: String,
    pub width: u32,
    pub length: u32,
    pub seed: String,
    pub base_height: f32,
    pub water_level: i32,
    pub hilliness: f32,
    pub feature_size: f32,
    pub terrain: Terrain,
    pub terrain_filter: String,
    pub beaches: bool,
}

impl Default for NewWorldForm {
    fn default() -> Self {
        let mut form = NewWorldForm {
            name: "New World".into(),
            width: 6,
            length: 6,
            seed: String::new(),
            base_height: 0.0,
            water_level: 0,
            hilliness: 0.0,
            feature_size: 0.0,
            terrain: Terrain::Grass,
            terrain_filter: String::new(),
            beaches: true,
        };
        form.preset(PRESETS[0]);
        form
    }
}

#[derive(Clone, Copy)]
struct Preset {
    name: &'static str,
    icon: Icon,
    base: f32,
    water: i32,
    hills: f32,
    feature: f32,
}

const PRESETS: [Preset; 4] = [
    Preset {
        name: "Islands",
        icon: Icon::PresetIslands,
        base: 56.0,
        water: 62,
        hills: 22.0,
        feature: 260.0,
    },
    Preset {
        name: "Continent",
        icon: Icon::PresetContinent,
        base: 74.0,
        water: 62,
        hills: 28.0,
        feature: 600.0,
    },
    Preset {
        name: "Mountains",
        icon: Icon::PresetMountains,
        base: 96.0,
        water: 62,
        hills: 70.0,
        feature: 320.0,
    },
    Preset {
        name: "Flat",
        icon: Icon::PresetFlat,
        base: 64.0,
        water: 62,
        hills: 0.0,
        feature: 200.0,
    },
];

/// Minecraft turns text seeds into numbers with Java's `String.hashCode`.
fn java_string_hash(s: &str) -> i32 {
    s.encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

impl NewWorldForm {
    fn preset(&mut self, p: Preset) {
        self.base_height = p.base;
        self.water_level = p.water;
        self.hilliness = p.hills;
        self.feature_size = p.feature;
    }

    fn matches(&self, p: &Preset) -> bool {
        self.base_height == p.base
            && self.water_level == p.water
            && self.hilliness == p.hills
            && self.feature_size == p.feature
    }

    pub fn options(&self) -> GenerateOptions {
        let seed_text = self.seed.trim();
        let seed = if seed_text.is_empty() {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64)
        } else if let Ok(n) = seed_text.parse::<i64>() {
            n as u64
        } else {
            java_string_hash(seed_text) as i64 as u64
        };
        GenerateOptions {
            kind: DimensionKind::Overworld,
            width_tiles: self.width,
            length_tiles: self.length,
            base_height: self.base_height,
            water_level: self.water_level,
            hilliness: self.hilliness,
            feature_size: self.feature_size,
            terrain: self.terrain,
            beaches: self.beaches,
            seed,
            ..GenerateOptions::default()
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        let mut outcome = Outcome::Open;
        modal(ctx, "New world", 460.0, |ui| {
            ui.label(
                RichText::new("Pick a starting landscape. You can sculpt everything afterwards.")
                    .color(theme::MUTED),
            );
            ui.add_space(6.0);
            ui.columns(PRESETS.len(), |cols| {
                for (col, preset) in cols.iter_mut().zip(PRESETS) {
                    let selected = self.matches(&preset);
                    let size = egui::vec2(col.available_width(), 58.0);
                    if icons::preset_card_button(col, preset.icon, preset.name, selected, size)
                        .clicked()
                    {
                        self.preset(preset);
                    }
                }
            });
            ui.add_space(8.0);
            egui::Grid::new("new_world_grid")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY));
                    ui.end_row();
                    ui.label("Size");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.width)
                                .range(1..=8000)
                                .suffix(" tiles"),
                        );
                        ui.label("×");
                        ui.add(
                            egui::DragValue::new(&mut self.length)
                                .range(1..=8000)
                                .suffix(" tiles"),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{}×{} blocks",
                                self.width * 128,
                                self.length * 128
                            ))
                            .small()
                            .color(theme::MUTED),
                        );
                    });
                    ui.end_row();
                    ui.label("Seed");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.seed)
                            .hint_text("random")
                            .desired_width(f32::INFINITY),
                    );
                    ui.end_row();
                    ui.label("Land height");
                    ui.add(egui::Slider::new(&mut self.base_height, -32.0..=200.0).step_by(1.0));
                    ui.end_row();
                    ui.label("Sea level");
                    ui.add(egui::Slider::new(&mut self.water_level, -64..=200));
                    ui.end_row();
                    ui.label("Hilliness");
                    ui.add(
                        egui::Slider::new(&mut self.hilliness, 0.0..=120.0)
                            .step_by(1.0)
                            .suffix(" blocks"),
                    );
                    ui.end_row();
                    ui.label("Hill size");
                    ui.add(
                        egui::Slider::new(&mut self.feature_size, 40.0..=1200.0)
                            .step_by(10.0)
                            .suffix(" blocks"),
                    );
                    ui.end_row();
                    ui.label("Beaches");
                    ui.checkbox(&mut self.beaches, "Around the water line");
                    ui.end_row();
                });
            ui.add_space(4.0);
            ui.label(RichText::new("Ground").color(theme::MUTED));
            terrain_picker(
                ui,
                "new_world_terrain",
                &mut self.terrain,
                &mut self.terrain_filter,
                140.0,
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "Create world").clicked() {
                    outcome = Outcome::Accept(());
                }
                if ui.button("Cancel").clicked() {
                    outcome = Outcome::Cancel;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            outcome = Outcome::Cancel;
        }
        outcome
    }
}

// ------------------------------------------------------------ height map --

#[derive(Debug, Clone)]
pub struct HeightMapForm {
    pub path: String,
    pub low: f32,
    pub high: f32,
    pub scale: f32,
    pub water_level: i32,
    pub terrain: Terrain,
    pub terrain_filter: String,
    /// Start a new world rather than adding to the open one.
    pub new_world: bool,
    /// Whether a world is open (otherwise the import always starts one).
    pub world_open: bool,
}

impl HeightMapForm {
    pub fn new(world_open: bool) -> Self {
        HeightMapForm {
            path: String::new(),
            low: -64.0,
            high: 319.0,
            scale: 1.0,
            water_level: 62,
            terrain: Terrain::Grass,
            terrain_filter: String::new(),
            new_world: !world_open,
            world_open,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        let mut outcome = Outcome::Open;
        modal(ctx, "Import height map", 460.0, |ui| {
            ui.label(
                RichText::new("A greyscale PNG (8 or 16 bit): black becomes the low height, white the high one.")
                    .color(theme::MUTED),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.path)
                        .hint_text("height map .png")
                        .desired_width(ui.available_width() - 90.0),
                );
                if ui.button("Browse…").clicked() {
                    let mut picker = rfd::FileDialog::new().add_filter("PNG image", &["png"]);
                    if let Some(dir) = existing_dir_hint(&self.path) {
                        picker = picker.set_directory(dir);
                    }
                    if let Some(file) = picker.pick_file() {
                        self.path = file.display().to_string();
                    }
                }
            });
            egui::Grid::new("height_map_grid")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| {
                    ui.label("Black");
                    ui.add(
                        egui::Slider::new(&mut self.low, -64.0..=319.0)
                            .step_by(1.0)
                            .prefix("y = "),
                    );
                    ui.end_row();
                    ui.label("White");
                    ui.add(
                        egui::Slider::new(&mut self.high, -64.0..=319.0)
                            .step_by(1.0)
                            .prefix("y = "),
                    );
                    ui.end_row();
                    ui.label("Scale");
                    ui.add(
                        egui::DragValue::new(&mut self.scale)
                            .range(0.25..=16.0)
                            .speed(0.05)
                            .suffix(" blocks per pixel"),
                    );
                    ui.end_row();
                    ui.label("Sea level");
                    ui.add(egui::Slider::new(&mut self.water_level, -64..=319));
                    ui.end_row();
                });
            ui.horizontal(|ui| {
                if ui.small_button("Full height (−64…319)").clicked() {
                    (self.low, self.high) = (-64.0, 319.0);
                }
                if ui.small_button("8-bit levels (0…255)").clicked() {
                    (self.low, self.high) = (0.0, 255.0);
                }
            });
            if self.world_open {
                ui.checkbox(
                    &mut self.new_world,
                    "Start a new world (otherwise added to this one)",
                );
            }
            ui.label(RichText::new("Ground for new areas").color(theme::MUTED));
            terrain_picker(
                ui,
                "height_map_terrain",
                &mut self.terrain,
                &mut self.terrain_filter,
                120.0,
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ready = !self.path.trim().is_empty();
                if ui
                    .add_enabled_ui(ready, |ui| theme::primary_button(ui, "Import"))
                    .inner
                    .clicked()
                {
                    outcome = Outcome::Accept(());
                }
                if ui.button("Cancel").clicked() {
                    outcome = Outcome::Cancel;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            outcome = Outcome::Cancel;
        }
        outcome
    }
}

// --------------------------------------------------------------- export --

#[derive(Clone)]
pub struct ExportForm {
    pub path: String,
    pub outside: Outside,
    pub overwrite: bool,
    pub version: McVersion,
    pub cpu: CpuUse,
}

/// How hard an export works the processor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuUse {
    Gentle,
    Balanced,
    Full,
}

impl CpuUse {
    pub fn threads(self) -> usize {
        match self {
            CpuUse::Gentle => 2,
            CpuUse::Balanced => groundwork_export::balanced_threads(),
            CpuUse::Full => groundwork_export::all_threads(),
        }
    }
}

/// Returns the closest existing directory for a user-supplied path, used to
/// seed native file pickers with a sensible starting folder.
fn existing_dir_hint(path: &str) -> Option<PathBuf> {
    let p = Path::new(path.trim());
    if p.is_dir() {
        Some(p.to_path_buf())
    } else {
        p.parent().filter(|d| d.is_dir()).map(Path::to_path_buf)
    }
}

/// Candidate Minecraft Java Edition `saves` directories for a given target OS.
fn minecraft_saves_candidates(
    os: &str,
    appdata: Option<&Path>,
    home: Option<&Path>,
    xdg_data_home: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    match os {
        "windows" => {
            if let Some(a) = appdata {
                dirs.push(a.join(".minecraft").join("saves"));
            }
        }
        "macos" => {
            if let Some(h) = home {
                dirs.push(
                    h.join("Library")
                        .join("Application Support")
                        .join("minecraft")
                        .join("saves"),
                );
            }
        }
        _ => {
            // Standard official Linux launcher location.
            if let Some(h) = home {
                dirs.push(h.join(".minecraft").join("saves"));
            }
            // XDG-compliant launchers / custom XDG_DATA_HOME setups.
            if let Some(xdg) = xdg_data_home.filter(|p| !p.as_os_str().is_empty()) {
                dirs.push(xdg.join(".minecraft").join("saves"));
                dirs.push(xdg.join("minecraft").join("saves"));
            } else if let Some(h) = home {
                dirs.push(
                    h.join(".local")
                        .join("share")
                        .join("minecraft")
                        .join("saves"),
                );
            }
        }
    }
    dirs
}

/// Picks the default parent folder for Minecraft exports: the first existing
/// platform Minecraft `saves` folder, or the user's Documents/home directory.
fn default_export_base_dir() -> PathBuf {
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let xdg_data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);

    let candidates = minecraft_saves_candidates(
        std::env::consts::OS,
        appdata.as_deref(),
        home.as_deref(),
        xdg_data_home.as_deref(),
    );
    if let Some(existing) = candidates.into_iter().find(|d| d.is_dir()) {
        return existing;
    }

    if let Some(home) = home {
        let docs = home.join("Documents");
        if docs.is_dir() {
            return docs;
        }
        return home;
    }
    PathBuf::new()
}

/// Returns the best existing directory to seed a folder picker: the user's
/// current path (or its parent) if it exists, otherwise the platform Minecraft
/// saves directory.
fn browse_dir_hint(path: &str) -> Option<PathBuf> {
    existing_dir_hint(path).or_else(|| {
        let base = default_export_base_dir();
        base.is_dir().then_some(base)
    })
}

/// Shared Minecraft Java Edition version selector used by Export and Merge dialogs.
fn show_version_selector(ui: &mut egui::Ui, version: &mut McVersion) {
    ui.label("Minecraft version");
    ui.horizontal(|ui| {
        ui.selectable_value(version, McVersion::V1_21_11, "1.21.11");
        ui.selectable_value(version, McVersion::V1_21_1, "1.21.1 – 1.21.10");
    });
}

/// Shared worker thread count selector used by Export, Import, and Merge dialogs.
fn show_cpu_selector(ui: &mut egui::Ui, cpu: &mut CpuUse) {
    ui.label("Processor use");
    ui.horizontal(|ui| {
        for (option, label) in [
            (CpuUse::Gentle, "Gentle"),
            (CpuUse::Balanced, "Balanced"),
            (CpuUse::Full, "Full"),
        ] {
            ui.selectable_value(
                cpu,
                option,
                format!("{label} ({} threads)", option.threads()),
            );
        }
    });
    if *cpu == CpuUse::Full {
        ui.label(
            RichText::new(
                "Full speed keeps every core at 100% for minutes. On an unstable CPU that can crash the PC.",
            )
            .small()
            .color(theme::DANGER),
        );
    }
}

impl ExportForm {
    pub fn new(world_name: &str) -> Self {
        let safe = sanitize_filename(world_name);
        let base = default_export_base_dir();
        ExportForm {
            path: base.join(safe).display().to_string(),
            outside: Outside::Vanilla,
            overwrite: false,
            version: McVersion::default(),
            cpu: CpuUse::Balanced,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        let mut outcome = Outcome::Open;
        modal(ctx, "Export to Minecraft", 460.0, |ui| {
            ui.label(
                RichText::new("Writes a playable Minecraft Java Edition save.").color(theme::MUTED),
            );
            ui.add_space(6.0);
            ui.label("Save folder");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.path)
                        .desired_width(ui.available_width() - 90.0),
                );
                if ui.button("Browse…").clicked() {
                    let mut picker =
                        rfd::FileDialog::new().set_title("Choose an empty folder for the world");
                    if let Some(dir) = browse_dir_hint(&self.path) {
                        picker = picker.set_directory(dir);
                    }
                    if let Some(dir) = picker.pick_folder() {
                        self.path = dir.display().to_string();
                    }
                }
            });
            ui.add_space(4.0);
            show_version_selector(ui, &mut self.version);
            ui.label("Beyond the painted area");
            ui.horizontal(|ui| {
                for (outside, icon, label) in [
                    (Outside::Vanilla, Icon::OutsideVanilla, "Minecraft terrain"),
                    (Outside::Ocean, Icon::OutsideOcean, "Endless ocean"),
                    (Outside::Void, Icon::Void, "Void"),
                ] {
                    if icons::icon_selectable(ui, self.outside == outside, icon, None, label)
                        .clicked()
                    {
                        self.outside = outside;
                    }
                }
            });
            show_cpu_selector(ui, &mut self.cpu);
            ui.checkbox(
                &mut self.overwrite,
                "Replace a world that's already in this folder",
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ready = !self.path.trim().is_empty();
                if ui
                    .add_enabled_ui(ready, |ui| theme::primary_button(ui, "Export"))
                    .inner
                    .clicked()
                {
                    outcome = Outcome::Accept(());
                }
                if ui.button("Cancel").clicked() {
                    outcome = Outcome::Cancel;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            outcome = Outcome::Cancel;
        }
        outcome
    }
}

// ------------------------------------------------------ import minecraft --

/// Form state for importing an existing Minecraft Java Edition 1.21 save.
#[derive(Debug, Clone)]
pub struct ImportMcForm {
    pub path: String,
    pub read_only: ReadOnlyMode,
    pub cpu: CpuUse,
}

impl Default for ImportMcForm {
    fn default() -> Self {
        Self::new()
    }
}

impl ImportMcForm {
    pub fn new() -> Self {
        ImportMcForm {
            path: String::new(),
            read_only: ReadOnlyMode::ManMade,
            cpu: CpuUse::Balanced,
        }
    }

    /// Converts form state into [`ImportOptions`] for `groundwork_export`.
    pub fn to_options(&self) -> ImportOptions {
        ImportOptions {
            read_only: self.read_only,
            threads: Some(self.cpu.threads()),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        let mut outcome = Outcome::Open;
        modal(ctx, "Import Minecraft map", 480.0, |ui| {
            ui.label(
                RichText::new(
                    "Loads terrain, water, and biomes from a Minecraft Java Edition 1.21 save.",
                )
                .color(theme::MUTED),
            );
            ui.add_space(6.0);
            ui.label("Save folder");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.path)
                        .hint_text("Minecraft save folder (containing level.dat)")
                        .desired_width(ui.available_width() - 90.0),
                );
                if ui.button("Browse…").clicked() {
                    let mut picker =
                        rfd::FileDialog::new().set_title("Choose a Minecraft save folder");
                    if let Some(dir) = browse_dir_hint(&self.path) {
                        picker = picker.set_directory(dir);
                    }
                    if let Some(dir) = picker.pick_folder() {
                        self.path = dir.display().to_string();
                    }
                }
            });
            ui.add_space(6.0);
            ui.label("Protect chunks with Read-Only layer");
            for (mode, label) in [
                (ReadOnlyMode::ManMade, "Man-made chunks (recommended)"),
                (ReadOnlyMode::ManMadeAboveGround, "Man-made above ground"),
                (ReadOnlyMode::All, "All chunks"),
                (ReadOnlyMode::None, "None"),
            ] {
                ui.radio_value(&mut self.read_only, mode, label);
            }
            ui.add_space(4.0);
            show_cpu_selector(ui, &mut self.cpu);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ready = !self.path.trim().is_empty();
                if ui
                    .add_enabled_ui(ready, |ui| theme::primary_button(ui, "Import"))
                    .inner
                    .clicked()
                {
                    outcome = Outcome::Accept(());
                }
                if ui.button("Cancel").clicked() {
                    outcome = Outcome::Cancel;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            outcome = Outcome::Cancel;
        }
        outcome
    }
}

// ------------------------------------------------------- merge minecraft --

/// Form state for non-destructively merging edits into an existing Minecraft save.
#[derive(Debug, Clone)]
pub struct MergeMcForm {
    pub path: String,
    pub backup: bool,
    pub replace_chunks: bool,
    pub merge_surface: bool,
    pub merge_underground: bool,
    pub merge_biomes: bool,
    pub clear_trees: bool,
    pub clear_man_made_above_ground: bool,
    pub surface_depth: i32,
    pub version: McVersion,
    pub cpu: CpuUse,
}

impl MergeMcForm {
    pub fn new(imported_from: Option<&Path>) -> Self {
        let path = match imported_from {
            Some(p) => p.display().to_string(),
            None => default_export_base_dir().display().to_string(),
        };
        let defaults = MergeOptions::default();
        MergeMcForm {
            path,
            backup: defaults.backup,
            replace_chunks: defaults.replace_chunks,
            merge_surface: defaults.merge_surface,
            merge_underground: defaults.merge_underground,
            merge_biomes: defaults.merge_biomes,
            clear_trees: defaults.clear_trees,
            clear_man_made_above_ground: defaults.clear_man_made_above_ground,
            surface_depth: defaults.surface_depth.clamp(1, 16),
            version: defaults.version,
            cpu: CpuUse::Balanced,
        }
    }

    /// Converts form state into [`MergeOptions`] for `groundwork_export`.
    pub fn to_options(&self) -> MergeOptions {
        MergeOptions {
            replace_chunks: self.replace_chunks,
            merge_surface: self.merge_surface,
            merge_underground: self.merge_underground,
            merge_biomes: self.merge_biomes,
            clear_trees: self.clear_trees,
            clear_man_made_above_ground: self.clear_man_made_above_ground,
            surface_depth: self.surface_depth.clamp(1, 16),
            backup: self.backup,
            version: self.version,
            threads: Some(self.cpu.threads()),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        let mut outcome = Outcome::Open;
        modal(ctx, "Merge with Minecraft map", 480.0, |ui| {
            ui.label(
                RichText::new(
                    "Merges edits into an existing Minecraft save while skipping Read-Only chunks.",
                )
                .color(theme::MUTED),
            );
            ui.add_space(6.0);
            ui.label("Target save folder");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.path)
                        .hint_text("Existing Minecraft save folder (containing level.dat)")
                        .desired_width(ui.available_width() - 90.0),
                );
                if ui.button("Browse…").clicked() {
                    let mut picker =
                        rfd::FileDialog::new().set_title("Choose target Minecraft save folder");
                    if let Some(dir) = browse_dir_hint(&self.path) {
                        picker = picker.set_directory(dir);
                    }
                    if let Some(dir) = picker.pick_folder() {
                        self.path = dir.display().to_string();
                    }
                }
            });
            ui.add_space(6.0);
            ui.checkbox(&mut self.backup, "Create backup before merging");
            ui.label(
                RichText::new(
                    "Copies level.dat and affected region files to a timestamped sibling backup folder automatically.",
                )
                .small()
                .color(theme::MUTED),
            );
            ui.add_space(4.0);
            ui.checkbox(
                &mut self.replace_chunks,
                "Replace painted chunks completely",
            );
            if !self.replace_chunks {
                egui::Frame::none()
                    .fill(theme::BG)
                    .rounding(egui::Rounding::same(8.0))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.checkbox(&mut self.merge_surface, "Merge surface terrain & water");
                        ui.checkbox(&mut self.merge_underground, "Merge underground");
                        ui.checkbox(&mut self.merge_biomes, "Merge biomes");
                        ui.checkbox(&mut self.clear_trees, "Clear existing trees & vegetation");
                        ui.checkbox(
                            &mut self.clear_man_made_above_ground,
                            "Clear man-made blocks above ground",
                        );
                        ui.horizontal(|ui| {
                            ui.label("Surface depth");
                            ui.add(
                                egui::Slider::new(&mut self.surface_depth, 1..=16)
                                    .suffix(" blocks"),
                            );
                        });
                    });
            }
            ui.add_space(4.0);
            show_version_selector(ui, &mut self.version);
            show_cpu_selector(ui, &mut self.cpu);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ready = !self.path.trim().is_empty();
                if ui
                    .add_enabled_ui(ready, |ui| theme::primary_button(ui, "Merge"))
                    .inner
                    .clicked()
                {
                    outcome = Outcome::Accept(());
                }
                if ui.button("Cancel").clicked() {
                    outcome = Outcome::Cancel;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            outcome = Outcome::Cancel;
        }
        outcome
    }
}

// -------------------------------------------------------------- confirm --

pub fn confirm_discard(ctx: &egui::Context, action: &PendingAction) -> Outcome<bool> {
    let mut outcome = Outcome::Open;
    let verb = match action {
        PendingAction::New => "start a new world",
        PendingAction::Open => "open another world",
        PendingAction::ImportMinecraft => "import a Minecraft world",
        PendingAction::ImportHeightMap(_) => "import a height map as a new world",
        PendingAction::Quit => "quit",
    };
    modal(ctx, "Unsaved changes", 380.0, |ui| {
        ui.label(format!(
            "This world has changes that aren't saved. Save them before you {verb}?"
        ));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if theme::primary_button(ui, "Save").clicked() {
                outcome = Outcome::Accept(true);
            }
            if ui
                .add(egui::Button::new(
                    RichText::new("Don't save").color(theme::DANGER),
                ))
                .clicked()
            {
                outcome = Outcome::Accept(false);
            }
            if ui.button("Cancel").clicked() {
                outcome = Outcome::Cancel;
            }
        });
    });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        outcome = Outcome::Cancel;
    }
    outcome
}

// --------------------------------------------------- custom shared widgets --

/// Returns the first unused custom terrain slot in `1..=96`, or `None` if all slots are occupied.
pub fn first_unused_custom_terrain_slot(existing: &[CustomTerrain]) -> Option<u8> {
    (1..=96).find(|&slot| !existing.iter().any(|t| t.slot == slot))
}

/// Generates a unique slug identifier for a new custom layer from its display name.
pub fn generate_custom_layer_id(name: &str, existing: &[CustomLayer]) -> String {
    let mut base = String::new();
    let mut prev_underscore = false;
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            base.push(c.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !base.is_empty() {
            base.push('_');
            prev_underscore = true;
        }
    }
    let base = base.trim_end_matches('_');
    let base = if base.is_empty() { "layer" } else { base };

    if !existing.iter().any(|l| l.id() == base) {
        return base.to_owned();
    }
    for n in 2u32.. {
        let candidate = format!("{base}_{n}");
        if !existing.iter().any(|l| l.id() == candidate) {
            return candidate;
        }
    }
    unreachable!()
}

/// Validates a [`MixedMaterial`] form before saving.
pub fn validate_mixed_material(material: &MixedMaterial) -> Result<(), String> {
    let valid_rows: Vec<&MaterialRow> = material
        .rows
        .iter()
        .filter(|r| !r.block.trim().is_empty())
        .collect();
    if valid_rows.is_empty() {
        return Err("Add at least one block ID (e.g. minecraft:stone).".into());
    }
    if material.mode != MaterialMode::Simple && valid_rows.iter().all(|r| r.occurrence == 0) {
        return Err("At least one block must have an occurrence weight above 0.".into());
    }
    Ok(())
}

/// Normalises block IDs and numeric ranges in a [`MixedMaterial`].
pub fn normalize_mixed_material(material: &MixedMaterial) -> MixedMaterial {
    let rows = material
        .rows
        .iter()
        .filter(|r| !r.block.trim().is_empty())
        .map(|r| MaterialRow {
            block: BlockSpec::parse(&r.block).to_string(),
            occurrence: r.occurrence.max(1),
            scale: r.scale.clamp(1.0, 256.0),
        })
        .collect();
    MixedMaterial {
        mode: material.mode,
        rows,
        layer_scale: material.layer_scale.clamp(0.5, 64.0),
    }
}

/// Reusable editor widget for [`MixedMaterial`] (mode, layer scale, and block rows).
pub fn show_mixed_material_editor(ui: &mut egui::Ui, id_salt: &str, material: &mut MixedMaterial) {
    if material.rows.is_empty() {
        material.rows.push(MaterialRow {
            block: "minecraft:stone".into(),
            occurrence: 1000,
            scale: 16.0,
        });
    }

    ui.label(RichText::new("Material mode").small().color(theme::MUTED));
    widgets::segmented(
        ui,
        &mut material.mode,
        &[
            (MaterialMode::Simple, "Simple"),
            (MaterialMode::Blobs, "Blobs"),
            (MaterialMode::Noise, "Noise"),
            (MaterialMode::Layered, "Layered"),
        ],
    );

    if material.mode == MaterialMode::Layered {
        ui.horizontal(|ui| {
            ui.label("Layer thickness");
            ui.add(
                egui::DragValue::new(&mut material.layer_scale)
                    .range(0.5..=64.0)
                    .speed(0.25)
                    .suffix(" blocks"),
            );
        });
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Blocks").small().strong().color(theme::MUTED));
        if material.mode == MaterialMode::Simple && material.rows.len() > 1 {
            ui.label(
                RichText::new("(Simple mode uses only the first block)")
                    .small()
                    .color(theme::MUTED),
            );
        }
    });

    let show_weight = material.mode != MaterialMode::Simple;
    let show_scale = material.mode == MaterialMode::Blobs;
    let mut remove_idx: Option<usize> = None;

    egui::ScrollArea::vertical()
        .id_salt((id_salt, "material_rows"))
        .max_height(175.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let row_count = material.rows.len();
            for (idx, row) in material.rows.iter_mut().enumerate() {
                ui.push_id(idx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let extra_w = (if show_weight { 74.0 } else { 0.0 })
                            + (if show_scale { 66.0 } else { 0.0 })
                            + 30.0;
                        let block_w = (ui.available_width() - extra_w).max(140.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut row.block)
                                .hint_text("minecraft:mossy_cobblestone")
                                .desired_width(block_w),
                        );
                        if show_weight {
                            ui.add_sized(
                                [68.0, 26.0],
                                egui::DragValue::new(&mut row.occurrence)
                                    .range(1..=10_000)
                                    .prefix("wt "),
                            )
                            .on_hover_text("Relative occurrence weight");
                        }
                        if show_scale {
                            ui.add_sized(
                                [60.0, 26.0],
                                egui::DragValue::new(&mut row.scale)
                                    .range(1.0..=256.0)
                                    .speed(0.5)
                                    .max_decimals(1)
                                    .prefix("sz "),
                            )
                            .on_hover_text("3D blob size in blocks");
                        }
                        if ui
                            .add_enabled_ui(row_count > 1, |ui| {
                                icons::square_icon_button(
                                    ui,
                                    Icon::Close,
                                    11.0,
                                    vec2(24.0, 24.0),
                                    6.0,
                                    false,
                                )
                            })
                            .inner
                            .on_hover_text("Remove block")
                            .clicked()
                        {
                            remove_idx = Some(idx);
                        }
                    });
                });
            }
        });

    if let Some(idx) = remove_idx {
        if material.rows.len() > 1 {
            material.rows.remove(idx);
        }
    }

    ui.add_space(2.0);
    if ui.small_button("+ Add block").clicked() {
        material.rows.push(MaterialRow {
            block: "minecraft:cobblestone".into(),
            occurrence: 500,
            scale: 16.0,
        });
    }
}

/// Overlay pattern selector with a live map-overlay preview swatch.
fn show_overlay_pattern_editor(ui: &mut egui::Ui, pattern: &mut OverlayPattern, colour: [u8; 3]) {
    ui.label(RichText::new("Overlay pattern").small().color(theme::MUTED));
    widgets::segmented(
        ui,
        pattern,
        &[
            (OverlayPattern::Stipple, "Stipple"),
            (OverlayPattern::DiagonalHatch, "Hatch"),
            (OverlayPattern::CrossHatch, "Cross"),
            (OverlayPattern::SolidTint, "Tint"),
        ],
    );
    widgets::overlay_legend(
        ui,
        OverlayStyle {
            colour,
            pattern: *pattern,
        },
    );
}

fn show_crud_footer(
    ui: &mut egui::Ui,
    validation_error: Option<&str>,
    is_editing: bool,
) -> CrudOutcome {
    if let Some(err) = validation_error {
        ui.label(RichText::new(err).small().color(theme::DANGER));
    }
    ui.add_space(8.0);
    let mut outcome = CrudOutcome::Open;
    ui.horizontal(|ui| {
        let ready = validation_error.is_none();
        if ui
            .add_enabled_ui(ready, |ui| theme::primary_button(ui, "Save"))
            .inner
            .clicked()
        {
            outcome = CrudOutcome::Save;
        }
        if ui.button("Cancel").clicked() {
            outcome = CrudOutcome::Cancel;
        }
        if is_editing {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(
                        RichText::new("Delete").color(theme::DANGER),
                    ))
                    .clicked()
                {
                    outcome = CrudOutcome::Delete;
                }
            });
        }
    });
    outcome
}

// -------------------------------------------------------- custom terrain --

#[derive(Debug, Clone)]
pub struct CustomTerrainForm {
    /// Existing custom terrain slot (`1..=96`), or `None` when creating a new one.
    pub editing_slot: Option<u8>,
    pub name: String,
    pub colour: [u8; 3],
    pub material: MixedMaterial,
    pub default_biome: u8,
}

impl CustomTerrainForm {
    /// Creates a new custom terrain form prefilled for `next_slot`.
    pub fn new_for_slot(next_slot: u8) -> Self {
        const PALETTE: [[u8; 3]; 8] = [
            [0x7c, 0x9a, 0x5c],
            [0xb8, 0x73, 0x4b],
            [0x6b, 0x8b, 0xa4],
            [0xa0, 0x6c, 0x8c],
            [0xc9, 0xa8, 0x52],
            [0x5c, 0xa4, 0x93],
            [0x8f, 0x8a, 0x82],
            [0xc0, 0x62, 0x54],
        ];
        let colour = PALETTE[usize::from(next_slot.saturating_sub(1)) % PALETTE.len()];
        CustomTerrainForm {
            editing_slot: None,
            name: format!("Custom Terrain {next_slot}"),
            colour,
            material: MixedMaterial::simple("minecraft:mossy_cobblestone"),
            default_biome: 1,
        }
    }

    pub fn from_existing(terrain: &CustomTerrain) -> Self {
        CustomTerrainForm {
            editing_slot: Some(terrain.slot),
            name: terrain.name.clone(),
            colour: terrain.colour,
            material: terrain.material.clone(),
            default_biome: terrain.default_biome,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Enter a name for this custom terrain.".into());
        }
        validate_mixed_material(&self.material)
    }

    pub fn to_custom_terrain(&self, slot: u8) -> Result<CustomTerrain, String> {
        self.validate()?;
        if !(1..=96).contains(&slot) {
            return Err(format!("Custom terrain slot {slot} is outside 1..=96."));
        }
        Ok(CustomTerrain {
            slot,
            name: self.name.trim().to_owned(),
            colour: self.colour,
            material: normalize_mixed_material(&self.material),
            default_biome: self.default_biome,
        })
    }

    pub fn show(&mut self, ctx: &egui::Context) -> CrudOutcome {
        let mut outcome = CrudOutcome::Open;
        let title = match self.editing_slot {
            Some(slot) => format!("Edit custom terrain #{slot}"),
            None => "New custom terrain".to_owned(),
        };
        modal(ctx, &title, 480.0, |ui| {
            egui::Grid::new("custom_terrain_header")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY));
                    ui.end_row();
                    ui.label("Map colour");
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(&mut self.colour);
                        ui.label(
                            RichText::new(format!(
                                "#{:02X}{:02X}{:02X}",
                                self.colour[0], self.colour[1], self.colour[2]
                            ))
                            .small()
                            .color(theme::MUTED),
                        );
                    });
                    ui.end_row();
                });

            ui.add_space(6.0);
            show_mixed_material_editor(ui, "custom_terrain", &mut self.material);

            let err = self.validate().err();
            outcome = show_crud_footer(ui, err.as_deref(), self.editing_slot.is_some());
        });
        if outcome == CrudOutcome::Open
            && !ctx.memory(|m| m.any_popup_open())
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            outcome = CrudOutcome::Cancel;
        }
        outcome
    }
}

// --------------------------------------------------- custom object layer --

#[derive(Debug, Clone)]
pub struct CustomObjectLayerForm {
    pub editing_id: Option<String>,
    pub name: String,
    pub colour: [u8; 3],
    pub pattern: OverlayPattern,
    pub sparsity: u32,
    pub objects: Vec<CustomObject>,
    /// File import errors collected during dialog interaction for `App` to show as toasts.
    pub import_errors: Vec<String>,
}

impl Default for CustomObjectLayerForm {
    fn default() -> Self {
        CustomObjectLayerForm {
            editing_id: None,
            name: "Custom Objects".into(),
            colour: [0x38, 0xb2, 0xac],
            pattern: OverlayPattern::Stipple,
            sparsity: DEFAULT_OBJECT_SPARSITY,
            objects: Vec::new(),
            import_errors: Vec::new(),
        }
    }
}

impl CustomObjectLayerForm {
    pub fn from_existing(layer: &CustomObjectLayer) -> Self {
        CustomObjectLayerForm {
            editing_id: Some(layer.id.clone()),
            name: layer.name.clone(),
            colour: layer.colour,
            pattern: layer.pattern,
            sparsity: layer.sparsity,
            objects: layer.objects.clone(),
            import_errors: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Enter a name for this custom object layer.".into());
        }
        Ok(())
    }

    pub fn to_custom_layer(&self, id: String) -> Result<CustomLayer, String> {
        self.validate()?;
        Ok(CustomLayer::Objects(CustomObjectLayer {
            id,
            name: self.name.trim().to_owned(),
            colour: self.colour,
            pattern: self.pattern,
            objects: self.objects.clone(),
            sparsity: self.sparsity.max(1),
        }))
    }

    pub fn show(&mut self, ctx: &egui::Context) -> CrudOutcome {
        let mut outcome = CrudOutcome::Open;
        let title = if self.editing_id.is_some() {
            "Edit custom object layer"
        } else {
            "New custom object layer"
        };
        modal(ctx, title, 540.0, |ui| {
            egui::Grid::new("custom_obj_header")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY));
                    ui.end_row();
                    ui.label("Colour");
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(&mut self.colour);
                        ui.label(
                            RichText::new(format!(
                                "#{:02X}{:02X}{:02X}",
                                self.colour[0], self.colour[1], self.colour[2]
                            ))
                            .small()
                            .color(theme::MUTED),
                        );
                    });
                    ui.end_row();
                    ui.label("Sparsity");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.sparsity)
                                .range(1..=100_000)
                                .speed(10.0),
                        );
                        ui.label(
                            RichText::new("Higher = sparser (1280 matches built-in forests)")
                                .small()
                                .color(theme::MUTED),
                        );
                    });
                    ui.end_row();
                });

            ui.add_space(4.0);
            show_overlay_pattern_editor(ui, &mut self.pattern, self.colour);

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("OBJECTS ({})", self.objects.len()))
                        .small()
                        .strong()
                        .color(theme::MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::icon_button(ui, Icon::Open, "Import files…", false)
                        .on_hover_text("Import .nbt, .schem, .schematic, .bo2, or .bo3 structures")
                        .clicked()
                    {
                        if let Some(paths) = rfd::FileDialog::new()
                            .add_filter(
                                "Custom objects",
                                &["nbt", "schem", "schematic", "bo2", "bo3"],
                            )
                            .pick_files()
                        {
                            for path in paths {
                                match CustomObject::load_file(&path) {
                                    Ok(obj) => self.objects.push(obj),
                                    Err(e) => {
                                        let fname = path
                                            .file_name()
                                            .map(|n| n.to_string_lossy().into_owned())
                                            .unwrap_or_else(|| path.display().to_string());
                                        self.import_errors
                                            .push(format!("Couldn't import {fname}: {e}"));
                                    }
                                }
                            }
                        }
                    }
                });
            });

            let mut remove_idx: Option<usize> = None;
            egui::ScrollArea::vertical()
                .id_salt("custom_objects_list")
                .max_height(240.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if self.objects.is_empty() {
                        ui.label(
                            RichText::new(
                                "No objects yet. Click Import files… to add .nbt, .schem, .schematic, .bo2, or .bo3 files.",
                            )
                            .small()
                            .color(theme::MUTED),
                        );
                    }
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (idx, obj) in self.objects.iter_mut().enumerate() {
                        ui.push_id(idx, |ui| {
                            egui::Frame::none()
                                .fill(theme::BG)
                                .rounding(egui::Rounding::same(8.0))
                                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&obj.name).strong());
                                        let [w, h, l] = obj.dimensions;
                                        ui.label(
                                            RichText::new(format!(
                                                "{w}×{h}×{l} · {} blocks",
                                                obj.blocks.len()
                                            ))
                                            .small()
                                            .color(theme::MUTED),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if icons::square_icon_button(
                                                    ui,
                                                    Icon::Close,
                                                    11.0,
                                                    vec2(22.0, 22.0),
                                                    5.0,
                                                    false,
                                                )
                                                .on_hover_text("Remove object")
                                                .clicked()
                                                {
                                                    remove_idx = Some(idx);
                                                }
                                            },
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Freq").small().color(theme::MUTED));
                                        ui.add(
                                            egui::DragValue::new(&mut obj.frequency)
                                                .range(1..=10_000),
                                        );
                                        ui.checkbox(&mut obj.random_rotation, "Random rotation");
                                        ui.checkbox(&mut obj.random_mirror, "Random mirror");
                                    });
                                    ui.horizontal(|ui| {
                                        ui.checkbox(&mut obj.place_on_land, "Land");
                                        ui.checkbox(&mut obj.place_on_water, "Water");
                                        ui.checkbox(&mut obj.extend_foundation, "Extend foundation");
                                    });
                                });
                        });
                    }
                });

            if let Some(idx) = remove_idx {
                self.objects.remove(idx);
            }

            let err = self.validate().err();
            outcome = show_crud_footer(ui, err.as_deref(), self.editing_id.is_some());
        });
        if outcome == CrudOutcome::Open
            && !ctx.memory(|m| m.any_popup_open())
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            outcome = CrudOutcome::Cancel;
        }
        outcome
    }
}

// --------------------------------------------------- ground cover layer --

#[derive(Debug, Clone)]
pub struct GroundCoverLayerForm {
    pub editing_id: Option<String>,
    pub name: String,
    pub colour: [u8; 3],
    pub pattern: OverlayPattern,
    pub material: MixedMaterial,
    pub thickness: i32,
    pub edge_shape: EdgeShape,
    pub edge_width: u32,
}

impl Default for GroundCoverLayerForm {
    fn default() -> Self {
        GroundCoverLayerForm {
            editing_id: None,
            name: "Ground Cover".into(),
            colour: [0xa3, 0xe6, 0x35],
            pattern: OverlayPattern::SolidTint,
            material: MixedMaterial::simple("minecraft:moss_block"),
            thickness: 1,
            edge_shape: EdgeShape::Smooth,
            edge_width: 2,
        }
    }
}

impl GroundCoverLayerForm {
    pub fn from_existing(layer: &GroundCoverLayer) -> Self {
        GroundCoverLayerForm {
            editing_id: Some(layer.id.clone()),
            name: layer.name.clone(),
            colour: layer.colour,
            pattern: layer.pattern,
            material: layer.material.clone(),
            thickness: layer.thickness,
            edge_shape: layer.edge_shape,
            edge_width: layer.edge_width,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Enter a name for this ground cover layer.".into());
        }
        validate_mixed_material(&self.material)
    }

    pub fn to_custom_layer(&self, id: String) -> Result<CustomLayer, String> {
        self.validate()?;
        Ok(CustomLayer::GroundCover(GroundCoverLayer {
            id,
            name: self.name.trim().to_owned(),
            colour: self.colour,
            pattern: self.pattern,
            material: normalize_mixed_material(&self.material),
            thickness: self.thickness.clamp(-16, 32),
            edge_shape: self.edge_shape,
            edge_width: self.edge_width.min(16),
        }))
    }

    pub fn show(&mut self, ctx: &egui::Context) -> CrudOutcome {
        let mut outcome = CrudOutcome::Open;
        let title = if self.editing_id.is_some() {
            "Edit ground cover layer"
        } else {
            "New ground cover layer"
        };
        modal(ctx, title, 500.0, |ui| {
            egui::Grid::new("ground_cover_header")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY));
                    ui.end_row();
                    ui.label("Colour");
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(&mut self.colour);
                        ui.label(
                            RichText::new(format!(
                                "#{:02X}{:02X}{:02X}",
                                self.colour[0], self.colour[1], self.colour[2]
                            ))
                            .small()
                            .color(theme::MUTED),
                        );
                    });
                    ui.end_row();
                });

            ui.add_space(4.0);
            show_overlay_pattern_editor(ui, &mut self.pattern, self.colour);

            ui.add_space(6.0);
            show_mixed_material_editor(ui, "ground_cover", &mut self.material);

            ui.add_space(6.0);
            egui::Grid::new("ground_cover_shape")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Thickness");
                    ui.add(
                        egui::Slider::new(&mut self.thickness, -16..=32).suffix(" blocks"),
                    )
                    .on_hover_text(
                        "Positive values build blocks on top of terrain; negative values dig down into the terrain.",
                    );
                    ui.end_row();

                    ui.label("Edge shape");
                    widgets::segmented(
                        ui,
                        &mut self.edge_shape,
                        &[
                            (EdgeShape::Sheer, "Sheer"),
                            (EdgeShape::Linear, "Linear"),
                            (EdgeShape::Smooth, "Smooth"),
                            (EdgeShape::Rounded, "Rounded"),
                        ],
                    );
                    ui.end_row();

                    ui.label("Edge width");
                    ui.add_enabled(
                        self.edge_shape != EdgeShape::Sheer,
                        egui::Slider::new(&mut self.edge_width, 0..=16).suffix(" blocks"),
                    );
                    ui.end_row();
                });

            let err = self.validate().err();
            outcome = show_crud_footer(ui, err.as_deref(), self.editing_id.is_some());
        });
        if outcome == CrudOutcome::Open
            && !ctx.memory(|m| m.any_popup_open())
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            outcome = CrudOutcome::Cancel;
        }
        outcome
    }
}

// --------------------------------------------------------- plants layer --

#[derive(Debug, Clone)]
pub struct PlantsLayerForm {
    pub editing_id: Option<String>,
    pub name: String,
    pub colour: [u8; 3],
    pub pattern: OverlayPattern,
    pub clear_existing: bool,
    pub plants: Vec<PlantEntry>,
    pub search: String,
}

impl Default for PlantsLayerForm {
    fn default() -> Self {
        PlantsLayerForm {
            editing_id: None,
            name: "Custom Plants".into(),
            colour: [0x4a, 0xde, 0x80],
            pattern: OverlayPattern::Stipple,
            clear_existing: false,
            plants: vec![PlantEntry {
                species: PlantSpecies::ShortGrass,
                weight: 100,
                min_growth: 0,
                max_growth: 0,
            }],
            search: String::new(),
        }
    }
}

impl PlantsLayerForm {
    pub fn from_existing(layer: &PlantsLayer) -> Self {
        PlantsLayerForm {
            editing_id: Some(layer.id.clone()),
            name: layer.name.clone(),
            colour: layer.colour,
            pattern: layer.pattern,
            clear_existing: layer.clear_existing,
            plants: layer.plants.clone(),
            search: String::new(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Enter a name for this plants layer.".into());
        }
        Ok(())
    }

    pub fn to_custom_layer(&self, id: String) -> Result<CustomLayer, String> {
        self.validate()?;
        let plants = self
            .plants
            .iter()
            .map(|p| {
                let cap = p.species.max_growth();
                let min_g = p.min_growth.min(cap);
                let max_g = p.max_growth.clamp(min_g, cap);
                PlantEntry {
                    species: p.species,
                    weight: p.weight.max(1),
                    min_growth: min_g,
                    max_growth: max_g,
                }
            })
            .collect();
        Ok(CustomLayer::Plants(PlantsLayer {
            id,
            name: self.name.trim().to_owned(),
            colour: self.colour,
            pattern: self.pattern,
            plants,
            clear_existing: self.clear_existing,
        }))
    }

    pub fn show(&mut self, ctx: &egui::Context) -> CrudOutcome {
        let mut outcome = CrudOutcome::Open;
        let title = if self.editing_id.is_some() {
            "Edit custom plants layer"
        } else {
            "New custom plants layer"
        };
        modal(ctx, title, 580.0, |ui| {
            egui::Grid::new("plants_header")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY));
                    ui.end_row();
                    ui.label("Colour");
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(&mut self.colour);
                        ui.label(
                            RichText::new(format!(
                                "#{:02X}{:02X}{:02X}",
                                self.colour[0], self.colour[1], self.colour[2]
                            ))
                            .small()
                            .color(theme::MUTED),
                        );
                    });
                    ui.end_row();
                });

            ui.add_space(4.0);
            show_overlay_pattern_editor(ui, &mut self.pattern, self.colour);
            ui.checkbox(&mut self.clear_existing, "Clear existing vanilla plants");

            ui.add_space(6.0);
            let mut add_species: Option<PlantSpecies> = None;
            let mut remove_idx: Option<usize> = None;

            ui.columns(2, |cols| {
                // Left column: searchable species catalogue.
                cols[0].label(
                    RichText::new("PLANT CATALOGUE")
                        .small()
                        .strong()
                        .color(theme::MUTED),
                );
                widgets::search_box(&mut cols[0], &mut self.search, "Search species…");
                let needle = self.search.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("plant_catalogue_list")
                    .max_height(230.0)
                    .auto_shrink([false, true])
                    .show(&mut cols[0], |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let mut last_cat = "";
                        for &species in PlantSpecies::ALL {
                            if !needle.is_empty()
                                && !species.name().to_lowercase().contains(&needle)
                                && !species.category().to_lowercase().contains(&needle)
                                && !species.id().to_lowercase().contains(&needle)
                            {
                                continue;
                            }
                            if species.category() != last_cat {
                                if !last_cat.is_empty() {
                                    ui.add_space(4.0);
                                }
                                last_cat = species.category();
                                ui.label(
                                    RichText::new(last_cat.to_uppercase())
                                        .small()
                                        .strong()
                                        .color(theme::MUTED),
                                );
                            }
                            let already = self.plants.iter().any(|p| p.species == species);
                            ui.horizontal(|ui| {
                                let label = if already {
                                    RichText::new(species.name()).color(theme::MUTED)
                                } else {
                                    RichText::new(species.name())
                                };
                                ui.label(label);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add_enabled(!already, egui::Button::new("+").small())
                                            .on_hover_text(if already {
                                                "Already in layer"
                                            } else {
                                                "Add species"
                                            })
                                            .clicked()
                                        {
                                            add_species = Some(species);
                                        }
                                    },
                                );
                            });
                        }
                    });

                // Right column: selected entries with weight & growth range.
                cols[1].label(
                    RichText::new(format!("SELECTED ({})", self.plants.len()))
                        .small()
                        .strong()
                        .color(theme::MUTED),
                );
                egui::ScrollArea::vertical()
                    .id_salt("plant_selected_list")
                    .max_height(264.0)
                    .auto_shrink([false, true])
                    .show(&mut cols[1], |ui| {
                        if self.plants.is_empty() {
                            ui.label(
                                RichText::new("Add species from the catalogue on the left.")
                                    .small()
                                    .color(theme::MUTED),
                            );
                        }
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for (idx, entry) in self.plants.iter_mut().enumerate() {
                            ui.push_id(idx, |ui| {
                                egui::Frame::none()
                                    .fill(theme::BG)
                                    .rounding(egui::Rounding::same(7.0))
                                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(entry.species.name()).strong());
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if icons::square_icon_button(
                                                        ui,
                                                        Icon::Close,
                                                        10.0,
                                                        vec2(20.0, 20.0),
                                                        5.0,
                                                        false,
                                                    )
                                                    .on_hover_text("Remove plant")
                                                    .clicked()
                                                    {
                                                        remove_idx = Some(idx);
                                                    }
                                                },
                                            );
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Weight").small().color(theme::MUTED),
                                            );
                                            ui.add(
                                                egui::DragValue::new(&mut entry.weight)
                                                    .range(1..=10_000),
                                            );
                                            let max_g = entry.species.max_growth();
                                            if max_g > 0 {
                                                ui.label(
                                                    RichText::new("Growth")
                                                        .small()
                                                        .color(theme::MUTED),
                                                );
                                                ui.add(
                                                    egui::DragValue::new(&mut entry.min_growth)
                                                        .range(0..=max_g),
                                                );
                                                ui.label("–");
                                                ui.add(
                                                    egui::DragValue::new(&mut entry.max_growth)
                                                        .range(0..=max_g),
                                                );
                                                if entry.min_growth > entry.max_growth {
                                                    entry.max_growth = entry.min_growth;
                                                }
                                            }
                                        });
                                    });
                            });
                        }
                    });
            });

            if let Some(species) = add_species {
                if !self.plants.iter().any(|p| p.species == species) {
                    self.plants.push(PlantEntry {
                        species,
                        weight: 100,
                        min_growth: 0,
                        max_growth: species.max_growth(),
                    });
                }
            }
            if let Some(idx) = remove_idx {
                self.plants.remove(idx);
            }

            let err = self.validate().err();
            outcome = show_crud_footer(ui, err.as_deref(), self.editing_id.is_some());
        });
        if outcome == CrudOutcome::Open
            && !ctx.memory(|m| m.any_popup_open())
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            outcome = CrudOutcome::Cancel;
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_handles_invalid_and_blank_names() {
        assert_eq!(sanitize_filename("My World"), "My World");
        assert_eq!(sanitize_filename("a/b:c*d?"), "a_b_c_d_");
        assert_eq!(sanitize_filename("   "), "world");
        assert_eq!(sanitize_filename(".."), "world");
    }

    #[test]
    fn saves_candidates_cover_windows_macos_and_linux() {
        let appdata = Path::new("/appdata");
        let home = Path::new("/home/user");
        let xdg = Path::new("/xdg/data");

        let win = minecraft_saves_candidates("windows", Some(appdata), Some(home), None);
        assert_eq!(win, vec![appdata.join(".minecraft").join("saves")]);

        let mac = minecraft_saves_candidates("macos", None, Some(home), None);
        assert_eq!(
            mac,
            vec![home
                .join("Library")
                .join("Application Support")
                .join("minecraft")
                .join("saves")]
        );

        let linux_default = minecraft_saves_candidates("linux", None, Some(home), None);
        assert_eq!(
            linux_default,
            vec![
                home.join(".minecraft").join("saves"),
                home.join(".local")
                    .join("share")
                    .join("minecraft")
                    .join("saves"),
            ]
        );

        let linux_xdg = minecraft_saves_candidates("linux", None, Some(home), Some(xdg));
        assert_eq!(
            linux_xdg,
            vec![
                home.join(".minecraft").join("saves"),
                xdg.join(".minecraft").join("saves"),
                xdg.join("minecraft").join("saves"),
            ]
        );
    }

    #[test]
    fn custom_terrain_form_validation_and_conversion() {
        let mut form = CustomTerrainForm::new_for_slot(1);
        assert!(form.validate().is_ok());

        // Blank name rejected.
        form.name = "   ".into();
        assert!(form.validate().is_err());

        // Blank block rows rejected.
        form.name = "Mossy Cliff".into();
        form.material.rows[0].block = "  ".into();
        assert!(form.validate().is_err());

        // Zero weights in non-Simple mode rejected.
        form.material.mode = MaterialMode::Blobs;
        form.material.rows = vec![MaterialRow {
            block: "mossy_cobblestone".into(),
            occurrence: 0,
            scale: 12.0,
        }];
        assert!(form.validate().is_err());

        // Valid multi-row Blobs material normalizes block IDs and clamps scales.
        form.material.rows = vec![
            MaterialRow {
                block: "  mossy_cobblestone ".into(),
                occurrence: 700,
                scale: 12.0,
            },
            MaterialRow {
                block: "minecraft:oak_log[axis=y]".into(),
                occurrence: 300,
                scale: 0.2,
            },
            MaterialRow {
                block: "   ".into(),
                occurrence: 100,
                scale: 8.0,
            },
        ];
        let ct = form.to_custom_terrain(3).expect("valid custom terrain");
        assert_eq!(ct.slot, 3);
        assert_eq!(ct.name, "Mossy Cliff");
        assert_eq!(ct.terrain(), Terrain::from_custom_slot(3));
        assert_eq!(ct.material.mode, MaterialMode::Blobs);
        assert_eq!(ct.material.rows.len(), 2);
        assert_eq!(ct.material.rows[0].block, "minecraft:mossy_cobblestone");
        assert_eq!(ct.material.rows[1].block, "minecraft:oak_log[axis=y]");
        assert_eq!(ct.material.rows[1].scale, 1.0);

        // Slot outside 1..=96 rejected.
        assert!(form.to_custom_terrain(0).is_err());
        assert!(form.to_custom_terrain(97).is_err());
    }

    #[test]
    fn first_unused_custom_terrain_slot_picks_lowest_gap() {
        let make = |slot| CustomTerrain {
            slot,
            name: format!("T{slot}"),
            colour: [10, 20, 30],
            material: MixedMaterial::simple("minecraft:stone"),
            default_biome: 1,
        };
        assert_eq!(first_unused_custom_terrain_slot(&[]), Some(1));
        assert_eq!(
            first_unused_custom_terrain_slot(&[make(1), make(3)]),
            Some(2)
        );
        let all: Vec<_> = (1..=96).map(make).collect();
        assert_eq!(first_unused_custom_terrain_slot(&all), None);
    }

    #[test]
    fn generate_custom_layer_id_slugifies_and_deduplicates() {
        let make = |id: &str| {
            CustomLayer::Objects(CustomObjectLayer {
                id: id.into(),
                name: id.into(),
                colour: [0, 0, 0],
                pattern: OverlayPattern::Stipple,
                objects: Vec::new(),
                sparsity: DEFAULT_OBJECT_SPARSITY,
            })
        };
        assert_eq!(
            generate_custom_layer_id("Ancient Ruins!", &[]),
            "ancient_ruins"
        );
        assert_eq!(generate_custom_layer_id("   ", &[]), "layer");
        let existing = vec![make("ancient_ruins"), make("ancient_ruins_2")];
        assert_eq!(
            generate_custom_layer_id("Ancient Ruins", &existing),
            "ancient_ruins_3"
        );
    }

    #[test]
    fn import_mc_form_defaults_and_option_conversion() {
        let mut form = ImportMcForm::new();
        assert!(form.path.is_empty());
        assert_eq!(form.read_only, ReadOnlyMode::ManMade);
        assert_eq!(form.cpu, CpuUse::Balanced);

        let default_opts = form.to_options();
        assert_eq!(default_opts.read_only, ReadOnlyMode::ManMade);
        assert_eq!(default_opts.threads, Some(CpuUse::Balanced.threads()));

        form.read_only = ReadOnlyMode::ManMadeAboveGround;
        form.cpu = CpuUse::Gentle;
        let opts = form.to_options();
        assert_eq!(opts.read_only, ReadOnlyMode::ManMadeAboveGround);
        assert_eq!(opts.threads, Some(2));

        form.read_only = ReadOnlyMode::All;
        form.cpu = CpuUse::Full;
        let full_opts = form.to_options();
        assert_eq!(full_opts.read_only, ReadOnlyMode::All);
        assert_eq!(full_opts.threads, Some(CpuUse::Full.threads()));
    }

    #[test]
    fn merge_mc_form_seeds_path_and_converts_options() {
        let source = Path::new("/saves/MySurvivalWorld");
        let mut form = MergeMcForm::new(Some(source));
        assert_eq!(form.path, source.display().to_string());
        assert!(form.backup);
        assert!(!form.replace_chunks);
        assert!(form.merge_surface);
        assert!(!form.merge_underground);
        assert!(form.merge_biomes);
        assert!(!form.clear_trees);
        assert!(!form.clear_man_made_above_ground);
        assert_eq!(form.surface_depth, 3);
        assert_eq!(form.version, McVersion::default());
        assert_eq!(form.cpu, CpuUse::Balanced);

        // Without imported_from, falls back to the platform saves directory helper.
        let fallback = MergeMcForm::new(None);
        assert_eq!(
            fallback.path,
            default_export_base_dir().display().to_string()
        );

        // Custom settings convert faithfully and clamp surface_depth into 1..=16.
        form.backup = false;
        form.replace_chunks = true;
        form.merge_surface = false;
        form.merge_underground = true;
        form.merge_biomes = false;
        form.clear_trees = true;
        form.clear_man_made_above_ground = true;
        form.surface_depth = 99;
        form.version = McVersion::V1_21_1;
        form.cpu = CpuUse::Gentle;

        let opts = form.to_options();
        assert!(!opts.backup);
        assert!(opts.replace_chunks);
        assert!(!opts.merge_surface);
        assert!(opts.merge_underground);
        assert!(!opts.merge_biomes);
        assert!(opts.clear_trees);
        assert!(opts.clear_man_made_above_ground);
        assert_eq!(opts.surface_depth, 16);
        assert_eq!(opts.version, McVersion::V1_21_1);
        assert_eq!(opts.threads, Some(2));

        form.surface_depth = 0;
        assert_eq!(form.to_options().surface_depth, 1);
    }

    #[test]
    fn custom_layer_forms_validate_and_convert() {
        let gc = GroundCoverLayerForm {
            name: "Trench".into(),
            thickness: -8,
            edge_shape: EdgeShape::Rounded,
            edge_width: 5,
            ..Default::default()
        };
        let layer = gc.to_custom_layer("trench".into()).unwrap();
        match layer {
            CustomLayer::GroundCover(g) => {
                assert_eq!(g.thickness, -8);
                assert_eq!(g.edge_shape, EdgeShape::Rounded);
                assert_eq!(g.edge_width, 5);
            }
            _ => panic!("expected ground cover layer"),
        }

        let pl = PlantsLayerForm {
            plants: vec![PlantEntry {
                species: PlantSpecies::Wheat,
                weight: 0,
                min_growth: 6,
                max_growth: 3,
            }],
            ..Default::default()
        };
        let pl_layer = pl.to_custom_layer("crops".into()).unwrap();
        match pl_layer {
            CustomLayer::Plants(p) => {
                assert_eq!(p.plants[0].weight, 1);
                assert_eq!(p.plants[0].min_growth, 6);
                assert_eq!(p.plants[0].max_growth, 6);
            }
            _ => panic!("expected plants layer"),
        }
    }
}
