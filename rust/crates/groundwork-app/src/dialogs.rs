//! Modal dialogs: new world, export, and confirming lost changes.

use crate::blocks;
use crate::icons::{self, Icon};
use crate::prefs::{DirKind, UserPrefs};
use crate::theme;
use crate::widgets::{self, terrain_picker};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, RichText, Rounding, Sense, Stroke,
};
use groundwork_core::custom::DEFAULT_OBJECT_SPARSITY;
use groundwork_core::generate::GenerateOptions;
use groundwork_core::layers::{OverlayPattern, OverlayStyle};
use groundwork_core::{
    biomes, BlockSpec, CaveFillMode, CaveLayer, CeilingMode, CollideMode, CustomLayer,
    CustomObject, CustomObjectLayer, CustomTerrain, DimensionKind, EdgeShape, FloorMode,
    GroundCoverLayer, LeafDecayMode, MaterialMode, MaterialRow, MixedMaterial, NoiseVariation,
    ObjectPlacement, OreDistribution, OreEntry, OresLayer, PlantEntry, PlantSpecies, PlantsLayer,
    ReplaceUnderground, Terrain, WaterlogMode,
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
    ObjectAttributes(Box<ObjectAttributesForm>),
    GroundCoverLayer(GroundCoverLayerForm),
    PlantsLayer(PlantsLayerForm),
    CaveLayer(Box<CaveLayerForm>),
    OresLayer(OresLayerForm),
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

/// Outcome returned by [`CustomObjectLayerForm::show`], including opening an object's attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectLayerOutcome {
    Open,
    Cancel,
    Save,
    Delete,
    EditAttributes(usize),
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
                260.0,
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

    pub fn show(&mut self, ctx: &egui::Context, prefs: &mut UserPrefs) -> Outcome<()> {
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
                    let fallback = existing_dir_hint(&self.path);
                    if let Some(dir) = prefs.initial_dir(DirKind::Heightmaps, fallback.as_deref()) {
                        picker = picker.set_directory(dir);
                    }
                    if let Some(file) = picker.pick_file() {
                        prefs.remember_file(DirKind::Heightmaps, &file);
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
                260.0,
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
    /// Unload the editor document and textures while exporting to minimise peak RAM usage.
    pub free_memory: bool,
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
            free_memory: false,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, prefs: &mut UserPrefs) -> Outcome<()> {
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
                    let fallback = browse_dir_hint(&self.path);
                    if let Some(dir) =
                        prefs.initial_dir(DirKind::MinecraftSaves, fallback.as_deref())
                    {
                        picker = picker.set_directory(dir);
                    }
                    if let Some(dir) = picker.pick_folder() {
                        prefs.remember_dir(DirKind::MinecraftSaves, &dir);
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
            ui.checkbox(
                &mut self.free_memory,
                "Unload editor & free memory during export",
            );
            if self.free_memory {
                ui.label(
                    RichText::new(
                        "Saves the world first, frees editor RAM and GPU textures while exporting, then offers to reopen or quit.",
                    )
                    .small()
                    .color(theme::MUTED),
                );
            }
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

    pub fn show(&mut self, ctx: &egui::Context, prefs: &mut UserPrefs) -> Outcome<()> {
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
                    let fallback = browse_dir_hint(&self.path);
                    if let Some(dir) =
                        prefs.initial_dir(DirKind::MinecraftSaves, fallback.as_deref())
                    {
                        picker = picker.set_directory(dir);
                    }
                    if let Some(dir) = picker.pick_folder() {
                        prefs.remember_dir(DirKind::MinecraftSaves, &dir);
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
    /// Original Minecraft save folder if the world was imported; prioritised in Browse.
    pub imported_from: Option<PathBuf>,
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
            imported_from: imported_from.map(Path::to_path_buf),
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

    pub fn show(&mut self, ctx: &egui::Context, prefs: &mut UserPrefs) -> Outcome<()> {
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
                    // Keep world.imported_from as first priority when merging an imported map.
                    let start_dir = self
                        .imported_from
                        .as_deref()
                        .filter(|p| p.is_dir())
                        .map(Path::to_path_buf)
                        .or_else(|| {
                            let fallback = browse_dir_hint(&self.path);
                            prefs.initial_dir(DirKind::MinecraftSaves, fallback.as_deref())
                        });
                    if let Some(dir) = start_dir {
                        picker = picker.set_directory(dir);
                    }
                    if let Some(dir) = picker.pick_folder() {
                        prefs.remember_dir(DirKind::MinecraftSaves, &dir);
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
    show_mixed_material_editor_measured(ui, id_salt, material, None);
}

/// Measured row geometry recorded during tests to verify uniform row alignment.
#[cfg(test)]
#[derive(Debug, Clone, Copy)]
struct MaterialRowMetrics {
    row_rect: Rect,
    block_rect: Rect,
    close_rect: Rect,
}

#[cfg(not(test))]
type RowMetricsSink<'a> = Option<&'a mut ()>;

#[cfg(test)]
type RowMetricsSink<'a> = Option<&'a mut Vec<MaterialRowMetrics>>;

fn show_mixed_material_editor_measured(
    ui: &mut egui::Ui,
    id_salt: &str,
    material: &mut MixedMaterial,
    mut metrics: RowMetricsSink<'_>,
) {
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
        .min_scrolled_height(120.0)
        .max_height(175.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            const GAP: f32 = 6.0;
            const ROW_H: f32 = 26.0;
            const WEIGHT_W: f32 = 76.0;
            const SCALE_W: f32 = 66.0;
            const CLOSE_W: f32 = 24.0;
            const MIN_BLOCK_W: f32 = 80.0;

            ui.spacing_mut().item_spacing.y = 4.0;

            // Compute fixed column widths ONCE before the loop (reserving floating scrollbar
            // clearance) so rows cannot expand ScrollArea's max_rect in a staircase feedback loop.
            let scroll_reserve = if ui.spacing().scroll.floating {
                ui.spacing().scroll.bar_width + 2.0
            } else {
                0.0
            };
            let fixed_w = CLOSE_W
                + GAP
                + if show_weight { WEIGHT_W + GAP } else { 0.0 }
                + if show_scale { SCALE_W + GAP } else { 0.0 };
            let available_row_w =
                (ui.available_width() - scroll_reserve).max(fixed_w + MIN_BLOCK_W);
            let block_w = (available_row_w - fixed_w).max(MIN_BLOCK_W);
            let row_w = block_w + fixed_w;

            let row_count = material.rows.len();
            for (idx, row) in material.rows.iter_mut().enumerate() {
                ui.push_id(idx, |ui| {
                    let row_resp = ui.allocate_ui_with_layout(
                        vec2(row_w, ROW_H),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = GAP;
                            ui.spacing_mut().button_padding = vec2(5.0, 3.0);
                            ui.spacing_mut().interact_size = vec2(0.0, ROW_H);

                            let block_resp = blocks::block_id_edit(
                                ui,
                                (id_salt, "block", idx),
                                &mut row.block,
                                "minecraft:mossy_cobblestone",
                                block_w,
                            );
                            if show_weight {
                                ui.add_sized(
                                    [WEIGHT_W, ROW_H],
                                    egui::DragValue::new(&mut row.occurrence)
                                        .range(1..=10_000)
                                        .prefix("wt "),
                                )
                                .on_hover_text("Relative occurrence weight");
                            }
                            if show_scale {
                                ui.add_sized(
                                    [SCALE_W, ROW_H],
                                    egui::DragValue::new(&mut row.scale)
                                        .range(1.0..=256.0)
                                        .speed(0.5)
                                        .max_decimals(1)
                                        .prefix("sz "),
                                )
                                .on_hover_text("3D blob size in blocks");
                            }
                            let close_resp = ui
                                .add_enabled_ui(row_count > 1, |ui| {
                                    icons::square_icon_button(
                                        ui,
                                        Icon::Close,
                                        11.0,
                                        vec2(CLOSE_W, 24.0),
                                        6.0,
                                        false,
                                    )
                                })
                                .inner
                                .on_hover_text("Remove block");
                            if close_resp.clicked() {
                                remove_idx = Some(idx);
                            }
                            (block_resp.rect, close_resp.rect)
                        },
                    );
                    #[cfg(test)]
                    if let Some(sink) = metrics.as_deref_mut() {
                        let (block_rect, close_rect) = row_resp.inner;
                        sink.push(MaterialRowMetrics {
                            row_rect: row_resp.response.rect,
                            block_rect,
                            close_rect,
                        });
                    }
                    #[cfg(not(test))]
                    let _ = (&row_resp, &mut metrics);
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

    pub fn show(&mut self, ctx: &egui::Context, prefs: &mut UserPrefs) -> ObjectLayerOutcome {
        let mut outcome = ObjectLayerOutcome::Open;
        let title = if self.editing_id.is_some() {
            "Edit custom object layer"
        } else {
            "New custom object layer"
        };
        modal(ctx, title, 560.0, |ui| {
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
                        .on_hover_text(
                            "Import .nbt, .schem, .schematic, .litematic, .bo2, or .bo3 structures",
                        )
                        .clicked()
                    {
                        let mut picker = rfd::FileDialog::new().add_filter(
                            "Custom objects",
                            &["nbt", "schem", "schematic", "litematic", "bo2", "bo3"],
                        );
                        if let Some(dir) = prefs.initial_dir(DirKind::Objects, None) {
                            picker = picker.set_directory(dir);
                        }
                        if let Some(paths) = picker.pick_files() {
                            if let Some(first) = paths.first() {
                                prefs.remember_file(DirKind::Objects, first);
                            }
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
            let mut edit_attr_idx: Option<usize> = None;
            egui::ScrollArea::vertical()
                .id_salt("custom_objects_list")
                .min_scrolled_height(260.0)
                .max_height(300.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.objects.is_empty() {
                        ui.label(
                            RichText::new(
                                "No objects yet. Click Import files… to add .nbt, .schem, .schematic, .litematic, .bo2, or .bo3 files.",
                            )
                            .small()
                            .color(theme::MUTED),
                        );
                    }
                    ui.spacing_mut().item_spacing.y = 6.0;
                    // Fix card inner width once before the loop so cards stay uniform and clear
                    // floating scrollbars instead of feeding back into ScrollArea::max_rect.
                    let scroll_reserve = if ui.spacing().scroll.floating {
                        ui.spacing().scroll.bar_width + 2.0
                    } else {
                        0.0
                    };
                    let card_inner_w = (ui.available_width() - scroll_reserve - 20.0).max(200.0);
                    for (idx, obj) in self.objects.iter_mut().enumerate() {
                        ui.push_id(idx, |ui| {
                            egui::Frame::none()
                                .fill(theme::BG)
                                .rounding(egui::Rounding::same(8.0))
                                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                                .show(ui, |ui| {
                                    ui.set_width(card_inner_w);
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
                                                if ui
                                                    .small_button("Attributes…")
                                                    .on_hover_text(
                                                        "Configure offset, placement, collision, leaf decay, and preview",
                                                    )
                                                    .clicked()
                                                {
                                                    edit_attr_idx = Some(idx);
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
            let crud = show_crud_footer(ui, err.as_deref(), self.editing_id.is_some());
            outcome = if let Some(idx) = edit_attr_idx {
                ObjectLayerOutcome::EditAttributes(idx)
            } else {
                match crud {
                    CrudOutcome::Open => ObjectLayerOutcome::Open,
                    CrudOutcome::Cancel => ObjectLayerOutcome::Cancel,
                    CrudOutcome::Save => ObjectLayerOutcome::Save,
                    CrudOutcome::Delete => ObjectLayerOutcome::Delete,
                }
            };
        });
        if outcome == ObjectLayerOutcome::Open
            && !ctx.memory(|m| m.any_popup_open())
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            outcome = ObjectLayerOutcome::Cancel;
        }
        outcome
    }
}

// ---------------------------------------------- custom object attributes --

/// Expanded per-object attributes editor with an interactive isometric voxel preview.
#[derive(Debug, Clone)]
pub struct ObjectAttributesForm {
    pub parent: CustomObjectLayerForm,
    pub object_index: usize,
    pub object: CustomObject,
    pub random_y_enabled: bool,
    pub random_y_value: u32,
    pub replace_with_air_enabled: bool,
    pub replace_with_air_block: String,
    /// Preview rotation around the vertical Y axis in degrees.
    pub preview_yaw_deg: f32,
    /// Preview zoom multiplier (`0.25..=4.0`).
    pub preview_zoom: f32,
}

impl ObjectAttributesForm {
    /// Opens the attributes editor for `parent.objects[object_index]`.
    pub fn open(parent: CustomObjectLayerForm, object_index: usize) -> Option<Self> {
        let object = parent.objects.get(object_index)?.clone();
        let random_y_enabled = object.random_y_variation > 0;
        let random_y_value = object.random_y_variation.max(1);
        let replace_with_air_enabled = object.replace_with_air.is_some();
        let replace_with_air_block = object
            .replace_with_air
            .clone()
            .unwrap_or_else(|| "minecraft:sponge".into());
        Some(ObjectAttributesForm {
            parent,
            object_index,
            object,
            random_y_enabled,
            random_y_value,
            replace_with_air_enabled,
            replace_with_air_block,
            preview_yaw_deg: 45.0,
            preview_zoom: 1.0,
        })
    }

    /// Synchronises toggle-paired UI fields back into `self.object`.
    pub fn sync_fields(&mut self) {
        self.object.name = self.object.name.trim().to_owned();
        if self.object.name.is_empty() {
            self.object.name = "object".into();
        }
        self.object.frequency = self.object.frequency.max(1);
        self.object.random_y_variation = if self.random_y_enabled {
            self.random_y_value.clamp(1, 128)
        } else {
            0
        };
        self.object.replace_with_air = if self.replace_with_air_enabled {
            let trimmed = self.replace_with_air_block.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(BlockSpec::parse(trimmed).to_string())
            }
        } else {
            None
        };
    }

    /// Applies edited attributes into the parent object layer form and returns it.
    pub fn commit(mut self) -> CustomObjectLayerForm {
        self.sync_fields();
        if let Some(slot) = self.parent.objects.get_mut(self.object_index) {
            *slot = self.object;
        }
        self.parent
    }

    /// Discards edits and returns the unmodified parent object layer form.
    pub fn cancel(self) -> CustomObjectLayerForm {
        self.parent
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        let mut outcome = Outcome::Open;
        let max_w = (ctx.screen_rect().width() - 32.0).clamp(560.0, 900.0);

        modal(ctx, "Object attributes", max_w, |ui| {
            ui.horizontal_top(|ui| {
                let left_w = (max_w * 0.56).clamp(320.0, 490.0);
                let right_w = (ui.available_width() - left_w - 14.0).max(210.0);

                // Left scrollable attributes form sized to fill the modal alongside the preview.
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    egui::ScrollArea::vertical()
                        .id_salt("object_attributes_scroll")
                        .min_scrolled_height(460.0)
                        .max_height(480.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;

                            // Name & Offset
                            egui::Grid::new("obj_attr_basic")
                                .num_columns(2)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    ui.label("Name");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.object.name)
                                            .desired_width(f32::INFINITY),
                                    );
                                    ui.end_row();

                                    ui.label("Offset");
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.add(
                                            egui::DragValue::new(&mut self.object.offset[0])
                                                .range(-512..=512)
                                                .prefix("X "),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut self.object.offset[1])
                                                .range(-512..=512)
                                                .prefix("Y "),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut self.object.offset[2])
                                                .range(-512..=512)
                                                .prefix("Z "),
                                        );
                                        if ui
                                            .small_button("Auto")
                                            .on_hover_text(
                                                "Center X/Z and rest lowest block on Y = 0",
                                            )
                                            .clicked()
                                        {
                                            self.object.auto_offset();
                                        }
                                        if ui
                                            .small_button("Zero")
                                            .on_hover_text("Reset offset to (0, 0, 0)")
                                            .clicked()
                                        {
                                            self.object.zero_offset();
                                        }
                                    });
                                    ui.end_row();
                                });

                            ui.separator();

                            // Placement & Variation
                            ui.label(
                                RichText::new("PLACEMENT")
                                    .small()
                                    .strong()
                                    .color(theme::MUTED),
                            );
                            ui.horizontal(|ui| {
                                ui.radio_value(
                                    &mut self.object.placement,
                                    ObjectPlacement::RelativeToTerrain,
                                    "Relative to terrain",
                                );
                                ui.radio_value(
                                    &mut self.object.placement,
                                    ObjectPlacement::FixedHeight,
                                    "Fixed height",
                                );
                            });
                            ui.horizontal(|ui| {
                                let label = match self.object.placement {
                                    ObjectPlacement::RelativeToTerrain => "Height above terrain",
                                    ObjectPlacement::FixedHeight => "Fixed Y",
                                };
                                ui.label(label);
                                ui.add(
                                    egui::DragValue::new(&mut self.object.height_offset)
                                        .range(-64..=319)
                                        .suffix(" blocks"),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.random_y_enabled, "Random Y variation");
                                ui.add_enabled(
                                    self.random_y_enabled,
                                    egui::DragValue::new(&mut self.random_y_value)
                                        .range(1..=128)
                                        .prefix("±")
                                        .suffix(" blocks"),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Relative frequency");
                                ui.add(
                                    egui::DragValue::new(&mut self.object.frequency)
                                        .range(1..=10_000)
                                        .suffix("%"),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.object.random_rotation, "Random rotation");
                                ui.checkbox(&mut self.object.random_mirror, "Random mirroring");
                            });

                            ui.separator();

                            // Spawn conditions
                            ui.label(RichText::new("SPAWN").small().strong().color(theme::MUTED));
                            egui::Grid::new("obj_attr_spawn")
                                .num_columns(2)
                                .spacing([16.0, 4.0])
                                .show(ui, |ui| {
                                    ui.checkbox(&mut self.object.place_on_land, "on solid land");
                                    ui.checkbox(&mut self.object.place_on_air, "on air");
                                    ui.end_row();
                                    ui.checkbox(&mut self.object.place_under_water, "under water");
                                    ui.checkbox(&mut self.object.place_on_water, "on water");
                                    ui.end_row();
                                    ui.checkbox(&mut self.object.place_under_lava, "under lava");
                                    ui.checkbox(&mut self.object.place_on_lava, "on lava");
                                    ui.end_row();
                                });
                            ui.checkbox(
                                &mut self.object.collide_with_fluids,
                                "Collide with fluids",
                            );

                            ui.separator();

                            // Collision & Underground replacement
                            ui.label(
                                RichText::new("COLLIDE WITH")
                                    .small()
                                    .strong()
                                    .color(theme::MUTED),
                            );
                            widgets::segmented(
                                ui,
                                &mut self.object.collide_mode,
                                &[
                                    (CollideMode::SolidBlocks, "Solid blocks"),
                                    (CollideMode::AllBlocks, "All blocks"),
                                    (CollideMode::None, "None"),
                                ],
                            );

                            ui.label(
                                RichText::new("REPLACE UNDERGROUND BLOCKS")
                                    .small()
                                    .strong()
                                    .color(theme::MUTED),
                            );
                            widgets::segmented(
                                ui,
                                &mut self.object.replace_underground,
                                &[
                                    (ReplaceUnderground::Always, "Always"),
                                    (ReplaceUnderground::IfSolid, "If solid"),
                                    (ReplaceUnderground::Never, "Never"),
                                ],
                            );

                            ui.label(
                                RichText::new("LEAF BLOCKS SHOULD")
                                    .small()
                                    .strong()
                                    .color(theme::MUTED),
                            );
                            widgets::segmented(
                                ui,
                                &mut self.object.leaf_decay,
                                &[
                                    (LeafDecayMode::AsExported, "Behave as exported"),
                                    (LeafDecayMode::Persist, "Persist"),
                                    (LeafDecayMode::Decay, "Decay (natural)"),
                                ],
                            );

                            ui.label(
                                RichText::new("WATERLOGGING SHOULD")
                                    .small()
                                    .strong()
                                    .color(theme::MUTED),
                            );
                            widgets::segmented(
                                ui,
                                &mut self.object.waterlogging,
                                &[
                                    (WaterlogMode::Managed, "Managed by Groundwork"),
                                    (WaterlogMode::AsExported, "Left as exported"),
                                ],
                            );

                            ui.separator();

                            // Replace with air & foundation
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.replace_with_air_enabled, "Replace with air");
                                ui.add_enabled_ui(self.replace_with_air_enabled, |ui| {
                                    blocks::block_id_edit(
                                        ui,
                                        "obj_replace_with_air_block",
                                        &mut self.replace_with_air_block,
                                        "minecraft:sponge",
                                        ui.available_width().max(140.0),
                                    );
                                });
                            });
                            ui.checkbox(
                                &mut self.object.extend_foundation,
                                "Extend foundation to ground",
                            );
                        });
                });

                ui.add_space(10.0);

                // Right interactive isometric preview pane.
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("ISOMETRIC PREVIEW")
                                .small()
                                .strong()
                                .color(theme::MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let [w, h, l] = self.object.dimensions;
                            ui.label(
                                RichText::new(format!("{w}×{h}×{l}"))
                                    .small()
                                    .color(theme::MUTED),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    let preview_h = 412.0;
                    paint_object_isometric_preview(
                        ui,
                        &self.object,
                        vec2(right_w, preview_h),
                        &mut self.preview_yaw_deg,
                        self.preview_zoom,
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if ui
                            .small_button("⟲ -45°")
                            .on_hover_text("Rotate left")
                            .clicked()
                        {
                            self.preview_yaw_deg = (self.preview_yaw_deg - 45.0).rem_euclid(360.0);
                        }
                        if ui
                            .small_button("⟳ +45°")
                            .on_hover_text("Rotate right")
                            .clicked()
                        {
                            self.preview_yaw_deg = (self.preview_yaw_deg + 45.0).rem_euclid(360.0);
                        }
                        if ui.small_button("Zoom −").clicked() {
                            self.preview_zoom = (self.preview_zoom / 1.25).clamp(0.25, 4.0);
                        }
                        if ui.small_button("Zoom +").clicked() {
                            self.preview_zoom = (self.preview_zoom * 1.25).clamp(0.25, 4.0);
                        }
                        if ui.small_button("Reset").clicked() {
                            self.preview_yaw_deg = 45.0;
                            self.preview_zoom = 1.0;
                        }
                    });
                    ui.label(
                        RichText::new(format!(
                            "{} blocks · drag preview to rotate · green grid = Y 0",
                            self.object.blocks.len()
                        ))
                        .small()
                        .color(theme::MUTED),
                    );
                });
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "OK").clicked() {
                    outcome = Outcome::Accept(());
                }
                if ui.button("Cancel").clicked() {
                    outcome = Outcome::Cancel;
                }
            });
        });
        if matches!(outcome, Outcome::Open)
            && !ctx.memory(|m| m.any_popup_open())
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            outcome = Outcome::Cancel;
        }
        outcome
    }
}

/// Paints an interactive isometric voxel preview of `object`, striding large schematics so
/// rendering stays smooth at 60 fps.
fn paint_object_isometric_preview(
    ui: &mut egui::Ui,
    object: &CustomObject,
    size: egui::Vec2,
    yaw_deg: &mut f32,
    zoom: f32,
) {
    const MAX_VOXELS: usize = 4_000;

    let (rect, response) = ui.allocate_exact_size(size, Sense::drag());
    if response.dragged() {
        *yaw_deg = (*yaw_deg + response.drag_delta().x * 0.8).rem_euclid(360.0);
    }
    if !ui.is_rect_visible(rect) {
        return;
    }

    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        Rounding::same(8.0),
        theme::BG,
        Stroke::new(1.0_f32, theme::BORDER),
    );

    if object.blocks.is_empty() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Empty object (0 blocks)",
            FontId::proportional(13.0),
            theme::MUTED,
        );
        return;
    }

    let [ox, oy, oz] = object.offset;
    let stride = object.blocks.len().div_ceil(MAX_VOXELS).max(1);

    // Compute world-space bounds after applying offset so the object frames cleanly.
    let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_z, mut max_z) = (f32::INFINITY, f32::NEG_INFINITY);
    for b in object.blocks.iter().step_by(stride) {
        let x = (b.dx + ox) as f32;
        let y = (b.dy + oy) as f32;
        let z = (b.dz + oz) as f32;
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
        min_z = min_z.min(z);
        max_z = max_z.max(z);
    }
    let center_x = (min_x + max_x) * 0.5;
    let center_y = (min_y + max_y) * 0.5;
    let center_z = (min_z + max_z) * 0.5;
    let span_xz = ((max_x - min_x + 1.0).hypot(max_z - min_z + 1.0)).max(2.0);
    let span_y = (max_y - min_y + 1.0).max(2.0);
    let fit_w = (rect.width() * 0.78) / (span_xz * 1.45);
    let fit_h = (rect.height() * 0.74) / (span_xz * 0.65 + span_y * 1.15);
    let unit = fit_w.min(fit_h).clamp(1.2, 22.0) * zoom;

    let (sin_y, cos_y) = yaw_deg.to_radians().sin_cos();
    let project = |x: f32, y: f32, z: f32| -> (Pos2, f32) {
        let lx = x - center_x;
        let ly = y - center_y;
        let lz = z - center_z;
        let rx = lx * cos_y - lz * sin_y;
        let rz = lx * sin_y + lz * cos_y;
        let sx = rect.center().x + (rx - rz) * unit * 0.866;
        let sy = rect.center().y + (rx + rz) * unit * 0.46 - ly * unit * 0.92;
        (pos2(sx, sy), rx + rz)
    };

    // Subtle ground reference plane at Y = 0 (showing where the surface sits after Offset).
    let half_grid = ((max_x - min_x).max(max_z - min_z) * 0.65).clamp(3.0, 24.0);
    let grid_stroke = Stroke::new(1.0_f32, theme::ACCENT.gamma_multiply(0.28));
    let corners = [
        project(center_x - half_grid, 0.0, center_z - half_grid).0,
        project(center_x + half_grid, 0.0, center_z - half_grid).0,
        project(center_x + half_grid, 0.0, center_z + half_grid).0,
        project(center_x - half_grid, 0.0, center_z + half_grid).0,
    ];
    painter.add(egui::Shape::closed_line(corners.to_vec(), grid_stroke));
    let (origin_pt, _) = project(0.0, 0.0, 0.0);
    painter.circle_filled(origin_pt, 3.0, theme::ACCENT);

    // Collect projected voxels and sort back-to-front by painter's depth.
    struct VoxelDraw {
        depth: f32,
        y: f32,
        screen: Pos2,
        colour: Color32,
    }
    let mut voxels: Vec<VoxelDraw> = Vec::with_capacity(object.blocks.len() / stride + 1);
    for b in object.blocks.iter().step_by(stride) {
        let x = (b.dx + ox) as f32;
        let y = (b.dy + oy) as f32;
        let z = (b.dz + oz) as f32;
        let (screen, depth) = project(x, y, z);
        voxels.push(VoxelDraw {
            depth,
            y,
            screen,
            colour: block_preview_colour(&b.block),
        });
    }
    voxels.sort_by(|a, b| {
        a.depth
            .total_cmp(&b.depth)
            .then_with(|| a.y.total_cmp(&b.y))
    });

    let dx = unit * 0.866;
    let dy = unit * 0.46;
    let dh = unit * 0.92;
    let detailed = unit >= 2.6;
    let edge = Stroke::new(0.5_f32, Color32::from_black_alpha(65));

    for v in voxels {
        let c = v.screen;
        if detailed {
            let top_col = shade_color(v.colour, 1.12);
            let left_col = shade_color(v.colour, 0.86);
            let right_col = shade_color(v.colour, 0.68);
            let top = vec![
                pos2(c.x, c.y - dh),
                pos2(c.x + dx, c.y - dh + dy),
                pos2(c.x, c.y - dh + dy * 2.0),
                pos2(c.x - dx, c.y - dh + dy),
            ];
            let left = vec![
                pos2(c.x - dx, c.y - dh + dy),
                pos2(c.x, c.y - dh + dy * 2.0),
                pos2(c.x, c.y + dy * 2.0),
                pos2(c.x - dx, c.y + dy),
            ];
            let right = vec![
                pos2(c.x + dx, c.y - dh + dy),
                pos2(c.x, c.y - dh + dy * 2.0),
                pos2(c.x, c.y + dy * 2.0),
                pos2(c.x + dx, c.y + dy),
            ];
            painter.add(egui::Shape::convex_polygon(left, left_col, edge));
            painter.add(egui::Shape::convex_polygon(right, right_col, edge));
            painter.add(egui::Shape::convex_polygon(top, top_col, edge));
        } else {
            let r = (unit * 0.9).max(1.5);
            painter.rect_filled(
                Rect::from_center_size(c, vec2(r * 1.6, r * 1.6)),
                0.0,
                v.colour,
            );
        }
    }

    if stride > 1 {
        painter.text(
            pos2(rect.left() + 8.0, rect.bottom() - 8.0),
            Align2::LEFT_BOTTOM,
            format!("Sampled 1/{stride} blocks"),
            FontId::proportional(10.5),
            theme::MUTED,
        );
    }
}

fn shade_color(c: Color32, factor: f32) -> Color32 {
    Color32::from_rgb(
        ((c.r() as f32 * factor).clamp(0.0, 255.0)) as u8,
        ((c.g() as f32 * factor).clamp(0.0, 255.0)) as u8,
        ((c.b() as f32 * factor).clamp(0.0, 255.0)) as u8,
    )
}

/// Colour heuristic for isometric block previews based on Minecraft block names.
pub fn block_preview_colour(block_id: &str) -> Color32 {
    let base = block_id
        .split('[')
        .next()
        .unwrap_or(block_id)
        .trim()
        .to_ascii_lowercase();
    let name = base.strip_prefix("minecraft:").unwrap_or(&base);

    // Foliage & leaves
    if name.contains("cherry_leaves") || name.contains("pink_petals") {
        return Color32::from_rgb(0xf2, 0xa2, 0xc2);
    }
    if name.contains("spruce_leaves") {
        return Color32::from_rgb(0x3a, 0x6b, 0x45);
    }
    if name.contains("birch_leaves") {
        return Color32::from_rgb(0x6b, 0x9d, 0x4e);
    }
    if name.contains("leaves")
        || name.contains("moss")
        || name.contains("grass")
        || name.contains("vine")
        || name.contains("azalea")
        || name.contains("fern")
    {
        return Color32::from_rgb(0x4b, 0x8f, 0x3b);
    }

    // Timber, logs & planks
    if name.contains("birch")
        && (name.contains("log") || name.contains("wood") || name.contains("plank"))
    {
        return Color32::from_rgb(0xd4, 0xc7, 0xa1);
    }
    if name.contains("spruce") || name.contains("dark_oak") {
        return Color32::from_rgb(0x52, 0x38, 0x22);
    }
    if name.contains("crimson") {
        return Color32::from_rgb(0x7d, 0x2a, 0x42);
    }
    if name.contains("warped") {
        return Color32::from_rgb(0x28, 0x7c, 0x76);
    }
    if name.contains("log")
        || name.contains("wood")
        || name.contains("plank")
        || name.contains("stem")
        || name.contains("fence")
        || name.contains("slab") && name.contains("oak")
    {
        return Color32::from_rgb(0x7c, 0x56, 0x32);
    }

    // Fluids, ice & light sources
    if name.contains("water") {
        return Color32::from_rgb(0x32, 0x7a, 0xd8);
    }
    if name.contains("ice") {
        return Color32::from_rgb(0x9b, 0xd4, 0xf5);
    }
    if name.contains("lava") || name.contains("magma") {
        return Color32::from_rgb(0xe8, 0x5c, 0x1a);
    }
    if name.contains("glowstone")
        || name.contains("lantern")
        || name.contains("shroomlight")
        || name.contains("torch")
        || name.contains("gold")
    {
        return Color32::from_rgb(0xe5, 0xc1, 0x45);
    }

    // Dyed terracotta, concrete, wool, glass
    if name.contains("terracotta")
        || name.contains("concrete")
        || name.contains("wool")
        || name.contains("glass")
    {
        if name.starts_with("red_") {
            return Color32::from_rgb(0xa8, 0x36, 0x32);
        }
        if name.starts_with("orange_") {
            return Color32::from_rgb(0xd4, 0x72, 0x2a);
        }
        if name.starts_with("yellow_") {
            return Color32::from_rgb(0xdc, 0xb8, 0x38);
        }
        if name.starts_with("lime_") {
            return Color32::from_rgb(0x6e, 0xb8, 0x32);
        }
        if name.starts_with("green_") {
            return Color32::from_rgb(0x46, 0x6e, 0x2e);
        }
        if name.starts_with("cyan_") {
            return Color32::from_rgb(0x2d, 0x82, 0x8c);
        }
        if name.starts_with("light_blue_") {
            return Color32::from_rgb(0x62, 0xa8, 0xd8);
        }
        if name.starts_with("blue_") {
            return Color32::from_rgb(0x36, 0x52, 0xa8);
        }
        if name.starts_with("purple_") {
            return Color32::from_rgb(0x78, 0x3e, 0xa2);
        }
        if name.starts_with("magenta_") {
            return Color32::from_rgb(0xb2, 0x48, 0xa2);
        }
        if name.starts_with("pink_") {
            return Color32::from_rgb(0xdc, 0x84, 0xa2);
        }
        if name.starts_with("brown_") {
            return Color32::from_rgb(0x6e, 0x46, 0x2c);
        }
        if name.starts_with("black_") {
            return Color32::from_rgb(0x24, 0x26, 0x2b);
        }
        if name.starts_with("gray_") {
            return Color32::from_rgb(0x52, 0x56, 0x5e);
        }
        if name.starts_with("light_gray_") {
            return Color32::from_rgb(0x9a, 0x9d, 0xa4);
        }
        if name.starts_with("white_") {
            return Color32::from_rgb(0xdc, 0xde, 0xe2);
        }
        if name.contains("terracotta") {
            return Color32::from_rgb(0x9c, 0x5e, 0x46);
        }
    }

    // Terrain & stone
    if name.contains("red_sand") {
        return Color32::from_rgb(0xc0, 0x68, 0x32);
    }
    if name.contains("sand") {
        return Color32::from_rgb(0xd8, 0xc8, 0x94);
    }
    if name.contains("snow") || name.contains("quartz") || name.contains("calcite") {
        return Color32::from_rgb(0xe8, 0xec, 0xf2);
    }
    if name.contains("dirt") || name.contains("podzol") || name.contains("mud") {
        return Color32::from_rgb(0x7e, 0x5a, 0x3c);
    }
    if name.contains("deepslate")
        || name.contains("blackstone")
        || name.contains("basalt")
        || name.contains("obsidian")
    {
        return Color32::from_rgb(0x46, 0x4a, 0x54);
    }
    if name.contains("brick") {
        return Color32::from_rgb(0x96, 0x4b, 0x42);
    }
    if name.contains("copper") {
        return Color32::from_rgb(0xb8, 0x6a, 0x4b);
    }
    if name.contains("prismarine") {
        return Color32::from_rgb(0x52, 0x9a, 0x8e);
    }
    if name.contains("stone")
        || name.contains("cobble")
        || name.contains("andesite")
        || name.contains("diorite")
        || name.contains("granite")
        || name.contains("gravel")
        || name.contains("tuff")
    {
        return Color32::from_rgb(0x88, 0x8c, 0x94);
    }

    Color32::from_rgb(0x7a, 0x84, 0x96)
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
                    .min_scrolled_height(220.0)
                    .max_height(260.0)
                    .auto_shrink([false, false])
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
                    .min_scrolled_height(254.0)
                    .max_height(294.0)
                    .auto_shrink([false, false])
                    .show(&mut cols[1], |ui| {
                        if self.plants.is_empty() {
                            ui.label(
                                RichText::new("Add species from the catalogue on the left.")
                                    .small()
                                    .color(theme::MUTED),
                            );
                        }
                        ui.spacing_mut().item_spacing.y = 6.0;
                        let scroll_reserve = if ui.spacing().scroll.floating {
                            ui.spacing().scroll.bar_width + 2.0
                        } else {
                            0.0
                        };
                        let card_inner_w =
                            (ui.available_width() - scroll_reserve - 16.0).max(160.0);
                        for (idx, entry) in self.plants.iter_mut().enumerate() {
                            ui.push_id(idx, |ui| {
                                egui::Frame::none()
                                    .fill(theme::BG)
                                    .rounding(egui::Rounding::same(7.0))
                                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                    .show(ui, |ui| {
                                        ui.set_width(card_inner_w);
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

// ------------------------------------------------------ cave/tunnel layer --

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaveFillKind {
    CaveAir,
    Air,
    Light,
    Custom,
}

/// WorldPainter-style Cave/Tunnel layer editor with live vertical cross-section preview.
#[derive(Debug, Clone)]
pub struct CaveLayerForm {
    pub editing_id: Option<String>,
    pub name: String,
    pub colour: [u8; 3],
    pub pattern: OverlayPattern,
    pub ceiling_mode: CeilingMode,
    pub ceiling_level: i32,
    pub ceiling_min: i32,
    pub ceiling_max: i32,
    pub ceiling_variation: NoiseVariation,
    pub ceiling_has_material: bool,
    pub ceiling_material: MixedMaterial,
    pub floor_mode: FloorMode,
    pub floor_level: i32,
    pub floor_min: i32,
    pub floor_max: i32,
    pub floor_variation: NoiseVariation,
    pub floor_has_material: bool,
    pub floor_material: MixedMaterial,
    pub wall_bottom_width: u32,
    pub wall_top_width: u32,
    pub wall_has_material: bool,
    pub wall_material: MixedMaterial,
    pub biome: u8,
    pub remove_water_or_lava: bool,
    pub flood: bool,
    pub flood_level: i32,
    pub flood_with_lava: bool,
    pub fill_kind: CaveFillKind,
    pub fill_light: u8,
    pub fill_material: MixedMaterial,
}

impl Default for CaveLayerForm {
    fn default() -> Self {
        let mut form = Self::from_cave(&CaveLayer::new("", "Custom Cave"), None);
        form.editing_id = None;
        form
    }
}

impl CaveLayerForm {
    fn from_cave(layer: &CaveLayer, editing_id: Option<String>) -> Self {
        let (fill_kind, fill_light, fill_material) = match &layer.fill {
            CaveFillMode::CaveAir => (
                CaveFillKind::CaveAir,
                15,
                MixedMaterial::simple("minecraft:glass"),
            ),
            CaveFillMode::Air => (
                CaveFillKind::Air,
                15,
                MixedMaterial::simple("minecraft:glass"),
            ),
            CaveFillMode::Light(level) => (
                CaveFillKind::Light,
                (*level).min(15),
                MixedMaterial::simple("minecraft:glass"),
            ),
            CaveFillMode::Custom(mat) => (CaveFillKind::Custom, 15, mat.clone()),
        };
        CaveLayerForm {
            editing_id,
            name: layer.name.clone(),
            colour: layer.colour,
            pattern: layer.pattern,
            ceiling_mode: layer.ceiling_mode,
            ceiling_level: layer.ceiling_level,
            ceiling_min: layer.ceiling_min,
            ceiling_max: layer.ceiling_max,
            ceiling_variation: layer.ceiling_variation,
            ceiling_has_material: layer.ceiling_material.is_some(),
            ceiling_material: layer
                .ceiling_material
                .clone()
                .unwrap_or_else(|| MixedMaterial::simple("minecraft:stone")),
            floor_mode: layer.floor_mode,
            floor_level: layer.floor_level,
            floor_min: layer.floor_min,
            floor_max: layer.floor_max,
            floor_variation: layer.floor_variation,
            floor_has_material: layer.floor_material.is_some(),
            floor_material: layer
                .floor_material
                .clone()
                .unwrap_or_else(|| MixedMaterial::simple("minecraft:moss_block")),
            wall_bottom_width: layer.wall_bottom_width,
            wall_top_width: layer.wall_top_width,
            wall_has_material: layer.wall_material.is_some(),
            wall_material: layer
                .wall_material
                .clone()
                .unwrap_or_else(|| MixedMaterial::simple("minecraft:deepslate")),
            biome: layer.biome,
            remove_water_or_lava: layer.remove_water_or_lava,
            flood: layer.flood,
            flood_level: layer.flood_level,
            flood_with_lava: layer.flood_with_lava,
            fill_kind,
            fill_light,
            fill_material,
        }
    }

    pub fn from_existing(layer: &CaveLayer) -> Self {
        Self::from_cave(layer, Some(layer.id.clone()))
    }

    /// Resets cave geometry, materials, and options back to [`CaveLayer::new`] defaults,
    /// preserving the editing identity and display name.
    pub fn reset(&mut self) {
        let editing_id = self.editing_id.clone();
        let name = self.name.clone();
        let defaults = CaveLayer::new(editing_id.as_deref().unwrap_or(""), name);
        *self = Self::from_cave(&defaults, editing_id);
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Enter a name for this cave/tunnel layer.".into());
        }
        if self.ceiling_has_material {
            validate_mixed_material(&self.ceiling_material)?;
        }
        if self.floor_has_material {
            validate_mixed_material(&self.floor_material)?;
        }
        if self.wall_has_material {
            validate_mixed_material(&self.wall_material)?;
        }
        if self.fill_kind == CaveFillKind::Custom {
            validate_mixed_material(&self.fill_material)?;
        }
        Ok(())
    }

    /// Builds a [`CaveLayer`] snapshot for live cross-section evaluation or saving.
    pub fn to_cave_layer(&self, id: String) -> CaveLayer {
        let (c_min, c_max) = (
            self.ceiling_min.min(self.ceiling_max).clamp(-64, 319),
            self.ceiling_min.max(self.ceiling_max).clamp(-64, 319),
        );
        let (f_min, f_max) = (
            self.floor_min.min(self.floor_max).clamp(-64, 319),
            self.floor_min.max(self.floor_max).clamp(-64, 319),
        );
        let clamp_var = |v: NoiseVariation| NoiseVariation {
            range: v.range.min(128),
            scale: v.scale.clamp(1.0, 2000.0),
            roughness: v.roughness.min(10),
        };
        let fill = match self.fill_kind {
            CaveFillKind::CaveAir => CaveFillMode::CaveAir,
            CaveFillKind::Air => CaveFillMode::Air,
            CaveFillKind::Light => CaveFillMode::Light(self.fill_light.min(15)),
            CaveFillKind::Custom => {
                CaveFillMode::Custom(normalize_mixed_material(&self.fill_material))
            }
        };
        CaveLayer {
            id,
            name: self.name.trim().to_owned(),
            colour: self.colour,
            pattern: self.pattern,
            ceiling_mode: self.ceiling_mode,
            ceiling_level: self.ceiling_level.clamp(-64, 384),
            ceiling_min: c_min,
            ceiling_max: c_max,
            ceiling_variation: clamp_var(self.ceiling_variation),
            ceiling_material: self
                .ceiling_has_material
                .then(|| normalize_mixed_material(&self.ceiling_material)),
            floor_mode: self.floor_mode,
            floor_level: self.floor_level.clamp(-64, 384),
            floor_min: f_min,
            floor_max: f_max,
            floor_variation: clamp_var(self.floor_variation),
            floor_material: self
                .floor_has_material
                .then(|| normalize_mixed_material(&self.floor_material)),
            wall_bottom_width: self.wall_bottom_width.min(64),
            wall_top_width: self.wall_top_width.min(64),
            wall_material: self
                .wall_has_material
                .then(|| normalize_mixed_material(&self.wall_material)),
            biome: self.biome,
            remove_water_or_lava: self.remove_water_or_lava,
            flood: self.flood,
            flood_level: self.flood_level.clamp(-64, 319),
            flood_with_lava: self.flood_with_lava,
            fill,
        }
    }

    pub fn to_custom_layer(&self, id: String) -> Result<CustomLayer, String> {
        self.validate()?;
        Ok(CustomLayer::Cave(self.to_cave_layer(id)))
    }

    pub fn show(&mut self, ctx: &egui::Context) -> CrudOutcome {
        let mut outcome = CrudOutcome::Open;
        let title = if self.editing_id.is_some() {
            "Configure Cave/Tunnel Layer"
        } else {
            "New Cave/Tunnel Layer"
        };
        let max_w = (ctx.screen_rect().width() - 32.0).clamp(640.0, 940.0);

        modal(ctx, title, max_w, |ui| {
            ui.horizontal_top(|ui| {
                let left_w = (max_w * 0.54).clamp(340.0, 500.0);
                let right_w = (ui.available_width() - left_w - 14.0).max(240.0);

                // Left scrollable configuration form sized alongside the cross-section preview.
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    egui::ScrollArea::vertical()
                        .id_salt("cave_layer_form_scroll")
                        .min_scrolled_height(480.0)
                        .max_height(500.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;

                            // General: Name, Colour, Pattern
                            egui::Grid::new("cave_header")
                                .num_columns(2)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    ui.label("Name");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.name)
                                            .desired_width(f32::INFINITY),
                                    );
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
                            show_overlay_pattern_editor(ui, &mut self.pattern, self.colour);

                            ui.add_space(2.0);
                            // Ceiling section
                            theme::card(ui, "Ceiling", |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.radio_value(
                                        &mut self.ceiling_mode,
                                        CeilingMode::FixedHeightAboveFloor,
                                        "Fixed height above floor",
                                    );
                                    ui.radio_value(
                                        &mut self.ceiling_mode,
                                        CeilingMode::FixedLevel,
                                        "Fixed level",
                                    );
                                    ui.radio_value(
                                        &mut self.ceiling_mode,
                                        CeilingMode::FixedDepth,
                                        "Fixed depth",
                                    );
                                    ui.radio_value(
                                        &mut self.ceiling_mode,
                                        CeilingMode::OppositeOfTerrain,
                                        "Opposite of terrain",
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Level");
                                    ui.add(
                                        egui::DragValue::new(&mut self.ceiling_level)
                                            .range(-64..=384),
                                    );
                                    ui.label("Absolute min");
                                    ui.add(
                                        egui::DragValue::new(&mut self.ceiling_min)
                                            .range(-64..=319),
                                    );
                                    ui.label("max");
                                    ui.add(
                                        egui::DragValue::new(&mut self.ceiling_max)
                                            .range(-64..=319),
                                    );
                                });
                                show_noise_variation_row(ui, &mut self.ceiling_variation);
                                let mut none_mat = !self.ceiling_has_material;
                                ui.horizontal(|ui| {
                                    ui.label("Material");
                                    if ui.checkbox(&mut none_mat, "None").changed() {
                                        self.ceiling_has_material = !none_mat;
                                    }
                                });
                                if self.ceiling_has_material {
                                    show_mixed_material_editor(
                                        ui,
                                        "cave_ceiling_mat",
                                        &mut self.ceiling_material,
                                    );
                                }
                            });

                            // Floor section
                            theme::card(ui, "Floor", |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.radio_value(
                                        &mut self.floor_mode,
                                        FloorMode::FixedLevel,
                                        "Fixed level",
                                    );
                                    ui.radio_value(
                                        &mut self.floor_mode,
                                        FloorMode::FixedDepth,
                                        "Fixed depth",
                                    );
                                    ui.radio_value(
                                        &mut self.floor_mode,
                                        FloorMode::OppositeOfTerrain,
                                        "Opposite of terrain",
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Level");
                                    ui.add(
                                        egui::DragValue::new(&mut self.floor_level)
                                            .range(-64..=384),
                                    );
                                    ui.label("Absolute min");
                                    ui.add(
                                        egui::DragValue::new(&mut self.floor_min).range(-64..=319),
                                    );
                                    ui.label("max");
                                    ui.add(
                                        egui::DragValue::new(&mut self.floor_max).range(-64..=319),
                                    );
                                });
                                show_noise_variation_row(ui, &mut self.floor_variation);
                                let mut none_mat = !self.floor_has_material;
                                ui.horizontal(|ui| {
                                    ui.label("Material");
                                    if ui.checkbox(&mut none_mat, "None").changed() {
                                        self.floor_has_material = !none_mat;
                                    }
                                });
                                if self.floor_has_material {
                                    show_mixed_material_editor(
                                        ui,
                                        "cave_floor_mat",
                                        &mut self.floor_material,
                                    );
                                }
                            });

                            // Walls section
                            theme::card(ui, "Walls", |ui| {
                                ui.horizontal(|ui| {
                                    ui.label("Bottom width");
                                    ui.add(
                                        egui::DragValue::new(&mut self.wall_bottom_width)
                                            .range(0..=64)
                                            .suffix(" blocks"),
                                    );
                                    ui.label("Top width");
                                    ui.add(
                                        egui::DragValue::new(&mut self.wall_top_width)
                                            .range(0..=64)
                                            .suffix(" blocks"),
                                    );
                                });
                                let mut none_mat = !self.wall_has_material;
                                ui.horizontal(|ui| {
                                    ui.label("Material");
                                    if ui.checkbox(&mut none_mat, "None").changed() {
                                        self.wall_has_material = !none_mat;
                                    }
                                });
                                if self.wall_has_material {
                                    show_mixed_material_editor(
                                        ui,
                                        "cave_wall_mat",
                                        &mut self.wall_material,
                                    );
                                }
                            });

                            // Options section
                            theme::card(ui, "Options", |ui| {
                                let biome_label = if self.biome == biomes::BIOME_AUTO {
                                    "None (unchanged)".to_owned()
                                } else {
                                    biomes::display_name(self.biome)
                                        .unwrap_or("Unknown")
                                        .to_owned()
                                };
                                ui.horizontal(|ui| {
                                    ui.label("Biome");
                                    egui::ComboBox::from_id_salt("cave_biome_picker")
                                        .selected_text(biome_label)
                                        .width(220.0)
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut self.biome,
                                                biomes::BIOME_AUTO,
                                                "None (unchanged)",
                                            );
                                            for entry in biomes::catalogue() {
                                                ui.selectable_value(
                                                    &mut self.biome,
                                                    entry.id,
                                                    &entry.name,
                                                );
                                            }
                                        });
                                });

                                ui.checkbox(
                                    &mut self.remove_water_or_lava,
                                    "Remove water or lava",
                                );
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut self.flood, "Flood the caves/tunnels");
                                    ui.add_enabled(
                                        self.flood,
                                        egui::DragValue::new(&mut self.flood_level)
                                            .range(-64..=319)
                                            .prefix("Level "),
                                    );
                                    ui.add_enabled(
                                        self.flood,
                                        egui::Checkbox::new(
                                            &mut self.flood_with_lava,
                                            "Flood with lava",
                                        ),
                                    );
                                });

                                ui.label(RichText::new("Fill with").small().color(theme::MUTED));
                                ui.horizontal_wrapped(|ui| {
                                    ui.radio_value(
                                        &mut self.fill_kind,
                                        CaveFillKind::CaveAir,
                                        "Cave air",
                                    );
                                    ui.radio_value(&mut self.fill_kind, CaveFillKind::Air, "Air");
                                    ui.radio_value(
                                        &mut self.fill_kind,
                                        CaveFillKind::Light,
                                        "Light",
                                    );
                                    if self.fill_kind == CaveFillKind::Light {
                                        ui.add(
                                            egui::DragValue::new(&mut self.fill_light)
                                                .range(0..=15)
                                                .prefix("level "),
                                        );
                                    }
                                    ui.radio_value(
                                        &mut self.fill_kind,
                                        CaveFillKind::Custom,
                                        "Custom",
                                    );
                                });
                                if self.fill_kind == CaveFillKind::Custom {
                                    show_mixed_material_editor(
                                        ui,
                                        "cave_fill_mat",
                                        &mut self.fill_material,
                                    );
                                }
                            });
                        });
                });

                ui.add_space(10.0);

                // Right live vertical cross-section preview.
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    ui.label(
                        RichText::new("CROSS-SECTION PREVIEW")
                            .small()
                            .strong()
                            .color(theme::MUTED),
                    );
                    ui.add_space(4.0);
                    let preview_layer = self.to_cave_layer("preview".into());
                    let preview_h = 454.0;
                    paint_cave_cross_section(ui, &preview_layer, vec2(right_w, preview_h));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Synthetic valley-to-mountain profile (sea level Y=62, stone/deepslate at Y=0).",
                        )
                        .small()
                        .color(theme::MUTED),
                    );
                });
            });

            let err = self.validate().err();
            if let Some(err) = err.as_deref() {
                ui.label(RichText::new(err).small().color(theme::DANGER));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled_ui(err.is_none(), |ui| theme::primary_button(ui, "Save"))
                    .inner
                    .clicked()
                {
                    outcome = CrudOutcome::Save;
                }
                if ui.button("Cancel").clicked() {
                    outcome = CrudOutcome::Cancel;
                }
                if ui
                    .button("Reset")
                    .on_hover_text("Reset cave parameters to defaults")
                    .clicked()
                {
                    self.reset();
                }
                if self.editing_id.is_some() {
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

fn show_noise_variation_row(ui: &mut egui::Ui, var: &mut NoiseVariation) {
    ui.horizontal(|ui| {
        ui.label("Variation");
        ui.add(
            egui::DragValue::new(&mut var.range)
                .range(0..=128)
                .prefix("±")
                .suffix(" blk"),
        )
        .on_hover_text("Noise height variation amplitude in blocks");
        ui.add(
            egui::DragValue::new(&mut var.scale)
                .range(10.0..=1000.0)
                .speed(5.0)
                .max_decimals(0)
                .prefix("scale ")
                .suffix("%"),
        )
        .on_hover_text("Horizontal noise wavelength percentage");
        ui.add(
            egui::DragValue::new(&mut var.roughness)
                .range(0..=10)
                .prefix("rough "),
        )
        .on_hover_text("Noise roughness (0 = smooth, 10 = craggy)");
    });
}

/// Renders a live vertical cross-section preview of `cave` across a synthetic valley-to-mountain
/// terrain profile (`Y = -64..=320`, sea level `Y = 62`) using [`CaveLayer::eval_column`].
fn paint_cave_cross_section(ui: &mut egui::Ui, cave: &CaveLayer, size: egui::Vec2) {
    const MIN_Y: f32 = -64.0;
    const MAX_Y: f32 = 320.0;
    const WATER_Y: i32 = 62;
    const COLS: usize = 160;
    const MASK_START: usize = 14;
    const MASK_END: usize = 146;

    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        Rounding::same(8.0),
        Color32::from_rgb(0x16, 0x20, 0x33),
        Stroke::new(1.0_f32, theme::BORDER),
    );

    let axis_w = 34.0;
    let plot = Rect::from_min_max(
        pos2(rect.left() + axis_w, rect.top() + 8.0),
        pos2(rect.right() - 8.0, rect.bottom() - 8.0),
    );
    let y_to_px = |y: f32| -> f32 {
        let t = ((y - MIN_Y) / (MAX_Y - MIN_Y)).clamp(0.0, 1.0);
        plot.bottom() - t * plot.height()
    };

    // Sky backdrop inside the plot area.
    painter.rect_filled(
        plot,
        Rounding::same(4.0),
        Color32::from_rgb(0x1b, 0x2a, 0x42),
    );

    let col_w = plot.width() / COLS as f32;

    let sky_water = Color32::from_rgb(0x28, 0x6c, 0xc2);
    let grass_col = Color32::from_rgb(0x4b, 0x8f, 0x3c);
    let snow_col = Color32::from_rgb(0xdc, 0xe6, 0xf2);
    let dirt_col = Color32::from_rgb(0x7c, 0x56, 0x36);
    let stone_col = Color32::from_rgb(0x6d, 0x73, 0x7e);
    let deepslate_col = Color32::from_rgb(0x42, 0x47, 0x52);

    let cave_interior_col = match &cave.fill {
        CaveFillMode::CaveAir => Color32::from_rgb(0x0f, 0x11, 0x17),
        CaveFillMode::Air => Color32::from_rgb(0x18, 0x1d, 0x27),
        CaveFillMode::Light(lvl) => {
            let glow = 0x20 + (*lvl as u16 * 12).min(180) as u8;
            Color32::from_rgb(glow, (glow as u16 * 9 / 10) as u8, 0x28)
        }
        CaveFillMode::Custom(mat) => block_preview_colour(mat.primary_block()),
    };
    let flood_col = if cave.flood_with_lava {
        Color32::from_rgb(0xef, 0x62, 0x1a)
    } else {
        Color32::from_rgb(0x26, 0x78, 0xd8)
    };
    let floor_accent = cave
        .floor_material
        .as_ref()
        .map(|m| block_preview_colour(m.primary_block()))
        .unwrap_or(Color32::from_rgb(0x34, 0xd3, 0x99));
    let ceil_accent = cave
        .ceiling_material
        .as_ref()
        .map(|m| block_preview_colour(m.primary_block()))
        .unwrap_or(Color32::from_rgb(0xa7, 0x8b, 0xfa));
    let wall_accent = cave
        .wall_material
        .as_ref()
        .map(|m| block_preview_colour(m.primary_block()))
        .unwrap_or(Color32::from_rgb(0xf5, 0x9e, 0x0b));

    for i in 0..COLS {
        let u = i as f32 / (COLS - 1) as f32;
        // Valley lake on left (~Y=44), rolling hill in center (~Y=95), mountain peak on right (~Y=195).
        let valley = 46.0 + 18.0 * (u * 3.1).sin().min(0.0);
        let hill = 42.0 * (-((u - 0.50) / 0.22).powi(2)).exp();
        let mountain = 148.0 * (-((u - 0.84) / 0.16).powi(2)).exp();
        let terrain_y = (valley + hill + mountain + 18.0 * u).round() as i32;

        let x0 = plot.left() + i as f32 * col_w;
        let x1 = (x0 + col_w + 0.5).min(plot.right());

        // Surface water lake where terrain dips below sea level.
        if terrain_y < WATER_Y {
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(x0, y_to_px(WATER_Y as f32)),
                    pos2(x1, y_to_px(terrain_y as f32)),
                ),
                0.0,
                sky_water,
            );
        }

        // Deepslate (-64..0)
        let deep_top = terrain_y.min(0);
        if deep_top > -64 {
            painter.rect_filled(
                Rect::from_min_max(pos2(x0, y_to_px(deep_top as f32)), pos2(x1, plot.bottom())),
                0.0,
                deepslate_col,
            );
        }
        // Stone (0..terrain-4)
        let stone_top = (terrain_y - 4).max(0);
        if stone_top > 0 {
            painter.rect_filled(
                Rect::from_min_max(pos2(x0, y_to_px(stone_top as f32)), pos2(x1, y_to_px(0.0))),
                0.0,
                stone_col,
            );
        }
        // Dirt/subsurface band
        let dirt_bot = (terrain_y - 4).max(-64);
        if terrain_y > dirt_bot {
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(x0, y_to_px(terrain_y as f32)),
                    pos2(x1, y_to_px(dirt_bot as f32)),
                ),
                0.0,
                dirt_col,
            );
        }
        // Top grass or mountain snow cap
        let cap_col = if terrain_y >= 150 {
            snow_col
        } else if terrain_y < WATER_Y {
            Color32::from_rgb(0x9a, 0x8e, 0x6e)
        } else {
            grass_col
        };
        painter.rect_filled(
            Rect::from_min_max(
                pos2(x0, y_to_px(terrain_y as f32 + 2.0)),
                pos2(x1, y_to_px((terrain_y - 1) as f32)),
            ),
            0.0,
            cap_col,
        );

        // Painted cave span evaluation via CaveLayer::eval_column.
        if (MASK_START..=MASK_END).contains(&i) {
            let edge_dist = (i - MASK_START).min(MASK_END - i) as f32;
            if let Some((fy, cy)) = cave.eval_column(i as i32 * 2, 0, terrain_y, edge_dist, 42) {
                let fy = fy.clamp(-64, 319);
                let cy = cy.clamp(-64, 319);
                let max_solid = if cave.remove_water_or_lava {
                    terrain_y.max(WATER_Y)
                } else {
                    terrain_y
                };
                let carve_top = cy.min(max_solid);
                if fy <= carve_top {
                    // Unflooded interior
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(x0, y_to_px(carve_top as f32 + 1.0)),
                            pos2(x1, y_to_px(fy as f32)),
                        ),
                        0.0,
                        cave_interior_col,
                    );

                    // Cave flooding (water or lava)
                    if cave.flood && cave.flood_level >= fy {
                        let flood_top = cave.flood_level.min(carve_top);
                        if flood_top >= fy {
                            painter.rect_filled(
                                Rect::from_min_max(
                                    pos2(x0, y_to_px(flood_top as f32 + 1.0)),
                                    pos2(x1, y_to_px(fy as f32)),
                                ),
                                0.0,
                                flood_col,
                            );
                        }
                    }

                    // Floor & ceiling linings (wall accent near tapered edges)
                    let is_bottom_wall =
                        cave.wall_bottom_width > 0 && edge_dist < cave.wall_bottom_width as f32;
                    let is_top_wall =
                        cave.wall_top_width > 0 && edge_dist < cave.wall_top_width as f32;
                    let floor_line = if is_bottom_wall && cave.wall_material.is_some() {
                        wall_accent
                    } else if cave.floor_material.is_some() || is_bottom_wall {
                        if is_bottom_wall {
                            wall_accent
                        } else {
                            floor_accent
                        }
                    } else {
                        Color32::from_rgb(0x4c, 0x56, 0x6a)
                    };
                    let ceil_line = if is_top_wall && cave.wall_material.is_some() {
                        wall_accent
                    } else if cave.ceiling_material.is_some() || is_top_wall {
                        if is_top_wall {
                            wall_accent
                        } else {
                            ceil_accent
                        }
                    } else {
                        Color32::from_rgb(0x4c, 0x56, 0x6a)
                    };

                    let fy_px = y_to_px(fy as f32);
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(x0, fy_px),
                            pos2(x1, (fy_px + 2.0).min(plot.bottom())),
                        ),
                        0.0,
                        floor_line,
                    );
                    if cy <= max_solid {
                        let cy_px = y_to_px(carve_top as f32 + 1.0);
                        painter.rect_filled(
                            Rect::from_min_max(
                                pos2(x0, (cy_px - 2.0).max(plot.top())),
                                pos2(x1, cy_px),
                            ),
                            0.0,
                            ceil_line,
                        );
                    }
                }
            }
        }
    }

    // Horizontal Y-axis reference ticks (-64..320)
    for tick in [-64, 0, 62, 128, 192, 256, 320] {
        let py = y_to_px(tick as f32);
        let stroke = if tick == WATER_Y {
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(0x38, 0xbd, 0xf8, 95),
            )
        } else if tick == 0 {
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(0xe5, 0xe7, 0xeb, 60),
            )
        } else {
            Stroke::new(0.7_f32, Color32::from_white_alpha(24))
        };
        painter.line_segment([pos2(plot.left(), py), pos2(plot.right(), py)], stroke);
        painter.text(
            pos2(plot.left() - 4.0, py),
            Align2::RIGHT_CENTER,
            format!("{tick}"),
            FontId::proportional(9.5),
            if tick == WATER_Y {
                Color32::from_rgb(0x7d, 0xd3, 0xfc)
            } else {
                theme::MUTED
            },
        );
    }

    // Painted mask indicator bar at the bottom of the plot.
    let mask_x0 = plot.left() + MASK_START as f32 * col_w;
    let mask_x1 = plot.left() + MASK_END as f32 * col_w;
    painter.line_segment(
        [
            pos2(mask_x0, plot.bottom() - 2.0),
            pos2(mask_x1, plot.bottom() - 2.0),
        ],
        Stroke::new(2.5_f32, widgets::colour(cave.colour)),
    );
    painter.rect_stroke(
        plot,
        Rounding::same(4.0),
        Stroke::new(1.0_f32, theme::BORDER),
    );
}

// --------------------------------------------------- underground ores layer --

/// Custom Underground Ores layer editor with vanilla MC 1.21 ore preset import.
#[derive(Debug, Clone)]
pub struct OresLayerForm {
    pub editing_id: Option<String>,
    pub name: String,
    pub colour: [u8; 3],
    pub pattern: OverlayPattern,
    pub entries: Vec<OreEntry>,
}

impl Default for OresLayerForm {
    fn default() -> Self {
        let layer = OresLayer::new("", "Custom Ores");
        OresLayerForm {
            editing_id: None,
            name: layer.name,
            colour: layer.colour,
            pattern: layer.pattern,
            entries: layer.entries,
        }
    }
}

impl OresLayerForm {
    pub fn from_existing(layer: &OresLayer) -> Self {
        OresLayerForm {
            editing_id: Some(layer.id.clone()),
            name: layer.name.clone(),
            colour: layer.colour,
            pattern: layer.pattern,
            entries: layer.entries.clone(),
        }
    }

    /// Replaces the ore table with authentic Minecraft 1.21 Overworld ore rules.
    pub fn import_vanilla_ores(&mut self) {
        self.entries = OresLayer::vanilla_minecraft_ores();
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Enter a name for this ores layer.".into());
        }
        if self.entries.iter().any(|e| e.block.trim().is_empty()) {
            return Err("Every ore entry must have a block ID (e.g. minecraft:iron_ore).".into());
        }
        Ok(())
    }

    pub fn to_custom_layer(&self, id: String) -> Result<CustomLayer, String> {
        self.validate()?;
        let entries = self
            .entries
            .iter()
            .map(|e| {
                let min_y = e.min_y.min(e.max_y).clamp(-64, 320);
                let max_y = e.min_y.max(e.max_y).clamp(-64, 320);
                let deepslate_block = e
                    .deepslate_block
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| BlockSpec::parse(s).to_string());
                OreEntry {
                    block: BlockSpec::parse(&e.block).to_string(),
                    deepslate_block,
                    colour: e.colour,
                    intensity: e.intensity.clamp(0.0, 100.0),
                    variation: e.variation.clamp(0.0, 50.0),
                    vein_size: e.vein_size.clamp(1, 64),
                    min_y,
                    max_y,
                    distribution: e.distribution,
                }
            })
            .collect();
        Ok(CustomLayer::Ores(OresLayer {
            id,
            name: self.name.trim().to_owned(),
            colour: self.colour,
            pattern: self.pattern,
            entries,
        }))
    }

    pub fn show(&mut self, ctx: &egui::Context) -> CrudOutcome {
        let mut outcome = CrudOutcome::Open;
        let title = if self.editing_id.is_some() {
            "Edit Custom Ores Layer"
        } else {
            "New Custom Ores Layer"
        };
        let max_w = (ctx.screen_rect().width() - 32.0).clamp(680.0, 920.0);

        modal(ctx, title, max_w, |ui| {
            egui::Grid::new("ores_header")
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

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("ORES ({})", self.entries.len()))
                        .small()
                        .strong()
                        .color(theme::MUTED),
                );
                ui.add_space(8.0);
                if icons::icon_button(ui, Icon::Ores, "Import Vanilla MC 1.21 Ores", false)
                    .on_hover_text(
                        "Replace table with authentic Minecraft 1.21 Overworld ore generation rules",
                    )
                    .clicked()
                {
                    self.import_vanilla_ores();
                }
                if ui.button("+ Add Ore").clicked() {
                    self.entries.push(OreEntry {
                        block: "minecraft:iron_ore".into(),
                        deepslate_block: Some("minecraft:deepslate_iron_ore".into()),
                        colour: [0xd8, 0xaf, 0x93],
                        intensity: 5.0,
                        variation: 15.0,
                        vein_size: 8,
                        min_y: -64,
                        max_y: 64,
                        distribution: OreDistribution::Uniform,
                    });
                }
            });

            ui.add_space(4.0);
            let mut remove_idx: Option<usize> = None;

            egui::ScrollArea::vertical()
                .id_salt("ores_entries_scroll")
                .min_scrolled_height(280.0)
                .max_height(340.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.entries.is_empty() {
                        ui.label(
                            RichText::new(
                                "No ore entries yet. Click Import Vanilla MC 1.21 Ores or + Add Ore above.",
                            )
                            .small()
                            .color(theme::MUTED),
                        );
                    }
                    ui.spacing_mut().item_spacing.y = 5.0;
                    // Compute fixed card inner width once before the loop so all ore cards align
                    // uniformly and clear floating scrollbars without expanding ScrollArea.
                    let scroll_reserve = if ui.spacing().scroll.floating {
                        ui.spacing().scroll.bar_width + 2.0
                    } else {
                        0.0
                    };
                    let card_inner_w = (ui.available_width() - scroll_reserve - 16.0).max(480.0);
                    for (idx, entry) in self.entries.iter_mut().enumerate() {
                        ui.push_id(idx, |ui| {
                            egui::Frame::none()
                                .fill(theme::BG)
                                .rounding(Rounding::same(7.0))
                                .stroke(Stroke::new(1.0_f32, theme::BORDER))
                                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                .show(ui, |ui| {
                                    ui.set_width(card_inner_w);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.color_edit_button_srgb(&mut entry.colour);
                                        blocks::block_id_edit(
                                            ui,
                                            ("ore_block", idx),
                                            &mut entry.block,
                                            "minecraft:diamond_ore",
                                            210.0,
                                        )
                                        .on_hover_text("Primary ore block ID");

                                        let mut deep_text =
                                            entry.deepslate_block.clone().unwrap_or_default();
                                        let deep_resp = blocks::block_id_edit(
                                            ui,
                                            ("ore_deepslate_block", idx),
                                            &mut deep_text,
                                            "deepslate variant (optional)",
                                            220.0,
                                        )
                                        .on_hover_text(
                                            "Optional variant substituted when replacing deepslate",
                                        );
                                        if deep_resp.changed() {
                                            entry.deepslate_block = if deep_text.trim().is_empty() {
                                                None
                                            } else {
                                                Some(deep_text)
                                            };
                                        }

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if icons::square_icon_button(
                                                    ui,
                                                    Icon::Close,
                                                    10.0,
                                                    vec2(22.0, 22.0),
                                                    5.0,
                                                    false,
                                                )
                                                .on_hover_text("Remove ore entry")
                                                .clicked()
                                                {
                                                    remove_idx = Some(idx);
                                                }
                                            },
                                        );
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.label(
                                            RichText::new("Intensity").small().color(theme::MUTED),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut entry.intensity)
                                                .range(0.0..=100.0)
                                                .speed(0.25)
                                                .max_decimals(1)
                                                .suffix("%"),
                                        );
                                        ui.label(
                                            RichText::new("Var").small().color(theme::MUTED),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut entry.variation)
                                                .range(0.0..=50.0)
                                                .speed(0.5)
                                                .max_decimals(1)
                                                .suffix("%"),
                                        );
                                        ui.label(
                                            RichText::new("Vein").small().color(theme::MUTED),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut entry.vein_size)
                                                .range(1..=64),
                                        );
                                        egui::ComboBox::from_id_salt(("ore_dist", idx))
                                            .selected_text(match entry.distribution {
                                                OreDistribution::Uniform => "Uniform",
                                                OreDistribution::Triangle => "Triangle",
                                            })
                                            .width(88.0)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    &mut entry.distribution,
                                                    OreDistribution::Uniform,
                                                    "Uniform",
                                                );
                                                ui.selectable_value(
                                                    &mut entry.distribution,
                                                    OreDistribution::Triangle,
                                                    "Triangle",
                                                );
                                            });
                                        ui.label(RichText::new("Y").small().color(theme::MUTED));
                                        ui.add(
                                            egui::DragValue::new(&mut entry.min_y)
                                                .range(-64..=320)
                                                .prefix("min "),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut entry.max_y)
                                                .range(-64..=320)
                                                .prefix("max "),
                                        );
                                        if entry.min_y > entry.max_y {
                                            entry.max_y = entry.min_y;
                                        }
                                    });
                                });
                        });
                    }
                });

            if let Some(idx) = remove_idx {
                self.entries.remove(idx);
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

    #[test]
    fn cave_layer_form_conversion_and_reset() {
        let mut form = CaveLayerForm::default();
        assert!(form.validate().is_ok());

        form.name = "Lava Grotto".into();
        form.ceiling_mode = CeilingMode::FixedDepth;
        form.ceiling_level = 12;
        form.ceiling_has_material = true;
        form.ceiling_material = MixedMaterial::simple("basalt");
        form.floor_mode = FloorMode::OppositeOfTerrain;
        form.floor_level = 40;
        form.wall_bottom_width = 6;
        form.wall_top_width = 3;
        form.flood = true;
        form.flood_level = 24;
        form.flood_with_lava = true;
        form.fill_kind = CaveFillKind::Light;
        form.fill_light = 12;

        let layer = form.to_custom_layer("lava_grotto".into()).unwrap();
        let CustomLayer::Cave(cave) = layer else {
            panic!("expected Cave custom layer");
        };
        assert_eq!(cave.name, "Lava Grotto");
        assert_eq!(cave.ceiling_mode, CeilingMode::FixedDepth);
        assert_eq!(
            cave.ceiling_material.as_ref().unwrap().primary_block(),
            "minecraft:basalt"
        );
        assert_eq!(cave.floor_mode, FloorMode::OppositeOfTerrain);
        assert_eq!(cave.wall_bottom_width, 6);
        assert_eq!(cave.wall_top_width, 3);
        assert!(cave.flood && cave.flood_with_lava && cave.flood_level == 24);
        assert_eq!(cave.fill, CaveFillMode::Light(12));

        // Round-trip via from_existing preserves settings.
        let mut edited = CaveLayerForm::from_existing(&cave);
        assert_eq!(edited.editing_id.as_deref(), Some("lava_grotto"));
        assert_eq!(edited.fill_kind, CaveFillKind::Light);
        assert_eq!(edited.fill_light, 12);

        // Reset returns geometry/options to CaveLayer::new defaults while preserving id/name.
        edited.reset();
        let defaults = CaveLayer::new("lava_grotto", "Lava Grotto");
        assert_eq!(edited.editing_id.as_deref(), Some("lava_grotto"));
        assert_eq!(edited.name, "Lava Grotto");
        assert_eq!(edited.ceiling_mode, defaults.ceiling_mode);
        assert_eq!(edited.floor_mode, defaults.floor_mode);
        assert!(!edited.flood);
        assert_eq!(edited.fill_kind, CaveFillKind::CaveAir);
    }

    #[test]
    fn ores_layer_form_vanilla_import_and_conversion() {
        let mut form = OresLayerForm::default();
        assert_eq!(
            form.entries.len(),
            OresLayer::vanilla_minecraft_ores().len()
        );

        form.entries.clear();
        assert!(form.entries.is_empty());

        form.import_vanilla_ores();
        assert_eq!(form.entries.len(), 16);
        assert!(form
            .entries
            .iter()
            .any(|e| e.block == "minecraft:diamond_ore"
                && e.deepslate_block.as_deref() == Some("minecraft:deepslate_diamond_ore")));

        // Blank block ID fails validation.
        form.entries[0].block = "   ".into();
        assert!(form.validate().is_err());

        // Normalizes block IDs and swaps inverted Y bounds.
        form.entries[0].block = "coal_ore".into();
        form.entries[0].min_y = 200;
        form.entries[0].max_y = 100;
        let CustomLayer::Ores(ores) = form.to_custom_layer("my_ores".into()).unwrap() else {
            panic!("expected Ores custom layer");
        };
        assert_eq!(ores.entries[0].block, "minecraft:coal_ore");
        assert_eq!(ores.entries[0].min_y, 100);
        assert_eq!(ores.entries[0].max_y, 200);
    }

    #[test]
    fn object_attributes_form_round_trip_and_auto_offset() {
        use groundwork_core::ObjectBlock;

        let obj = CustomObject {
            name: "Oak".into(),
            dimensions: [5, 6, 5],
            offset: [0, 0, 0],
            blocks: vec![
                ObjectBlock {
                    dx: 0,
                    dy: 2,
                    dz: 0,
                    block: "minecraft:oak_log".into(),
                },
                ObjectBlock {
                    dx: 4,
                    dy: 7,
                    dz: 4,
                    block: "minecraft:oak_leaves".into(),
                },
            ],
            ..CustomObject::default()
        };
        let parent = CustomObjectLayerForm {
            objects: vec![obj],
            ..Default::default()
        };

        let mut attrs = ObjectAttributesForm::open(parent, 0).expect("valid index");
        attrs.object.auto_offset();
        assert_eq!(attrs.object.offset, [-2, -2, -2]);
        attrs.object.placement = ObjectPlacement::FixedHeight;
        attrs.object.height_offset = 90;
        attrs.random_y_enabled = true;
        attrs.random_y_value = 5;
        attrs.object.leaf_decay = LeafDecayMode::Decay;
        attrs.object.waterlogging = WaterlogMode::AsExported;
        attrs.object.collide_mode = CollideMode::AllBlocks;
        attrs.object.replace_underground = ReplaceUnderground::IfSolid;
        attrs.replace_with_air_enabled = true;
        attrs.replace_with_air_block = "sponge".into();

        let updated_parent = attrs.commit();
        let saved = &updated_parent.objects[0];
        assert_eq!(saved.offset, [-2, -2, -2]);
        assert_eq!(saved.placement, ObjectPlacement::FixedHeight);
        assert_eq!(saved.height_offset, 90);
        assert_eq!(saved.random_y_variation, 5);
        assert_eq!(saved.leaf_decay, LeafDecayMode::Decay);
        assert_eq!(saved.waterlogging, WaterlogMode::AsExported);
        assert_eq!(saved.collide_mode, CollideMode::AllBlocks);
        assert_eq!(saved.replace_underground, ReplaceUnderground::IfSolid);
        assert_eq!(saved.replace_with_air.as_deref(), Some("minecraft:sponge"));

        // ExportForm defaults free_memory to false.
        let export_form = ExportForm::new("MyWorld");
        assert!(!export_form.free_memory);
    }

    #[test]
    fn mixed_material_editor_rows_have_uniform_width_and_aligned_close_buttons() {
        let make_rows = |count: usize| -> Vec<MaterialRow> {
            let blocks = [
                "minecraft:air",
                "minecraft:moss_block",
                "minecraft:cobblestone",
                "minecraft:deepslate_bricks",
                "minecraft:waxed_weathered_cut_copper_stairs[facing=north]",
                "minecraft:polished_blackstone_brick_wall",
            ];
            let weights = [1, 50, 500, 1000, 10_000, 250];
            let scales = [1.0, 16.0, 64.5, 128.0, 256.0, 8.5];
            (0..count)
                .map(|i| MaterialRow {
                    block: blocks[i % blocks.len()].into(),
                    occurrence: weights[i % weights.len()],
                    scale: scales[i % scales.len()],
                })
                .collect()
        };

        let modes = [
            MaterialMode::Simple,
            MaterialMode::Blobs,
            MaterialMode::Noise,
            MaterialMode::Layered,
        ];

        for mode in modes {
            for container_w in [464.0_f32, 312.0_f32] {
                let ctx = egui::Context::default();
                theme::apply(&ctx);

                // Measure 1-row baseline width, then grow to 6 rows and 20 rows across frames.
                let mut baseline_total_w = None;
                for row_count in [1usize, 6, 20] {
                    let mut material = MixedMaterial {
                        mode,
                        rows: make_rows(row_count),
                        layer_scale: 4.0,
                    };
                    let mut recorded = Vec::new();
                    let mut total_w = 0.0;

                    for _frame in 0..3 {
                        recorded.clear();
                        let _ = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(Rect::from_min_size(
                                    Pos2::ZERO,
                                    vec2(1280.0, 800.0),
                                )),
                                ..Default::default()
                            },
                            |ctx| {
                                egui::Window::new("mixed_mat_test")
                                    .fixed_size([container_w, 0.0])
                                    .show(ctx, |ui| {
                                        ui.set_width(container_w);
                                        let resp = ui.vertical(|ui| {
                                            ui.set_width(container_w);
                                            show_mixed_material_editor_measured(
                                                ui,
                                                "test_mixed",
                                                &mut material,
                                                Some(&mut recorded),
                                            );
                                        });
                                        total_w = resp.response.rect.width();
                                    });
                            },
                        );
                    }

                    assert_eq!(recorded.len(), row_count);

                    let expected_total = *baseline_total_w.get_or_insert(total_w);
                    assert!(
                        (total_w - expected_total).abs() <= 0.5,
                        "mode={mode:?} container={container_w} rows={row_count}: total width grew from {expected_total} to {total_w}"
                    );
                    assert!(
                        total_w <= container_w + 0.5,
                        "mode={mode:?} container={container_w} rows={row_count}: total width {total_w} exceeded container {container_w}"
                    );

                    let first = recorded[0];
                    for (idx, m) in recorded.iter().enumerate() {
                        assert!(
                            (m.row_rect.width() - first.row_rect.width()).abs() <= 0.5,
                            "mode={mode:?} container={container_w} rows={row_count} row {idx}: row width {} != row 0 width {}",
                            m.row_rect.width(),
                            first.row_rect.width()
                        );
                        assert!(
                            (m.block_rect.width() - first.block_rect.width()).abs() <= 0.5,
                            "mode={mode:?} container={container_w} rows={row_count} row {idx}: block input width {} != row 0 width {}",
                            m.block_rect.width(),
                            first.block_rect.width()
                        );
                        assert!(
                            (m.close_rect.left() - first.close_rect.left()).abs() <= 0.5
                                && (m.close_rect.right() - first.close_rect.right()).abs() <= 0.5,
                            "mode={mode:?} container={container_w} rows={row_count} row {idx}: close button X [{}, {}] misaligned vs row 0 [{}, {}]",
                            m.close_rect.left(),
                            m.close_rect.right(),
                            first.close_rect.left(),
                            first.close_rect.right()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn ground_cover_and_cave_and_ores_dialogs_do_not_grow_width_with_many_rows() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // GroundCoverLayerForm: 1 row vs 15 rows in Blobs mode keeps the exact same modal width.
        let measure_ground_cover = |rows: usize| -> f32 {
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let mut form = GroundCoverLayerForm::default();
            form.material.mode = MaterialMode::Blobs;
            form.material.rows = (0..rows)
                .map(|i| MaterialRow {
                    block: format!("minecraft:stone_{i}"),
                    occurrence: 1000,
                    scale: 16.0,
                })
                .collect();
            for _ in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        let _ = form.show(ctx);
                    },
                );
            }
            ctx.memory(|m| m.area_rect(egui::Id::new("New ground cover layer")))
                .expect("ground cover modal rect")
                .width()
        };
        let gc_1 = measure_ground_cover(1);
        let gc_15 = measure_ground_cover(15);
        assert!(
            (gc_15 - gc_1).abs() <= 0.5,
            "GroundCoverLayerForm modal width grew from {gc_1} (1 row) to {gc_15} (15 rows)"
        );

        // CaveLayerForm: enabling ceiling material with 12 rows does not widen the modal.
        let measure_cave = |rows: usize| -> f32 {
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let mut form = CaveLayerForm {
                ceiling_has_material: true,
                ceiling_material: MixedMaterial {
                    mode: MaterialMode::Blobs,
                    rows: (0..rows)
                        .map(|i| MaterialRow {
                            block: format!("minecraft:deepslate_{i}"),
                            occurrence: 1000,
                            scale: 16.0,
                        })
                        .collect(),
                    layer_scale: 4.0,
                },
                ..Default::default()
            };
            for _ in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        let _ = form.show(ctx);
                    },
                );
            }
            ctx.memory(|m| m.area_rect(egui::Id::new("New Cave/Tunnel Layer")))
                .expect("cave modal rect")
                .width()
        };
        let cave_1 = measure_cave(1);
        let cave_12 = measure_cave(12);
        assert!(
            (cave_12 - cave_1).abs() <= 0.5,
            "CaveLayerForm modal width grew from {cave_1} (1 row) to {cave_12} (12 rows)"
        );

        // OresLayerForm: 1 entry vs 16 vanilla entries keeps the exact same modal width.
        let measure_ores = |vanilla: bool| -> f32 {
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let mut form = OresLayerForm::default();
            if !vanilla {
                form.entries.truncate(1);
            }
            for _ in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        let _ = form.show(ctx);
                    },
                );
            }
            ctx.memory(|m| m.area_rect(egui::Id::new("New Custom Ores Layer")))
                .expect("ores modal rect")
                .width()
        };
        let ores_1 = measure_ores(false);
        let ores_16 = measure_ores(true);
        assert!(
            (ores_16 - ores_1).abs() <= 0.5,
            "OresLayerForm modal width grew from {ores_1} (1 row) to {ores_16} (16 rows)"
        );
    }
}
