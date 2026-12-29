//! Application state and the per-frame UI.

use crate::canvas::{BrushOutline, BrushOverlay, MapView, Overlay};
use crate::dialogs::{
    self, CaveLayerForm, CrudOutcome, CustomObjectLayerForm, CustomTerrainForm, Dialog, ExportForm,
    GroundCoverLayerForm, ImportMcForm, MergeMcForm, NewWorldForm, ObjectAttributesForm,
    ObjectLayerOutcome, OresLayerForm, Outcome, PendingAction, PlantsLayerForm,
};
use crate::icons::{self, Icon};
use crate::prefs::{DirKind, UserPrefs};
use crate::theme;
use crate::tools::{self, Brush, BrushShape, CustomLayerPaint, PaintSettings, StrokeState, Tool};
use crate::widgets::{self, TerrainPickerAction};
use eframe::egui::{self, vec2, Key, KeyboardShortcut, Modifiers, PointerButton, RichText, Sense};
use groundwork_core::brush::{self, CustomBrush};
use groundwork_core::erosion::{self, ErosionOptions};
use groundwork_core::generate::generate;
use groundwork_core::layers::DataSize;
use groundwork_core::ops::{self, Falloff};
use groundwork_core::render::{self, RenderCustom};
use groundwork_core::{
    biomes, layers, CustomLayer, Dimension, DimensionKind, GameMode, Terrain, World,
};
use groundwork_export::{ExportOptions, ExportReport, ImportStats, MergeStats};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const OVERWORLD: DimensionKind = DimensionKind::Overworld;
const CUSTOM_BRUSH_THUMB_SIZE: u32 = 48;

/// Loaded custom PNG brush paired with its cached UI thumbnail texture.
struct CustomBrushEntry {
    brush: Arc<CustomBrush>,
    thumb: egui::TextureHandle,
}

/// An open world plus its file and history.
struct Document {
    world: World,
    path: Option<PathBuf>,
    dirty: bool,
    undo: Vec<World>,
    redo: Vec<World>,
}

impl Document {
    fn new(world: World, path: Option<PathBuf>, dirty: bool) -> Self {
        Document {
            world,
            path,
            dirty,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// Snapshots share unchanged tiles, so an undo step only costs the tiles
    /// that stroke touched.
    fn undo_limit(&self) -> usize {
        100
    }

    fn snapshot(&mut self) {
        if self.undo.len() >= self.undo_limit() {
            self.undo.remove(0);
        }
        self.undo.push(self.world.clone());
        self.redo.clear();
    }

    fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(previous) => {
                self.redo.push(std::mem::replace(&mut self.world, previous));
                self.dirty = true;
                true
            }
            None => false,
        }
    }

    fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(std::mem::replace(&mut self.world, next));
                self.dirty = true;
                true
            }
            None => false,
        }
    }

    fn title(&self) -> String {
        format!("{}{}", self.world.name, if self.dirty { " •" } else { "" })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ToastKind {
    Info,
    Success,
    Error,
}

struct Toast {
    text: String,
    kind: ToastKind,
    born: Instant,
}

struct ExportJob {
    rx: mpsc::Receiver<Result<ExportReport, String>>,
    progress: Arc<(AtomicUsize, AtomicUsize)>,
    started: Instant,
    target: PathBuf,
}

enum LeanExportStatus {
    Running {
        rx: mpsc::Receiver<Result<ExportReport, String>>,
        progress: Arc<(AtomicUsize, AtomicUsize)>,
    },
    Finished {
        elapsed_secs: f32,
        result: Result<ExportReport, String>,
    },
}

/// Minimal low-RAM export session where the editor document and textures are unloaded
/// while the export runs in a background thread.
struct LeanExportState {
    world_name: String,
    target: PathBuf,
    started: Instant,
    /// Saved `.gwork` path used by "Reopen Project" after export finishes.
    reopen_path: PathBuf,
    /// True if `reopen_path` is a temporary snapshot created for an unsaved world.
    is_temp_snapshot: bool,
    status: LeanExportStatus,
}

/// Minecraft save import running in the background with `(done, total)` chunk progress.
struct ImportJob {
    rx: mpsc::Receiver<Result<(World, ImportStats), String>>,
    progress: Arc<(AtomicUsize, AtomicUsize)>,
    started: Instant,
}

/// Non-destructive Minecraft save merge running in the background with `(done, total)` progress.
struct MergeJob {
    rx: mpsc::Receiver<Result<MergeStats, String>>,
    progress: Arc<(AtomicUsize, AtomicUsize)>,
    started: Instant,
    target: PathBuf,
}

/// Whole-map erosion running in the background.
struct ErodeJob {
    rx: mpsc::Receiver<(Dimension, usize)>,
    started: Instant,
    /// Which document it was started on; a result for another is dropped.
    document: u64,
}

pub struct App {
    doc: Option<Document>,
    /// Counts documents opened, to tell them apart.
    document: u64,
    erode_job: Option<ErodeJob>,
    /// Raindrops per column for "Erode whole map".
    erode_amount: f32,
    erode_runs: u64,
    tool: Tool,
    brush: Brush,
    paint: PaintSettings,
    custom_brushes: Vec<CustomBrushEntry>,
    selected_custom_brush: Option<usize>,
    only_on_search: String,
    except_on_search: String,
    view: MapView,
    stroke: Option<StrokeState>,
    hover: Option<(i32, i32)>,
    dialog: Option<Dialog>,
    export_job: Option<ExportJob>,
    lean_export: Option<LeanExportState>,
    import_job: Option<ImportJob>,
    merge_job: Option<MergeJob>,
    toasts: Vec<Toast>,
    allow_close: bool,
    /// Persistent user preferences (last-used directories for file/folder pickers).
    prefs: UserPrefs,
    /// Last window title sent; resending it every frame makes the window
    /// system wake the app again, so it would never go idle.
    window_title: String,
}

impl App {
    /// `file` is a world to open at startup, e.g. from the command line.
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>) -> Self {
        theme::apply(&cc.egui_ctx);
        let mut app = App {
            doc: None,
            document: 0,
            erode_job: None,
            erode_amount: 1.0,
            erode_runs: 0,
            tool: Tool::Raise,
            brush: Brush::default(),
            paint: PaintSettings::default(),
            custom_brushes: Vec::new(),
            selected_custom_brush: None,
            only_on_search: String::new(),
            except_on_search: String::new(),
            view: MapView::default(),
            stroke: None,
            hover: None,
            dialog: None,
            export_job: None,
            lean_export: None,
            import_job: None,
            merge_job: None,
            toasts: Vec::new(),
            allow_close: false,
            prefs: UserPrefs::load(),
            window_title: String::new(),
        };
        app.reload_custom_brushes(&cc.egui_ctx);
        if let Some(path) = file {
            app.open_path(path);
        }
        app
    }

    fn make_brush_thumb(ctx: &egui::Context, brush: &CustomBrush) -> egui::TextureHandle {
        let size = CUSTOM_BRUSH_THUMB_SIZE as usize;
        let rgba = brush.thumbnail_rgba(CUSTOM_BRUSH_THUMB_SIZE);
        let image = egui::ColorImage::from_rgba_unmultiplied([size, size], &rgba);
        let id = match &brush.path {
            Some(path) => format!("custom_brush:{}", path.display()),
            None => format!("custom_brush:{}", brush.name),
        };
        ctx.load_texture(id, image, egui::TextureOptions::LINEAR)
    }

    fn reload_custom_brushes(&mut self, ctx: &egui::Context) {
        let prev_path = self.brush.custom.as_ref().and_then(|b| b.path.clone());
        let prev_name = self.brush.custom.as_ref().map(|b| b.name.clone());

        let loaded = brush::default_brushes_dir()
            .map(|dir| brush::load_brushes_from_dir(&dir))
            .unwrap_or_default();

        self.custom_brushes = loaded
            .into_iter()
            .map(|brush| {
                let thumb = Self::make_brush_thumb(ctx, &brush);
                CustomBrushEntry { brush, thumb }
            })
            .collect();

        let matched = prev_path
            .as_ref()
            .and_then(|p| {
                self.custom_brushes
                    .iter()
                    .position(|e| e.brush.path.as_ref() == Some(p))
            })
            .or_else(|| {
                prev_name.as_ref().and_then(|name| {
                    self.custom_brushes
                        .iter()
                        .position(|e| e.brush.name == *name)
                })
            });

        self.selected_custom_brush =
            matched.or_else(|| (!self.custom_brushes.is_empty()).then_some(0));
        self.brush.custom = self
            .selected_custom_brush
            .and_then(|idx| self.custom_brushes.get(idx))
            .map(|e| Arc::clone(&e.brush));
    }

    fn select_custom_brush(&mut self, idx: usize) {
        if let Some(entry) = self.custom_brushes.get(idx) {
            self.selected_custom_brush = Some(idx);
            self.brush.custom = Some(Arc::clone(&entry.brush));
            self.brush.shape = BrushShape::Custom;
        }
    }

    fn import_custom_brush(&mut self, ctx: &egui::Context) {
        let default_dir = brush::default_brushes_dir();
        let mut picker = rfd::FileDialog::new().add_filter("PNG image", &["png"]);
        if let Some(dir) = self
            .prefs
            .initial_dir(DirKind::Brushes, default_dir.as_deref())
        {
            picker = picker.set_directory(dir);
        }
        let Some(src) = picker.pick_file() else {
            return;
        };
        self.prefs.remember_file(DirKind::Brushes, &src);
        let Some(dir) = default_dir else {
            self.toast(
                ToastKind::Error,
                "Couldn't determine the custom brushes folder.",
            );
            return;
        };
        match brush::import_brush_png(&src, &dir) {
            Ok(imported) => {
                let imported_path = imported.path.clone();
                let name = imported.name.clone();
                let (w, h) = (imported.width, imported.height);
                self.reload_custom_brushes(ctx);
                if let Some(idx) = self
                    .custom_brushes
                    .iter()
                    .position(|e| e.brush.path == imported_path)
                    .or_else(|| {
                        self.custom_brushes
                            .iter()
                            .position(|e| e.brush.name == name)
                    })
                {
                    self.select_custom_brush(idx);
                } else {
                    let thumb = Self::make_brush_thumb(ctx, &imported);
                    let idx = self.custom_brushes.len();
                    self.custom_brushes.push(CustomBrushEntry {
                        brush: imported,
                        thumb,
                    });
                    self.select_custom_brush(idx);
                }
                self.toast(
                    ToastKind::Success,
                    format!("Imported custom brush \"{name}\" ({w}×{h})"),
                );
            }
            Err(e) => {
                self.toast(ToastKind::Error, format!("Couldn't import brush: {e}"));
            }
        }
    }

    fn toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.toasts.push(Toast {
            text: text.into(),
            kind,
            born: Instant::now(),
        });
    }

    fn dirty(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.dirty)
    }

    fn is_mc_io_busy(&self) -> bool {
        self.export_job.is_some()
            || self.lean_export.is_some()
            || self.import_job.is_some()
            || self.merge_job.is_some()
    }

    // ---------------------------------------------------------- actions --

    fn request(&mut self, action: PendingAction) {
        if self.dirty() {
            self.dialog = Some(Dialog::Confirm(action));
        } else {
            self.perform(action);
        }
    }

    fn perform(&mut self, action: PendingAction) {
        match action {
            PendingAction::New => self.dialog = Some(Dialog::NewWorld(NewWorldForm::default())),
            PendingAction::Open => self.open(),
            PendingAction::ImportMinecraft => {
                self.dialog = Some(Dialog::ImportMinecraft(ImportMcForm::new()));
            }
            PendingAction::ImportHeightMap(form) => self.import_height_map(&form),
            PendingAction::Quit => self.allow_close = true,
        }
    }

    fn set_document(&mut self, doc: Document) {
        self.doc = Some(doc);
        self.document += 1;
        self.view.reset();
        self.stroke = None;
        self.reconcile_paint_selection();
    }

    /// Ensures the selected custom layer / custom terrain still exists in the active world.
    fn reconcile_paint_selection(&mut self) {
        let Some(doc) = self.doc.as_ref() else {
            return;
        };
        let valid_custom = self
            .paint
            .custom_layer_id
            .as_deref()
            .is_some_and(|id| doc.world.custom_layer(id).is_some());
        if !valid_custom {
            self.paint.custom_layer_id = doc.world.custom_layers.first().map(|l| l.id().to_owned());
        }
        if let Some(slot) = self.paint.terrain.custom_slot() {
            if doc.world.custom_terrain(slot).is_none() {
                self.paint.terrain = Terrain::Sand;
            }
        }
    }

    fn save_custom_terrain(&mut self, form: &CustomTerrainForm) {
        let Some(doc) = self.doc.as_mut() else {
            self.dialog = None;
            return;
        };
        let slot = match form.editing_slot {
            Some(s) => s,
            None => match dialogs::first_unused_custom_terrain_slot(&doc.world.custom_terrains) {
                Some(s) => s,
                None => {
                    self.toast(ToastKind::Error, "All 96 custom terrain slots are in use.");
                    return;
                }
            },
        };
        let ct = match form.to_custom_terrain(slot) {
            Ok(ct) => ct,
            Err(e) => {
                self.toast(ToastKind::Error, e);
                return;
            }
        };
        let is_new = form.editing_slot.is_none();
        let name = ct.name.clone();
        let terrain = ct.terrain();
        doc.snapshot();
        doc.world.set_custom_terrain(ct);
        doc.dirty = true;
        self.view.bump_custom_rev();
        if let Some(t) = terrain {
            self.paint.terrain = t;
        }
        self.dialog = None;
        self.toast(
            ToastKind::Success,
            if is_new {
                format!("Created custom terrain \"{name}\" (#{slot})")
            } else {
                format!("Updated custom terrain \"{name}\"")
            },
        );
    }

    fn delete_custom_terrain(&mut self, slot: u8) {
        let Some(doc) = self.doc.as_mut() else {
            self.dialog = None;
            return;
        };
        if doc.world.custom_terrain(slot).is_none() {
            self.dialog = None;
            return;
        }
        doc.snapshot();
        let removed = doc.world.remove_custom_terrain(slot);
        doc.dirty = true;
        self.view.bump_custom_rev();
        if self.paint.terrain.custom_slot() == Some(slot) {
            self.paint.terrain = Terrain::Grass;
        }
        self.dialog = None;
        if let Some(ct) = removed {
            self.toast(
                ToastKind::Info,
                format!("Deleted custom terrain \"{}\"", ct.name),
            );
        }
    }

    fn save_custom_layer(&mut self, layer_result: Result<CustomLayer, String>, is_new: bool) {
        let layer = match layer_result {
            Ok(l) => l,
            Err(e) => {
                self.toast(ToastKind::Error, e);
                return;
            }
        };
        let Some(doc) = self.doc.as_mut() else {
            self.dialog = None;
            return;
        };
        let id = layer.id().to_owned();
        let name = layer.name().to_owned();
        doc.snapshot();
        let ok = if is_new {
            doc.world.add_custom_layer(layer)
        } else {
            doc.world.update_custom_layer(layer)
        };
        if !ok {
            doc.undo.pop();
            self.toast(
                ToastKind::Error,
                format!("Couldn't save custom layer \"{name}\"."),
            );
            return;
        }
        doc.dirty = true;
        self.view.bump_custom_rev();
        self.paint.custom_layer_id = Some(id);
        self.tool = Tool::CustomLayer;
        self.view.view = render::View::Terrain;
        self.dialog = None;
        self.toast(
            ToastKind::Success,
            if is_new {
                format!("Created custom layer \"{name}\"")
            } else {
                format!("Updated custom layer \"{name}\"")
            },
        );
    }

    fn delete_custom_layer(&mut self, id: &str) {
        let Some(doc) = self.doc.as_mut() else {
            self.dialog = None;
            return;
        };
        if doc.world.custom_layer(id).is_none() {
            self.dialog = None;
            return;
        }
        doc.snapshot();
        let removed = doc.world.remove_custom_layer(id);
        doc.dirty = true;
        self.view.bump_custom_rev();
        if self.paint.custom_layer_id.as_deref() == Some(id) {
            self.paint.custom_layer_id = doc.world.custom_layers.first().map(|l| l.id().to_owned());
        }
        self.dialog = None;
        if let Some(layer) = removed {
            self.toast(
                ToastKind::Info,
                format!("Deleted custom layer \"{}\"", layer.name()),
            );
        }
    }

    fn open_edit_custom_layer(&mut self, id: &str) {
        let Some(layer) = self.doc.as_ref().and_then(|d| d.world.custom_layer(id)) else {
            return;
        };
        self.dialog = Some(match layer {
            CustomLayer::Objects(l) => {
                Dialog::CustomObjectLayer(CustomObjectLayerForm::from_existing(l))
            }
            CustomLayer::GroundCover(l) => {
                Dialog::GroundCoverLayer(GroundCoverLayerForm::from_existing(l))
            }
            CustomLayer::Plants(l) => Dialog::PlantsLayer(PlantsLayerForm::from_existing(l)),
            CustomLayer::Cave(l) => Dialog::CaveLayer(Box::new(CaveLayerForm::from_existing(l))),
            CustomLayer::Ores(l) => Dialog::OresLayer(OresLayerForm::from_existing(l)),
        });
    }

    fn create_world(&mut self, form: &NewWorldForm) {
        let options = form.options();
        match generate(&options) {
            Ok(dim) => {
                let mut world = World::new(form.name.trim(), options.seed, dim);
                world.spawn = (0, 0);
                self.paint.water_level = options.water_level;
                self.set_document(Document::new(world, None, true));
                self.dialog = None;
            }
            Err(e) => self.toast(ToastKind::Error, e),
        }
    }

    fn open(&mut self) {
        let fallback = self.doc.as_ref().and_then(|d| d.path.as_deref());
        let mut picker = rfd::FileDialog::new().add_filter("Groundwork world", &["gwork"]);
        if let Some(dir) = self.prefs.initial_dir(DirKind::Worlds, fallback) {
            picker = picker.set_directory(dir);
        }
        let Some(path) = picker.pick_file() else {
            return;
        };
        self.prefs.remember_file(DirKind::Worlds, &path);
        self.open_path(path);
    }

    fn open_path(&mut self, path: PathBuf) {
        match groundwork_core::io::load(&path) {
            Ok(world) => {
                self.toast(ToastKind::Info, format!("Opened {}", world.name));
                self.set_document(Document::new(world, Some(path), false));
            }
            Err(e) => self.toast(
                ToastKind::Error,
                format!("Couldn't open {}: {e}", path.display()),
            ),
        }
    }

    /// Returns true if the world was saved.
    fn save(&mut self, save_as: bool) -> bool {
        let Some(doc) = self.doc.as_mut() else {
            return false;
        };
        let path = match (&doc.path, save_as) {
            (Some(p), false) => p.clone(),
            _ => {
                let mut picker = rfd::FileDialog::new()
                    .add_filter("Groundwork world", &["gwork"])
                    .set_file_name(format!(
                        "{}.gwork",
                        dialogs::sanitize_filename(&doc.world.name)
                    ));
                if let Some(dir) = self.prefs.initial_dir(DirKind::Worlds, doc.path.as_deref()) {
                    picker = picker.set_directory(dir);
                }
                let picked = picker.save_file();
                match picked {
                    Some(p) => {
                        self.prefs.remember_file(DirKind::Worlds, &p);
                        p
                    }
                    None => return false,
                }
            }
        };
        match groundwork_core::io::save(&doc.world, &path) {
            Ok(()) => {
                doc.path = Some(path.clone());
                doc.dirty = false;
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.toast(ToastKind::Success, format!("Saved {name}"));
                true
            }
            Err(e) => {
                self.toast(ToastKind::Error, format!("Couldn't save: {e}"));
                false
            }
        }
    }

    fn import_height_map(&mut self, form: &dialogs::HeightMapForm) {
        use groundwork_core::heightmap::{import, HeightImage, ImportOptions};
        let path = PathBuf::from(form.path.trim());
        let image = match HeightImage::load(&path) {
            Ok(image) => image,
            Err(e) => return self.toast(ToastKind::Error, e),
        };
        let (w, h) = (
            image.width as f32 * form.scale,
            image.height as f32 * form.scale,
        );
        let tiles = ((w / 128.0).ceil() + 1.0) * ((h / 128.0).ceil() + 1.0);
        if tiles > 6400.0 {
            return self.toast(
                ToastKind::Error,
                format!("That would be {w:.0}×{h:.0} blocks; keep it within 10,240×10,240 (lower the scale)"),
            );
        }
        if form.new_world || self.doc.is_none() {
            let name = path
                .file_stem()
                .map_or("Imported".into(), |s| s.to_string_lossy().into_owned());
            let world = World::new(
                name,
                0,
                groundwork_core::Dimension::new(OVERWORLD, -64, 320, 0),
            );
            self.set_document(Document::new(world, None, true));
        }
        let doc = self.doc.as_mut().unwrap();
        doc.snapshot();
        let options = ImportOptions {
            x: -(w / 2.0) as i32,
            y: -(h / 2.0) as i32,
            scale: form.scale,
            low: form.low,
            high: form.high,
            terrain: form.terrain,
            water_level: form.water_level,
        };
        let changed = import(
            doc.world.dimension_mut(OVERWORLD).unwrap(),
            &image,
            &options,
        );
        doc.dirty = true;
        self.view.fit_pending = true;
        self.dialog = None;
        self.toast(
            ToastKind::Success,
            format!("Imported {changed} columns ({w:.0}×{h:.0} blocks)"),
        );
    }

    fn export_height_map(&mut self) {
        let Some(doc) = self.doc.as_ref() else { return };
        let mut picker = rfd::FileDialog::new()
            .add_filter("PNG image", &["png"])
            .set_file_name(format!(
                "{} heights.png",
                dialogs::sanitize_filename(&doc.world.name)
            ));
        if let Some(dir) = self.prefs.initial_dir(DirKind::Heightmaps, None) {
            picker = picker.set_directory(dir);
        }
        let Some(path) = picker.save_file() else {
            return;
        };
        self.prefs.remember_file(DirKind::Heightmaps, &path);
        let result =
            groundwork_core::heightmap::export_png(doc.world.dimension(OVERWORLD).unwrap())
                .and_then(|png| std::fs::write(&path, png).map_err(|e| e.to_string()));
        match result {
            Ok(()) => self.toast(
                ToastKind::Success,
                format!("Saved height map to {}", path.display()),
            ),
            Err(e) => self.toast(
                ToastKind::Error,
                format!("Couldn't export the height map: {e}"),
            ),
        }
    }

    fn start_export(&mut self, form: &ExportForm) {
        if self.is_mc_io_busy() {
            return;
        }
        let target = PathBuf::from(form.path.trim());
        let options = ExportOptions {
            outside: form.outside,
            overwrite: form.overwrite,
            version: form.version,
            threads: Some(form.cpu.threads()),
        };

        if form.free_memory {
            // Persist project safely to disk before unloading the editor copy.
            let (reopen_path, is_temp_snapshot) = {
                let Some(doc) = self.doc.as_mut() else { return };
                match &doc.path {
                    Some(p) if !doc.dirty => (p.clone(), false),
                    Some(p) => {
                        if let Err(e) = groundwork_core::io::save(&doc.world, p) {
                            self.toast(
                                ToastKind::Error,
                                format!("Couldn't save before lean export: {e}"),
                            );
                            return;
                        }
                        doc.dirty = false;
                        (p.clone(), false)
                    }
                    None => {
                        let temp_path = make_lean_export_temp_path();
                        if let Err(e) = groundwork_core::io::save(&doc.world, &temp_path) {
                            self.toast(
                                ToastKind::Error,
                                format!("Couldn't save temporary snapshot for lean export: {e}"),
                            );
                            return;
                        }
                        (temp_path, true)
                    }
                }
            };

            // Move World directly out of self.doc without cloning, dropping undo/redo stacks,
            // GPU tile textures, and custom brush textures to minimise RAM usage.
            let Some(doc) = self.doc.take() else { return };
            let world = doc.world;
            let world_name = world.name.clone();
            drop(doc.undo);
            drop(doc.redo);

            self.view.reset();
            self.custom_brushes.clear();
            self.selected_custom_brush = None;
            self.brush.custom = None;
            self.stroke = None;
            self.hover = None;
            self.erode_job = None;

            let progress = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
            let progress_worker = Arc::clone(&progress);
            let (tx, rx) = mpsc::channel();
            let dir = target.clone();
            std::thread::spawn(move || {
                let result = groundwork_export::export_with_progress(
                    &world,
                    &dir,
                    &options,
                    move |done, total| {
                        progress_worker.0.store(done, Ordering::Relaxed);
                        progress_worker.1.store(total, Ordering::Relaxed);
                    },
                )
                .map_err(|e| e.to_string());
                // Drop the moved World immediately so memory is reclaimed before UI resumes.
                drop(world);
                let _ = tx.send(result);
            });

            self.lean_export = Some(LeanExportState {
                world_name,
                target,
                started: Instant::now(),
                reopen_path,
                is_temp_snapshot,
                status: LeanExportStatus::Running { rx, progress },
            });
            self.dialog = None;
            return;
        }

        let Some(doc) = self.doc.as_ref() else { return };
        let world = doc.world.clone();
        let progress = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let progress_worker = Arc::clone(&progress);
        let (tx, rx) = mpsc::channel();
        let dir = target.clone();
        std::thread::spawn(move || {
            let result = groundwork_export::export_with_progress(
                &world,
                &dir,
                &options,
                move |done, total| {
                    progress_worker.0.store(done, Ordering::Relaxed);
                    progress_worker.1.store(total, Ordering::Relaxed);
                },
            )
            .map_err(|e| e.to_string());
            let _ = tx.send(result);
        });
        self.export_job = Some(ExportJob {
            rx,
            progress,
            started: Instant::now(),
            target,
        });
        self.dialog = None;
    }

    fn start_import_minecraft(&mut self, form: &ImportMcForm) {
        if self.is_mc_io_busy() {
            return;
        }
        let source = PathBuf::from(form.path.trim());
        let options = form.to_options();
        let progress = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let progress_worker = Arc::clone(&progress);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = groundwork_export::import_minecraft_with_progress(
                &source,
                &options,
                move |done, total| {
                    progress_worker.0.store(done, Ordering::Relaxed);
                    progress_worker.1.store(total, Ordering::Relaxed);
                },
            )
            .map_err(|e| e.to_string());
            let _ = tx.send(result);
        });
        self.import_job = Some(ImportJob {
            rx,
            progress,
            started: Instant::now(),
        });
        self.dialog = None;
    }

    fn start_merge_minecraft(&mut self, form: &MergeMcForm) {
        if self.is_mc_io_busy() {
            return;
        }
        let Some(doc) = self.doc.as_ref() else { return };
        let world = doc.world.clone();
        let target = PathBuf::from(form.path.trim());
        let options = form.to_options();
        let progress = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let progress_worker = Arc::clone(&progress);
        let (tx, rx) = mpsc::channel();
        let dir = target.clone();
        std::thread::spawn(move || {
            let result = groundwork_export::merge_minecraft_with_progress(
                &world,
                &dir,
                &options,
                move |done, total| {
                    progress_worker.0.store(done, Ordering::Relaxed);
                    progress_worker.1.store(total, Ordering::Relaxed);
                },
            )
            .map_err(|e| e.to_string());
            let _ = tx.send(result);
        });
        self.merge_job = Some(MergeJob {
            rx,
            progress,
            started: Instant::now(),
            target,
        });
        self.dialog = None;
    }

    /// Erodes the whole map on a background thread; `poll_erosion` swaps the
    /// result in. Snapshots share tiles, so the copy handed over is cheap.
    fn start_erosion(&mut self) {
        let Some(doc) = self.doc.as_ref() else { return };
        let Some(mut dim) = doc.world.dimension(OVERWORLD).cloned() else {
            return;
        };
        self.erode_runs += 1;
        let opts = ErosionOptions {
            droplets: self.erode_amount,
            seed: doc.world.seed ^ self.erode_runs,
            threads: None,
        };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let changed = erosion::erode(&mut dim, None, &opts);
            let _ = tx.send((dim, changed));
        });
        self.erode_job = Some(ErodeJob {
            rx,
            started: Instant::now(),
            document: self.document,
        });
    }

    fn poll_erosion(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.erode_job else { return };
        match job.rx.try_recv() {
            Ok((mut eroded, changed)) => {
                let seconds = job.started.elapsed().as_secs_f32();
                let same_document = job.document == self.document;
                self.erode_job = None;
                let Some(doc) = self.doc.as_mut().filter(|_| same_document) else {
                    return;
                };
                if changed == 0 {
                    return self.toast(
                        ToastKind::Info,
                        "Erosion changed nothing: the land is flat or under water.",
                    );
                }
                doc.snapshot();
                if let Some(current) = doc.world.dimension_mut(OVERWORLD) {
                    // Only the heights come from the job; keep settings that
                    // were changed while it ran.
                    eroded.resources_level = current.resources_level;
                    eroded.caverns_level = current.caverns_level;
                    *current = eroded;
                }
                doc.dirty = true;
                self.toast(
                    ToastKind::Success,
                    format!(
                        "Eroded {changed} columns in {seconds:.1}s. {}+Z undoes it.",
                        theme::CMD_KEY
                    ),
                );
            }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.erode_job = None;
                self.toast(ToastKind::Error, "Erosion stopped unexpectedly");
            }
        }
    }

    // The map view notices which tiles undo and redo replaced. Both wait
    // while the whole map is being eroded, so its result lands on the world
    // it was computed from.
    fn undo(&mut self) {
        if self.erode_job.is_some() {
            return;
        }
        let changed = self.doc.as_mut().is_some_and(Document::undo);
        if changed {
            self.view.bump_custom_rev();
            self.reconcile_paint_selection();
        }
    }

    fn redo(&mut self) {
        if self.erode_job.is_some() {
            return;
        }
        let changed = self.doc.as_mut().is_some_and(Document::redo);
        if changed {
            self.view.bump_custom_rev();
            self.reconcile_paint_selection();
        }
    }

    // --------------------------------------------------------- shortcuts --

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let pressed = |m: Modifiers, k: Key| {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)))
        };
        let ctrl = Modifiers::COMMAND;
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        if pressed(ctrl_shift, Key::Z) || pressed(ctrl, Key::Y) {
            self.redo();
        }
        if pressed(ctrl, Key::Z) {
            self.undo();
        }
        if pressed(ctrl_shift, Key::S) {
            self.save(true);
        }
        if pressed(ctrl, Key::S) {
            self.save(false);
        }
        if pressed(ctrl, Key::N) {
            self.request(PendingAction::New);
        }
        if pressed(ctrl, Key::O) {
            self.request(PendingAction::Open);
        }
        if pressed(ctrl, Key::E) && !self.is_mc_io_busy() {
            if let Some(doc) = &self.doc {
                self.dialog = Some(Dialog::Export(ExportForm::new(&doc.world.name)));
            }
        }
        if ctx.wants_keyboard_input() || self.dialog.is_some() {
            return;
        }
        ctx.input(|i| {
            let keys = [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
                Key::Num0,
            ];
            for (key, tool) in keys.iter().zip(Tool::ALL) {
                if i.key_pressed(*key) {
                    self.tool = tool;
                }
            }
            if i.key_pressed(Key::OpenBracket) {
                self.brush.radius = (self.brush.radius / 1.25).max(1.0);
            }
            if i.key_pressed(Key::CloseBracket) {
                self.brush.radius = (self.brush.radius * 1.25).min(256.0);
            }
            if i.key_pressed(Key::F) {
                self.view.fit_pending = true;
            }
            if i.key_pressed(Key::B) {
                use groundwork_core::render::View;
                self.view.view = if self.view.view == View::Biomes {
                    View::Terrain
                } else {
                    View::Biomes
                };
            }
            if i.key_pressed(Key::D) {
                self.view.hide_water = !self.view.hide_water;
            }
        });
    }

    // ------------------------------------------------------------ panels --

    fn top_bar(&mut self, ctx: &egui::Context) {
        let cmd = theme::CMD_KEY;
        egui::TopBottomPanel::top("top")
            .exact_height(52.0)
            .frame(
                egui::Frame::none()
                    .fill(theme::PANEL)
                    .inner_margin(egui::Margin::symmetric(14.0, 0.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    icons::draw_inline(ui, Icon::Brand, 20.0, theme::ACCENT);
                    ui.label(RichText::new("Groundwork").size(17.0).strong());
                    ui.add_space(16.0);
                    if icons::icon_button(ui, Icon::New, "New", false)
                        .on_hover_text(format!("New world ({cmd}+N)"))
                        .clicked()
                    {
                        self.request(PendingAction::New);
                    }
                    let mc_busy = self.is_mc_io_busy();
                    if icons::icon_button(ui, Icon::Open, "Open", false)
                        .on_hover_text(format!("Open ({cmd}+O)"))
                        .clicked()
                    {
                        self.request(PendingAction::Open);
                    }
                    if ui
                        .add_enabled_ui(!mc_busy, |ui| {
                            icons::icon_button(ui, Icon::Import, "Import MC", false)
                        })
                        .inner
                        .on_hover_text("Import an existing Minecraft Java Edition save")
                        .clicked()
                    {
                        self.request(PendingAction::ImportMinecraft);
                    }
                    let has_doc = self.doc.is_some();
                    if ui
                        .add_enabled_ui(has_doc, |ui| {
                            icons::icon_button(ui, Icon::Save, "Save", false)
                        })
                        .inner
                        .on_hover_text(format!("Save ({cmd}+S)"))
                        .clicked()
                    {
                        self.save(false);
                    }
                    let world_open = matches!(self.dialog, Some(Dialog::World));
                    if ui
                        .add_enabled_ui(has_doc, |ui| {
                            icons::icon_button(ui, Icon::World, "World", world_open)
                        })
                        .inner
                        .on_hover_text("World settings, height map, and erosion")
                        .clicked()
                    {
                        self.dialog = if world_open {
                            None
                        } else {
                            Some(Dialog::World)
                        };
                    }
                    if let Some(doc) = &self.doc {
                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(12.0);
                        ui.label(RichText::new(doc.title()).color(theme::MUTED));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_mc_write = has_doc && !mc_busy;
                        let export = ui
                            .add_enabled_ui(can_mc_write, |ui| {
                                icons::primary_icon_button(ui, Icon::Export, "Export")
                            })
                            .inner
                            .on_hover_text(format!("Export to Minecraft ({cmd}+E)"));
                        if export.clicked() {
                            if let Some(doc) = &self.doc {
                                self.dialog =
                                    Some(Dialog::Export(ExportForm::new(&doc.world.name)));
                            }
                        }
                        if ui
                            .add_enabled_ui(can_mc_write, |ui| {
                                icons::icon_button(ui, Icon::Merge, "Merge", false)
                            })
                            .inner
                            .on_hover_text("Merge changes into an existing Minecraft save")
                            .clicked()
                        {
                            if let Some(doc) = &self.doc {
                                self.dialog = Some(Dialog::MergeMinecraft(MergeMcForm::new(
                                    doc.world.imported_from.as_deref(),
                                )));
                            }
                        }
                        ui.add_space(8.0);
                        let (can_redo, can_undo) = self
                            .doc
                            .as_ref()
                            .map_or((false, false), |d| (!d.redo.is_empty(), !d.undo.is_empty()));
                        if ui
                            .add_enabled_ui(can_redo, |ui| {
                                icons::square_icon_button(
                                    ui,
                                    Icon::Redo,
                                    15.0,
                                    vec2(32.0, 30.0),
                                    8.0,
                                    false,
                                )
                            })
                            .inner
                            .on_hover_text(format!("Redo ({cmd}+Shift+Z)"))
                            .clicked()
                        {
                            self.redo();
                        }
                        if ui
                            .add_enabled_ui(can_undo, |ui| {
                                icons::square_icon_button(
                                    ui,
                                    Icon::Undo,
                                    15.0,
                                    vec2(32.0, 30.0),
                                    8.0,
                                    false,
                                )
                            })
                            .inner
                            .on_hover_text(format!("Undo ({cmd}+Z)"))
                            .clicked()
                        {
                            self.undo();
                        }
                    });
                });
            });
    }

    /// Left sidebar: compact 4-column tool grid on top, scrollable content & selection
    /// panels below (Terrain, Built-in Layers, Custom Layers, Flood, Spawn).
    fn left_sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("tools")
            .exact_width(248.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(theme::PANEL)
                    .inner_margin(egui::Margin::symmetric(10.0, 12.0)),
            )
            .show(ctx, |ui| {
                // Compact 4-column tool grid (all 10 tools in 3 tight rows).
                const COLS: usize = 4;
                let spacing = 4.0;
                let btn_w = ((ui.available_width() - spacing * (COLS as f32 - 1.0)) / COLS as f32)
                    .floor()
                    .max(46.0);
                let btn_size = vec2(btn_w, 44.0);

                ui.spacing_mut().item_spacing = vec2(spacing, spacing);
                for row_tools in Tool::ALL.chunks(COLS) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = spacing;
                        for &tool in row_tools {
                            let selected = self.tool == tool;
                            let tip = format!(
                                "{}  ({})\n{}",
                                tool.name(),
                                tool.shortcut_label(),
                                tool.hint()
                            );
                            if icons::tool_grid_button(
                                ui,
                                tool.icon(),
                                tool.short_name(),
                                selected,
                                btn_size,
                            )
                            .on_hover_text(tip)
                            .clicked()
                            {
                                self.tool = tool;
                            }
                        }
                    });
                }

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                // Scrollable tool content & selection area.
                egui::ScrollArea::vertical()
                    .id_salt("left_tool_content")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        ui.horizontal(|ui| {
                            icons::draw_inline(ui, self.tool.icon(), 16.0, theme::ACCENT);
                            ui.label(RichText::new(self.tool.name()).strong());
                        });
                        ui.label(RichText::new(self.tool.hint()).small().color(theme::MUTED));
                        ui.add_space(2.0);

                        match self.tool {
                            Tool::Terrain => self.left_terrain_panel(ui),
                            Tool::Layer => self.left_builtin_layer_panel(ui),
                            Tool::CustomLayer => self.left_custom_layer_panel(ui),
                            Tool::Water => self.left_water_panel(ui),
                            Tool::Spawn => self.left_spawn_panel(ui),
                            Tool::Raise
                            | Tool::Lower
                            | Tool::Flatten
                            | Tool::Smooth
                            | Tool::Erode => {
                                theme::card(ui, "Sculpting", |ui| {
                                    ui.label(
                                        RichText::new(
                                            "Adjust Strength, Brush, and Mask / Filter in the right sidebar.",
                                        )
                                        .small()
                                        .color(theme::MUTED),
                                    );
                                    ui.label(
                                        RichText::new("[ and ] change brush size")
                                            .small()
                                            .color(theme::MUTED),
                                    );
                                });
                            }
                        }
                    });
            });
    }

    fn left_terrain_panel(&mut self, ui: &mut egui::Ui) {
        let allow_manage = self.doc.is_some();
        let action = theme::card(ui, "Terrain", |ui| {
            let custom_terrains = self
                .doc
                .as_ref()
                .map_or(&[][..], |d| d.world.custom_terrains.as_slice());
            widgets::terrain_picker_with_custom(
                ui,
                "inspector_terrain",
                &mut self.paint.terrain,
                &mut self.paint.terrain_filter,
                420.0,
                custom_terrains,
                allow_manage,
            )
        });
        match action {
            TerrainPickerAction::None => {}
            TerrainPickerAction::NewCustom => {
                if let Some(doc) = &self.doc {
                    if let Some(slot) =
                        dialogs::first_unused_custom_terrain_slot(&doc.world.custom_terrains)
                    {
                        self.dialog =
                            Some(Dialog::CustomTerrain(CustomTerrainForm::new_for_slot(slot)));
                    }
                }
            }
            TerrainPickerAction::EditCustom(slot) => {
                if let Some(ct) = self.doc.as_ref().and_then(|d| d.world.custom_terrain(slot)) {
                    self.dialog = Some(Dialog::CustomTerrain(CustomTerrainForm::from_existing(ct)));
                }
            }
        }
    }

    fn left_builtin_layer_panel(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, "Built-in Layers", |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, layer) in layers::ALL.iter().enumerate() {
                let (icon, color, label) = built_in_layer_ui(layer);
                let chosen = icons::icon_selectable_row(
                    ui,
                    self.paint.built_in_layer == i,
                    icon,
                    Some(color),
                    label,
                )
                .on_hover_text(label)
                .clicked();
                if chosen {
                    self.paint.built_in_layer = i;
                    self.view.view = view_for_layer(layer);
                }
            }
        });

        if let Some(layer) = self.paint.built_in_layer_def() {
            if let Some(style) = layer.overlay {
                ui.add_space(6.0);
                theme::card(ui, "Overlay", |ui| {
                    widgets::overlay_legend(ui, style);
                    if layer.id == layers::READ_ONLY.id {
                        ui.label(
                            RichText::new(
                                "Protected chunks are skipped when merging into a Minecraft save; right-drag clears.",
                            )
                            .small()
                            .color(theme::MUTED),
                        );
                    }
                });
            }
            if layer.id == layers::BIOME.id {
                ui.add_space(6.0);
                theme::card(ui, "Biome", |ui| {
                    widgets::biome_picker(ui, &mut self.paint.biome, &mut self.paint.biome_filter);
                    ui.label(
                        RichText::new(
                            "Paints solid areas. Right-drag sets them back to Automatic. B toggles biome view.",
                        )
                        .small()
                        .color(theme::MUTED),
                    );
                });
            }
        }
    }

    fn left_custom_layer_panel(&mut self, ui: &mut egui::Ui) {
        if self.doc.is_none() {
            theme::card(ui, "Custom Layers", |ui| {
                ui.label(
                    RichText::new("Open or create a world to add custom layers.")
                        .small()
                        .color(theme::MUTED),
                );
            });
            return;
        }

        let mut new_objects = false;
        let mut new_ground_cover = false;
        let mut new_plants = false;
        let mut new_cave = false;
        let mut new_ores = false;
        let mut select_custom_id: Option<String> = None;
        let mut edit_custom_id: Option<String> = None;
        let mut delete_custom_id: Option<String> = None;

        theme::card(ui, "Custom Layers", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                if ui.small_button("+ Objects").clicked() {
                    new_objects = true;
                }
                if ui.small_button("+ Ground Cover").clicked() {
                    new_ground_cover = true;
                }
                if ui.small_button("+ Plants").clicked() {
                    new_plants = true;
                }
                if ui.small_button("+ Cave").clicked() {
                    new_cave = true;
                }
                if ui.small_button("+ Ores").clicked() {
                    new_ores = true;
                }
            });

            let custom_layers = self
                .doc
                .as_ref()
                .map_or(&[][..], |d| d.world.custom_layers.as_slice());
            if custom_layers.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "No custom layers yet. Create Objects, Ground Cover, Plants, Cave, or Ores above.",
                    )
                    .small()
                    .color(theme::MUTED),
                );
            } else {
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.y = 3.0;
                let list_w = ui.available_width();
                for layer in custom_layers {
                    let id = layer.id();
                    let selected = self.paint.custom_layer_id.as_deref() == Some(id);
                    let badge = custom_layer_badge(layer);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        let btn_w = 20.0;
                        let row_w = (list_w - btn_w * 2.0 - 6.0).max(80.0);
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(row_w, 26.0), Sense::click());
                        if ui.is_rect_visible(rect) {
                            let p = ui.painter();
                            if selected {
                                p.rect(
                                    rect,
                                    egui::Rounding::same(6.0),
                                    theme::ACCENT_DIM,
                                    egui::Stroke::new(1.0_f32, theme::ACCENT),
                                );
                            } else if resp.hovered() {
                                p.rect_filled(
                                    rect,
                                    egui::Rounding::same(6.0),
                                    theme::SURFACE_HOVER,
                                );
                            }
                            let sw = egui::Rect::from_center_size(
                                egui::pos2(rect.left() + 11.0, rect.center().y),
                                vec2(11.0, 11.0),
                            );
                            p.rect(
                                sw,
                                egui::Rounding::same(3.0),
                                widgets::colour(layer.colour()),
                                egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(40)),
                            );
                            let badge_right = rect.right() - 4.0;
                            p.text(
                                egui::pos2(badge_right, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                badge,
                                egui::FontId::proportional(9.5),
                                theme::MUTED,
                            );
                            let text_rect = egui::Rect::from_min_max(
                                egui::pos2(sw.right() + 5.0, rect.top()),
                                egui::pos2(
                                    (badge_right - 34.0).max(sw.right() + 5.0),
                                    rect.bottom(),
                                ),
                            );
                            p.with_clip_rect(text_rect).text(
                                egui::pos2(text_rect.left(), rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                layer.name(),
                                egui::FontId::proportional(12.5),
                                if selected {
                                    egui::Color32::WHITE
                                } else {
                                    theme::TEXT
                                },
                            );
                        }
                        if resp
                            .on_hover_text(format!("{} ({badge})", layer.name()))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            select_custom_id = Some(id.to_owned());
                        }
                        if icons::square_icon_button(
                            ui,
                            Icon::Edit,
                            10.5,
                            vec2(btn_w, 24.0),
                            5.0,
                            false,
                        )
                        .on_hover_text(format!("Edit \"{}\"", layer.name()))
                        .clicked()
                        {
                            edit_custom_id = Some(id.to_owned());
                        }
                        if icons::square_icon_button(
                            ui,
                            Icon::Close,
                            9.5,
                            vec2(btn_w, 24.0),
                            5.0,
                            false,
                        )
                        .on_hover_text(format!("Delete \"{}\"", layer.name()))
                        .clicked()
                        {
                            delete_custom_id = Some(id.to_owned());
                        }
                    });
                }
            }
        });

        if new_objects {
            self.dialog = Some(Dialog::CustomObjectLayer(CustomObjectLayerForm::default()));
        } else if new_ground_cover {
            self.dialog = Some(Dialog::GroundCoverLayer(GroundCoverLayerForm::default()));
        } else if new_plants {
            self.dialog = Some(Dialog::PlantsLayer(PlantsLayerForm::default()));
        } else if new_cave {
            self.dialog = Some(Dialog::CaveLayer(Box::default()));
        } else if new_ores {
            self.dialog = Some(Dialog::OresLayer(OresLayerForm::default()));
        } else if let Some(id) = select_custom_id {
            self.paint.custom_layer_id = Some(id);
            self.view.view = render::View::Terrain;
        } else if let Some(id) = edit_custom_id {
            self.open_edit_custom_layer(&id);
        } else if let Some(id) = delete_custom_id {
            self.delete_custom_layer(&id);
        }

        if let Some(custom_id) = self.paint.custom_layer_id.as_deref() {
            if let Some(layer) = self
                .doc
                .as_ref()
                .and_then(|d| d.world.custom_layer(custom_id))
            {
                let style = layer.overlay_style();
                let hint = custom_layer_hint(layer);
                ui.add_space(6.0);
                theme::card(ui, "Overlay", |ui| {
                    widgets::overlay_legend(ui, style);
                    ui.label(RichText::new(hint).small().color(theme::MUTED));
                });
            }
        }
    }

    fn left_water_panel(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, "Flood", |ui| {
            widgets::segmented_icons(
                ui,
                &mut self.paint.lava,
                &[(false, Icon::Water, "Water"), (true, Icon::Lava, "Lava")],
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label("Level");
                ui.spacing_mut().slider_width = (ui.available_width() - 62.0).max(60.0);
                ui.add(egui::Slider::new(&mut self.paint.water_level, -64..=319).prefix("y="));
            });
            if let Some((x, y)) = self.hover {
                if let Some(h) = self
                    .doc
                    .as_ref()
                    .and_then(|d| d.world.dimension(OVERWORLD)?.int_height_at(x, y))
                {
                    if ui
                        .small_button("use cursor")
                        .on_hover_text(format!("Ground here is y = {h}"))
                        .clicked()
                    {
                        self.paint.water_level = h;
                    }
                }
            }
        });
    }

    fn left_spawn_panel(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, "Spawn Point", |ui| {
            if let Some(doc) = &self.doc {
                let (sx, sz) = doc.world.spawn;
                let height_note = doc
                    .world
                    .dimension(OVERWORLD)
                    .and_then(|d| d.int_height_at(sx, sz))
                    .map(|y| format!(" (y = {y})"))
                    .unwrap_or_default();
                ui.label(RichText::new(format!("X = {sx}, Z = {sz}{height_note}")).strong());
                ui.label(
                    RichText::new("Click anywhere on the map to relocate the player spawn.")
                        .small()
                        .color(theme::MUTED),
                );
            } else {
                ui.label(
                    RichText::new("Open or create a world to set the spawn point.")
                        .small()
                        .color(theme::MUTED),
                );
            }
        });
    }

    /// Top card of the right sidebar: shows brush Power for sculpting tools,
    /// Layer Strength (1..=15) for Nibble built-in/custom layers, or a compact note otherwise.
    fn strength_card(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, "Strength", |ui| match self.tool {
            Tool::Raise | Tool::Lower | Tool::Flatten | Tool::Smooth | Tool::Erode => {
                ui.horizontal(|ui| {
                    ui.add_sized([48.0, 20.0], egui::Label::new("Power"));
                    ui.spacing_mut().slider_width = (ui.available_width() - 84.0).max(60.0);
                    ui.add(
                        egui::Slider::new(&mut self.brush.strength, 0.05..=1.0)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    );
                });
                if self.tool == Tool::Flatten {
                    ui.label(
                        RichText::new("Flatten levels terrain smoothly using the brush edge.")
                            .small()
                            .color(theme::MUTED),
                    );
                }
            }
            Tool::Layer => {
                if let Some(layer) = self.paint.built_in_layer_def() {
                    if layer.size == DataSize::Nibble {
                        let hint = match layer.id {
                            "Resources" => {
                                "8 is WorldPainter's normal amount; 15 is nearly twice as rich; right-drag removes"
                            }
                            "Caverns" => "Higher hollows out more rock; right-drag removes",
                            _ => "15 is a dense forest; right-drag clears trees",
                        };
                        ui.horizontal(|ui| {
                            ui.add_sized([48.0, 20.0], egui::Label::new("Level"));
                            ui.spacing_mut().slider_width = (ui.available_width() - 72.0).max(60.0);
                            ui.add(egui::Slider::new(&mut self.paint.layer_strength, 1..=15));
                        });
                        ui.label(RichText::new(hint).small().color(theme::MUTED));
                    } else {
                        ui.label(
                            RichText::new("On/off layer — paints at full coverage.")
                                .small()
                                .color(theme::MUTED),
                        );
                    }
                } else {
                    ui.label(
                        RichText::new("Select a built-in layer on the left.")
                            .small()
                            .color(theme::MUTED),
                    );
                }
            }
            Tool::CustomLayer => {
                let selected_layer = self
                    .paint
                    .custom_layer_id
                    .as_deref()
                    .and_then(|id| self.doc.as_ref()?.world.custom_layer(id));
                match selected_layer {
                    Some(layer) if layer.data_size() == DataSize::Nibble => {
                        let hint = custom_layer_hint(layer);
                        ui.horizontal(|ui| {
                            ui.add_sized([48.0, 20.0], egui::Label::new("Level"));
                            ui.spacing_mut().slider_width = (ui.available_width() - 72.0).max(60.0);
                            ui.add(egui::Slider::new(&mut self.paint.layer_strength, 1..=15));
                        });
                        ui.label(RichText::new(hint).small().color(theme::MUTED));
                    }
                    Some(_) => {
                        ui.label(
                            RichText::new("On/off custom layer — paints at full coverage.")
                                .small()
                                .color(theme::MUTED),
                        );
                    }
                    None => {
                        ui.label(
                            RichText::new("Create or select a custom layer on the left.")
                                .small()
                                .color(theme::MUTED),
                        );
                    }
                }
            }
            Tool::Terrain | Tool::Water | Tool::Spawn => {
                ui.label(
                    RichText::new("Not used by this tool.")
                        .small()
                        .color(theme::MUTED),
                );
            }
        });
    }

    fn brush_card(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let mut do_import = false;
        let mut do_reload = false;
        let mut clicked_brush: Option<usize> = None;

        theme::card(ui, "Brush", |ui| {
            ui.horizontal(|ui| {
                ui.add_sized([48.0, 20.0], egui::Label::new("Size"));
                // Leave room for the value box so the row fits the card.
                ui.spacing_mut().slider_width = (ui.available_width() - 96.0).max(60.0);
                ui.add(
                    egui::Slider::new(&mut self.brush.radius, 1.0..=256.0)
                        .logarithmic(true)
                        .suffix(" blocks"),
                );
            });
            if self.brush.shape != BrushShape::Custom {
                ui.label(RichText::new("Edge").small().color(theme::MUTED));
                widgets::segmented(
                    ui,
                    &mut self.brush.falloff,
                    &[
                        (Falloff::Constant, "Hard"),
                        (Falloff::Smooth, "Soft"),
                        (Falloff::Linear, "Linear"),
                        (Falloff::Spike, "Spike"),
                    ],
                );
            }
            ui.label(RichText::new("Shape").small().color(theme::MUTED));
            let prev_shape = self.brush.shape;
            widgets::segmented_icons(
                ui,
                &mut self.brush.shape,
                &[
                    (BrushShape::Round, Icon::ShapeRound, "Round"),
                    (BrushShape::Square, Icon::ShapeSquare, "Square"),
                ],
            );
            ui.add_space(-4.0);
            widgets::segmented_icons(
                ui,
                &mut self.brush.shape,
                &[
                    (BrushShape::Organic, Icon::ShapeOrganic, "Organic"),
                    (BrushShape::Custom, Icon::ShapeCustom, "Custom"),
                ],
            );
            if self.brush.shape == BrushShape::Custom
                && prev_shape != BrushShape::Custom
                && self.brush.custom.is_none()
                && !self.custom_brushes.is_empty()
            {
                clicked_brush = Some(0);
            }

            if self.brush.shape == BrushShape::Custom {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.add_sized([48.0, 20.0], egui::Label::new("Rotate"));
                    ui.spacing_mut().slider_width = (ui.available_width() - 78.0).max(60.0);
                    ui.add(
                        egui::Slider::new(&mut self.brush.rotation_deg, 0.0..=360.0)
                            .suffix("°")
                            .max_decimals(0),
                    );
                });
                ui.horizontal(|ui| {
                    do_import = icons::icon_button(ui, Icon::Open, "Import PNG…", false)
                        .on_hover_text("Import a greyscale PNG into the custom brushes folder")
                        .clicked();
                    do_reload = icons::square_icon_button(
                        ui,
                        Icon::Reload,
                        14.0,
                        vec2(30.0, 30.0),
                        8.0,
                        false,
                    )
                    .on_hover_text("Reload custom brushes from disk")
                    .clicked();
                });

                if self.custom_brushes.is_empty() {
                    ui.label(
                        RichText::new(
                            "No custom brushes yet. Click Import PNG… to add greyscale PNG brushes.",
                        )
                        .small()
                        .color(theme::MUTED),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("custom_brushes_grid")
                        .min_scrolled_height(120.0)
                        .max_height(176.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            const COLS: usize = 4;
                            const TILE: f32 = 52.0;
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for row_start in (0..self.custom_brushes.len()).step_by(COLS) {
                                let row_end = (row_start + COLS).min(self.custom_brushes.len());
                                ui.horizontal(|ui| {
                                    for idx in row_start..row_end {
                                        let entry = &self.custom_brushes[idx];
                                        let selected = self.selected_custom_brush == Some(idx);
                                        let (rect, response) = ui
                                            .allocate_exact_size(vec2(TILE, TILE), Sense::click());
                                        if ui.is_rect_visible(rect) {
                                            let p = ui.painter();
                                            let rounding = egui::Rounding::same(6.0);
                                            p.rect_filled(rect, rounding, theme::BG);
                                            let img_rect = rect.shrink(3.0);
                                            p.image(
                                                entry.thumb.id(),
                                                img_rect,
                                                egui::Rect::from_min_max(
                                                    egui::pos2(0.0, 0.0),
                                                    egui::pos2(1.0, 1.0),
                                                ),
                                                egui::Color32::WHITE,
                                            );
                                            let stroke = if selected {
                                                egui::Stroke::new(2.0_f32, theme::ACCENT)
                                            } else if response.hovered() {
                                                egui::Stroke::new(1.5_f32, theme::TEXT)
                                            } else {
                                                egui::Stroke::new(1.0_f32, theme::BORDER)
                                            };
                                            p.rect_stroke(rect, rounding, stroke);
                                        }
                                        let tip = format!(
                                            "{}\n{}×{} px",
                                            entry.brush.name, entry.brush.width, entry.brush.height
                                        );
                                        if response
                                            .on_hover_text(tip)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            clicked_brush = Some(idx);
                                        }
                                    }
                                });
                            }
                        });
                    if let Some(active) = &self.brush.custom {
                        ui.label(
                            RichText::new(format!(
                                "{} · {}×{} px",
                                active.name, active.width, active.height
                            ))
                            .small()
                            .color(theme::MUTED),
                        );
                    }
                }
            }

            ui.label(
                RichText::new("[ and ] change the size")
                    .small()
                    .color(theme::MUTED),
            );
        });

        if let Some(idx) = clicked_brush {
            self.select_custom_brush(idx);
        }
        if do_import {
            self.import_custom_brush(ctx);
        }
        if do_reload {
            self.reload_custom_brushes(ctx);
            self.toast(
                ToastKind::Info,
                format!("Loaded {} custom brush(es)", self.custom_brushes.len()),
            );
        }
    }

    fn filter_card(&mut self, ui: &mut egui::Ui) {
        let is_active = self.brush.filter.is_active();
        let active_count = self.brush.filter.active_count();
        let (min_y, max_y) = self
            .doc
            .as_ref()
            .and_then(|d| d.world.dimension(OVERWORLD))
            .map_or((-64, 319), |d| (d.min_height, d.max_height - 1));
        self.brush.filter.elevation = self.brush.filter.elevation.clamp(min_y, max_y);

        let mut do_reset = false;
        theme::card_with_header(
            ui,
            "Mask / Filter",
            |ui| {
                if is_active {
                    egui::Frame::none()
                        .fill(theme::ACCENT_DIM)
                        .rounding(egui::Rounding::same(10.0))
                        .stroke(egui::Stroke::new(1.0_f32, theme::ACCENT))
                        .inner_margin(egui::Margin::symmetric(7.0, 1.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                icons::draw_inline(ui, Icon::Filter, 10.5, theme::ACCENT);
                                ui.label(
                                    RichText::new(format!("{active_count} active"))
                                        .small()
                                        .strong()
                                        .color(theme::ACCENT),
                                );
                            });
                        });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(is_active, egui::Button::new("Reset").small())
                        .on_hover_text("Clear all active brush mask constraints")
                        .clicked()
                    {
                        do_reset = true;
                    }
                });
            },
            |ui| {
                ui.label(RichText::new("Elevation").small().color(theme::MUTED));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_sized(
                        [68.0, 26.0],
                        egui::DragValue::new(&mut self.brush.filter.elevation)
                            .range(min_y..=max_y)
                            .prefix("Y "),
                    );
                    let mut above_y = self.brush.filter.above_elevation;
                    if ui
                        .checkbox(&mut above_y, "Above")
                        .on_hover_text("Only affect columns at or above this elevation (≥ Y)")
                        .changed()
                    {
                        self.brush.filter.set_above_elevation(above_y);
                    }
                    let mut below_y = self.brush.filter.below_elevation;
                    if ui
                        .checkbox(&mut below_y, "Below")
                        .on_hover_text("Only affect columns at or below this elevation (≤ Y)")
                        .changed()
                    {
                        self.brush.filter.set_below_elevation(below_y);
                    }
                });

                ui.label(RichText::new("Slope angle").small().color(theme::MUTED));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_sized(
                        [68.0, 26.0],
                        egui::DragValue::new(&mut self.brush.filter.slope_deg)
                            .range(0.0..=89.0)
                            .speed(0.5)
                            .max_decimals(1)
                            .suffix("°"),
                    );
                    let mut above_s = self.brush.filter.above_slope;
                    if ui
                        .checkbox(&mut above_s, "Above")
                        .on_hover_text("Only affect slopes at or above this angle (≥ deg)")
                        .changed()
                    {
                        self.brush.filter.set_above_slope(above_s);
                    }
                    let mut below_s = self.brush.filter.below_slope;
                    if ui
                        .checkbox(&mut below_s, "Below")
                        .on_hover_text("Only affect slopes at or below this angle (≤ deg)")
                        .changed()
                    {
                        self.brush.filter.set_below_slope(below_s);
                    }
                });

                ui.label(RichText::new("Material").small().color(theme::MUTED));
                let custom_terrains = self
                    .doc
                    .as_ref()
                    .map_or(&[][..], |d| d.world.custom_terrains.as_slice());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_sized(
                        [84.0, 28.0],
                        egui::Checkbox::new(&mut self.brush.filter.only_on_enabled, "Only on"),
                    );
                    if widgets::material_target_picker(
                        ui,
                        "filter_only_on",
                        &mut self.brush.filter.only_on_target,
                        &mut self.only_on_search,
                        custom_terrains,
                    ) {
                        self.brush.filter.only_on_enabled = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_sized(
                        [84.0, 28.0],
                        egui::Checkbox::new(&mut self.brush.filter.except_on_enabled, "Except on"),
                    );
                    if widgets::material_target_picker(
                        ui,
                        "filter_except_on",
                        &mut self.brush.filter.except_on_target,
                        &mut self.except_on_search,
                        custom_terrains,
                    ) {
                        self.brush.filter.except_on_enabled = true;
                    }
                });
            },
        );
        if do_reset {
            self.brush.filter.reset();
        }
    }

    /// Right sidebar: strictly focused on Strength -> Brush -> Mask / Filter.
    fn right_sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("inspector")
            .exact_width(292.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(theme::PANEL)
                    .inner_margin(egui::Margin::same(12.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("right_brush_controls")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // 1. Strength (always at the very top)
                        self.strength_card(ui);
                        ui.add_space(8.0);

                        // 2. Brush (dimmed when active tool doesn't use a brush)
                        let uses_brush = self.tool.uses_brush();
                        ui.add_enabled_ui(uses_brush, |ui| {
                            self.brush_card(ctx, ui);
                        });
                        ui.add_space(8.0);

                        // 3. Mask / Filter
                        ui.add_enabled_ui(uses_brush, |ui| {
                            self.filter_card(ui);
                        });
                    });
            });
    }

    /// Floating modal dialog for world-level settings, height map I/O, and
    /// whole-map erosion, opened from the top bar's `World` button.
    fn show_world_dialog(&mut self, ctx: &egui::Context) {
        if self.doc.is_none() {
            self.dialog = None;
            return;
        }
        let mut open = true;
        let mut close_clicked = false;
        let (mut import_heights, mut export_heights) = (false, false);
        let mut erode_all = false;
        let mut erode_amount = self.erode_amount;
        let eroding = self.erode_job.is_some();

        dialogs::modal_closable(ctx, "World", 440.0, &mut open, |ui| {
            let Some(doc) = self.doc.as_mut() else {
                return;
            };
            let w = &mut doc.world;
            let mut changed = false;

            egui::Grid::new("world_grid")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Name");
                    changed |= ui
                        .add(egui::TextEdit::singleline(&mut w.name).desired_width(f32::INFINITY))
                        .changed();
                    ui.end_row();
                    ui.label("Mode");
                    egui::ComboBox::from_id_salt("game_mode")
                        .selected_text(format!("{:?}", w.game_mode))
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            for mode in [
                                GameMode::Survival,
                                GameMode::Creative,
                                GameMode::Adventure,
                                GameMode::Spectator,
                                GameMode::Hardcore,
                            ] {
                                changed |= ui
                                    .selectable_value(&mut w.game_mode, mode, format!("{mode:?}"))
                                    .changed();
                            }
                        });
                    ui.end_row();
                    ui.label("Spawn");
                    ui.label(format!("{}, {}", w.spawn.0, w.spawn.1));
                    ui.end_row();
                    if let Some(src) = &w.imported_from {
                        ui.label("Imported from");
                        ui.add(
                            egui::Label::new(
                                RichText::new(src.display().to_string())
                                    .small()
                                    .color(theme::MUTED),
                            )
                            .wrap(),
                        );
                        ui.end_row();
                    }
                });

            ui.add_space(4.0);
            changed |= ui.checkbox(&mut w.allow_cheats, "Allow cheats").changed();
            changed |= ui
                .checkbox(&mut w.map_features, "Structures outside the map")
                .changed();
            let mut smooth_snow = w.smooth_snow;
            let smooth_snow_changed = ui
                .checkbox(
                    &mut smooth_snow,
                    "Smooth snow (layered snow in snowy biomes)",
                )
                .changed();

            if let Some(d) = w.dimension_mut(OVERWORLD) {
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label(
                    RichText::new("EVERYWHERE UNDERGROUND")
                        .small()
                        .strong()
                        .color(theme::MUTED),
                );
                ui.horizontal(|ui| {
                    ui.add_sized([72.0, 20.0], egui::Label::new("Ores"));
                    ui.spacing_mut().slider_width = (ui.available_width() - 60.0).max(80.0);
                    changed |= ui
                        .add(egui::Slider::new(&mut d.resources_level, 0..=15))
                        .changed();
                });
                ui.horizontal(|ui| {
                    ui.add_sized([72.0, 20.0], egui::Label::new("Caverns"));
                    ui.spacing_mut().slider_width = (ui.available_width() - 60.0).max(80.0);
                    changed |= ui
                        .add(egui::Slider::new(&mut d.caverns_level, 0..=15))
                        .changed();
                });
            }

            if let Some(d) = w.dimension(OVERWORLD) {
                if let Some(e) = d.extent() {
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!(
                            "{} tiles · {}×{} blocks · seed {}",
                            d.tile_count(),
                            e.width(),
                            e.height(),
                            w.seed as i64
                        ))
                        .small()
                        .color(theme::MUTED),
                    );
                }
            }

            if changed {
                doc.dirty = true;
            }
            if smooth_snow_changed {
                doc.snapshot();
                doc.world.smooth_snow = smooth_snow;
                doc.dirty = true;
            }

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            ui.label(
                RichText::new("HEIGHT MAP")
                    .small()
                    .strong()
                    .color(theme::MUTED),
            );
            ui.horizontal(|ui| {
                import_heights =
                    icons::icon_button(ui, Icon::HeightMap, "Import height map…", false).clicked();
                export_heights = ui
                    .button("Export…")
                    .on_hover_text("Save heights as a 16-bit PNG")
                    .clicked();
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            ui.label(
                RichText::new("EROSION")
                    .small()
                    .strong()
                    .color(theme::MUTED),
            );
            ui.horizontal(|ui| {
                ui.add_sized([72.0, 20.0], egui::Label::new("Rain"));
                ui.spacing_mut().slider_width = (ui.available_width() - 60.0).max(80.0);
                ui.add(
                    egui::Slider::new(&mut erode_amount, 0.25..=4.0)
                        .logarithmic(true)
                        .custom_formatter(|v, _| format!("{v:.2}×")),
                )
                .on_hover_text("Raindrops per column: 1× weathers the land clearly, 4× is heavy");
            });
            let erode_label = if eroding {
                "Eroding…"
            } else {
                "Erode whole map"
            };
            erode_all = ui
                .add_enabled_ui(!eroding, |ui| {
                    icons::icon_button(ui, Icon::Erode, erode_label, false)
                })
                .inner
                .on_hover_text(format!(
                    "Rain on the whole map: cuts valleys into slopes and builds fans and deltas. Runs in the background; {}+Z undoes it.",
                    theme::CMD_KEY
                ))
                .clicked();

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Close").clicked() {
                    close_clicked = true;
                }
            });
        });

        self.erode_amount = erode_amount;
        if close_clicked
            || (!ctx.memory(|m| m.any_popup_open()) && ctx.input(|i| i.key_pressed(Key::Escape)))
        {
            open = false;
        }
        if !open {
            self.dialog = None;
        }
        if erode_all {
            self.start_erosion();
            self.dialog = None;
        }
        if import_heights {
            self.dialog = Some(Dialog::ImportHeightMap(dialogs::HeightMapForm::new(true)));
        }
        if export_heights {
            self.export_height_map();
        }
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status")
            .exact_height(30.0)
            .frame(
                egui::Frame::none()
                    .fill(theme::PANEL)
                    .inner_margin(egui::Margin::symmetric(14.0, 0.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let muted = |s: String| RichText::new(s).small().color(theme::MUTED);
                    let stat = |ui: &mut egui::Ui, icon: Icon, text: String| {
                        icons::draw_inline(ui, icon, 12.0, theme::MUTED);
                        ui.label(muted(text));
                        ui.add_space(6.0);
                    };
                    let world = self.doc.as_ref().map(|d| &d.world);
                    let dim = world.and_then(|w| w.dimension(OVERWORLD));
                    match (self.hover, world, dim) {
                        (Some((x, y)), Some(world), Some(dim)) if dim.contains(x, y) => {
                            let h = dim.height_at(x, y).unwrap();
                            let water = dim.water_level_at(x, y).unwrap();
                            let terrain = dim.terrain_at(x, y).unwrap();
                            let biome = dim.layer_value_at(layers::BIOME, x, y).unwrap();
                            stat(ui, Icon::Pin, format!("{x}, {y}"));
                            stat(ui, Icon::Height, format!("height {:.0}", h));
                            if water > h.round() as i32 {
                                stat(
                                    ui,
                                    Icon::Water,
                                    format!("water {water} (depth {})", water - h.round() as i32),
                                );
                            }
                            let terrain_name = terrain
                                .custom_slot()
                                .and_then(|slot| world.custom_terrain(slot))
                                .map(|ct| ct.name.clone())
                                .unwrap_or_else(|| format!("{terrain}"));
                            stat(ui, Icon::Terrain, terrain_name);
                            if let Some(id) = groundwork_core::render::column_biome(dim, x, y) {
                                let auto = if biome == biomes::BIOME_AUTO {
                                    " (auto)"
                                } else {
                                    ""
                                };
                                stat(
                                    ui,
                                    Icon::Biome,
                                    format!("{}{auto}", biomes::display_name(id).unwrap_or("?")),
                                );
                            }
                            if let Some(ores) = dim
                                .layer_value_at(layers::RESOURCES, x, y)
                                .filter(|&v| v > 0)
                            {
                                stat(ui, Icon::Ores, format!("ores {ores}"));
                            }
                            if let Some(caverns) =
                                dim.layer_value_at(layers::CAVERNS, x, y).filter(|&v| v > 0)
                            {
                                stat(ui, Icon::Caverns, format!("caverns {caverns}"));
                            }
                            if dim
                                .layer_value_at(layers::READ_ONLY, x, y)
                                .is_some_and(|v| v != 0)
                            {
                                let crimson = layers::READ_ONLY
                                    .overlay
                                    .map_or(egui::Color32::from_rgb(0xc8, 0x1e, 0x1e), |s| {
                                        widgets::colour(s.colour)
                                    });
                                egui::Frame::none()
                                    .fill(crimson.gamma_multiply(0.25))
                                    .rounding(egui::Rounding::same(6.0))
                                    .stroke(egui::Stroke::new(1.0_f32, crimson))
                                    .inner_margin(egui::Margin::symmetric(6.0, 1.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            icons::draw_inline(
                                                ui,
                                                Icon::Lock,
                                                11.0,
                                                egui::Color32::from_rgb(0xf8, 0x71, 0x71),
                                            );
                                            ui.label(
                                                RichText::new("read-only").small().strong().color(
                                                    egui::Color32::from_rgb(0xfc, 0xa5, 0xa5),
                                                ),
                                            );
                                        });
                                    });
                                ui.add_space(6.0);
                            }
                            for layer in &world.custom_layers {
                                if let Some(val) = dim
                                    .custom_layer_value_at(&layer.layer_key(), 0, x, y)
                                    .filter(|&v| v > 0)
                                {
                                    let text = if layer.data_size() == DataSize::Nibble {
                                        format!("{} {val}", layer.name())
                                    } else {
                                        layer.name().to_owned()
                                    };
                                    icons::draw_inline(
                                        ui,
                                        custom_layer_icon(layer),
                                        12.0,
                                        widgets::colour(layer.colour()),
                                    );
                                    ui.label(muted(text));
                                    ui.add_space(6.0);
                                }
                            }
                        }
                        (Some((x, y)), _, _) => {
                            stat(ui, Icon::Pin, format!("{x}, {y} · outside the map"));
                        }
                        _ => {}
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(muted(format!("{:.0}%", self.view.zoom * 100.0)));
                        if let Some(job) = &self.export_job {
                            let done = job.progress.0.load(Ordering::Relaxed);
                            let total = job.progress.1.load(Ordering::Relaxed);
                            ui.add(egui::Spinner::new().size(12.0));
                            let text = if total > 0 {
                                format!("Exporting ({done}/{total})…")
                            } else {
                                format!("Exporting… {:.0}s", job.started.elapsed().as_secs_f32())
                            };
                            ui.label(muted(text));
                        }
                        if let Some(job) = &self.import_job {
                            let done = job.progress.0.load(Ordering::Relaxed);
                            let total = job.progress.1.load(Ordering::Relaxed);
                            ui.add(egui::Spinner::new().size(12.0));
                            let text = if total > 0 {
                                format!("Importing MC ({done}/{total})…")
                            } else {
                                format!("Importing MC… {:.0}s", job.started.elapsed().as_secs_f32())
                            };
                            ui.label(muted(text));
                        }
                        if let Some(job) = &self.merge_job {
                            let done = job.progress.0.load(Ordering::Relaxed);
                            let total = job.progress.1.load(Ordering::Relaxed);
                            ui.add(egui::Spinner::new().size(12.0));
                            let text = if total > 0 {
                                format!("Merging MC ({done}/{total})…")
                            } else {
                                format!("Merging MC… {:.0}s", job.started.elapsed().as_secs_f32())
                            };
                            ui.label(muted(text));
                        }
                        if let Some(job) = &self.erode_job {
                            ui.add(egui::Spinner::new().size(12.0));
                            ui.label(muted(format!(
                                "Eroding… {:.0}s",
                                job.started.elapsed().as_secs_f32()
                            )));
                        }
                    });
                });
            });
    }

    // ------------------------------------------------------------ canvas --

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = response.rect;
        let ctx = ui.ctx().clone();

        let Some(doc) = self.doc.as_mut() else {
            painter.rect_filled(rect, 0.0, theme::BG);
            self.welcome(ui, rect);
            return;
        };

        if self.view.fit_pending {
            if let Some(extent) = doc.world.dimension(OVERWORLD).and_then(|d| d.extent()) {
                self.view.fit(extent, rect);
            }
            self.view.fit_pending = false;
        }

        // Navigation: wheel/pinch zooms, middle-drag or Space+drag pans.
        let (scroll, pinch, space, dt, primary, secondary) = ctx.input(|i| {
            (
                i.smooth_scroll_delta.y,
                i.zoom_delta(),
                i.key_down(Key::Space),
                i.stable_dt.min(0.1),
                i.pointer.primary_down(),
                i.pointer.secondary_down(),
            )
        });
        if let Some(pointer) = response.hover_pos() {
            let factor = (scroll * 0.0018).exp() * pinch;
            if factor != 1.0 {
                self.view.zoom_at(rect, pointer, factor);
            }
        }
        let panning = response.dragged_by(PointerButton::Middle)
            || (space && response.dragged_by(PointerButton::Primary));
        if panning {
            self.view.cam -= response.drag_delta() / self.view.zoom;
        }
        if !ctx.wants_keyboard_input() {
            let pan = ctx.input(|i| {
                let mut d = egui::Vec2::ZERO;
                for (key, dir) in [
                    (Key::ArrowLeft, vec2(-1.0, 0.0)),
                    (Key::ArrowRight, vec2(1.0, 0.0)),
                    (Key::ArrowUp, vec2(0.0, -1.0)),
                    (Key::ArrowDown, vec2(0.0, 1.0)),
                ] {
                    if i.key_down(key) {
                        d += dir;
                    }
                }
                d
            });
            if pan != egui::Vec2::ZERO {
                self.view.cam += pan * 600.0 * dt / self.view.zoom;
                ctx.request_repaint();
            }
        }

        self.hover = response.hover_pos().map(|p| {
            let w = self.view.screen_to_world(rect, p);
            (w.x.floor() as i32, w.y.floor() as i32)
        });

        // Editing.
        let editing = response.is_pointer_button_down_on()
            && (primary || secondary)
            && !space
            && !panning
            && self.dialog.is_none()
            // The eroded map replaces this one when it is ready.
            && self.erode_job.is_none();
        match (editing, self.hover) {
            (true, Some((x, y))) => {
                let first = self.stroke.is_none();
                let eyedropper = self.tool == Tool::Terrain && secondary;
                if eyedropper {
                    if let Some(t) = doc
                        .world
                        .dimension(OVERWORLD)
                        .and_then(|d| d.terrain_at(x, y))
                    {
                        self.paint.terrain = t;
                    }
                } else {
                    if first {
                        doc.snapshot();
                    }
                    let stroke = self.stroke.get_or_insert_with(StrokeState::default);
                    let active_custom = (self.tool == Tool::CustomLayer)
                        .then_some(self.paint.custom_layer_id.as_deref())
                        .flatten()
                        .and_then(|id| doc.world.custom_layer(id))
                        .map(CustomLayerPaint::from_layer);
                    let dim = doc.world.dimension_mut(OVERWORLD).unwrap();
                    match self.tool {
                        Tool::Spawn if first => {
                            if dim.contains(x, y) {
                                doc.world.spawn = (x, y);
                                doc.dirty = true;
                            } else {
                                doc.undo.pop();
                            }
                        }
                        Tool::Water if first => {
                            let level = if secondary {
                                dim.min_height
                            } else {
                                self.paint.water_level
                            };
                            match ops::flood(dim, x, y, level, self.paint.lava, 4_000_000) {
                                Ok(0) => {
                                    doc.undo.pop();
                                    self.toasts.push(Toast {
                                        text: format!("Nothing to fill: the ground here is at or above y = {level}, or it's already flooded."),
                                        kind: ToastKind::Info,
                                        born: Instant::now(),
                                    });
                                }
                                Ok(_) => doc.dirty = true,
                                Err(e) => {
                                    doc.undo.pop();
                                    self.toasts.push(Toast {
                                        text: e,
                                        kind: ToastKind::Error,
                                        born: Instant::now(),
                                    });
                                }
                            }
                        }
                        Tool::Water | Tool::Spawn => {}
                        tool => {
                            if let Some((x0, y0, x1, y1)) = tools::apply(
                                tool,
                                dim,
                                x,
                                y,
                                dt,
                                secondary,
                                &self.brush,
                                &self.paint,
                                active_custom.as_ref(),
                                stroke,
                            ) {
                                self.view.invalidate_area(x0, y0, x1, y1);
                                doc.dirty = true;
                            }
                        }
                    }
                    self.stroke.get_or_insert_with(StrokeState::default);
                    ctx.request_repaint();
                }
            }
            _ => self.stroke = None,
        }

        let dim = doc.world.dimension(OVERWORLD).unwrap();
        let brush = (self.tool.uses_brush() && !space)
            .then_some(())
            .and(self.hover)
            .map(|(x, y)| BrushOverlay {
                x,
                y,
                radius: self.brush.radius,
                outline: match self.brush.shape {
                    BrushShape::Square => BrushOutline::Square,
                    BrushShape::Custom => BrushOutline::Custom {
                        rotation_deg: self.brush.rotation_deg,
                    },
                    BrushShape::Round | BrushShape::Organic => BrushOutline::Circle,
                },
            });
        let overlay = Overlay {
            spawn: doc.world.spawn,
            brush,
        };
        let custom = RenderCustom {
            terrains: &doc.world.custom_terrains,
            layers: &doc.world.custom_layers,
            hide_water: self.view.hide_water,
        };
        self.view.draw(&ctx, &painter, rect, dim, custom, &overlay);
        if response.hovered() {
            ctx.set_cursor_icon(if panning || space {
                egui::CursorIcon::Grab
            } else {
                egui::CursorIcon::Crosshair
            });
        }

        // Floating zoom controls.
        egui::Area::new(egui::Id::new("zoom_hud"))
            .fixed_pos(rect.left_top() + vec2(14.0, 14.0))
            .order(egui::Order::Middle)
            .show(&ctx, |ui| {
                egui::Frame::none()
                    .fill(theme::SURFACE.gamma_multiply(0.92))
                    .rounding(10.0)
                    .stroke(egui::Stroke::new(1.0f32, theme::BORDER))
                    .inner_margin(egui::Margin::same(4.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            if icons::square_icon_button(
                                ui,
                                Icon::ZoomOut,
                                13.0,
                                vec2(28.0, 26.0),
                                6.0,
                                false,
                            )
                            .on_hover_text("Zoom out")
                            .clicked()
                            {
                                self.view.zoom_at(rect, rect.center(), 1.0 / 1.5);
                            }
                            if icons::square_icon_button(
                                ui,
                                Icon::ZoomIn,
                                13.0,
                                vec2(28.0, 26.0),
                                6.0,
                                false,
                            )
                            .on_hover_text("Zoom in")
                            .clicked()
                            {
                                self.view.zoom_at(rect, rect.center(), 1.5);
                            }
                            if icons::square_icon_button(
                                ui,
                                Icon::FitView,
                                14.0,
                                vec2(28.0, 26.0),
                                6.0,
                                false,
                            )
                            .on_hover_text("Fit world (F)")
                            .clicked()
                            {
                                self.view.fit_pending = true;
                            }
                            ui.separator();
                            use groundwork_core::render::View;
                            if icons::icon_selectable(
                                ui,
                                self.view.view == View::Terrain,
                                Icon::PresetContinent,
                                None,
                                "Terrain",
                            )
                            .on_hover_text("Terrain colours (B toggles)")
                            .clicked()
                            {
                                self.view.view = View::Terrain;
                            }
                            if icons::icon_selectable(
                                ui,
                                self.view.view == View::Biomes,
                                Icon::Biome,
                                None,
                                "Biomes",
                            )
                            .on_hover_text("Biome colours: painted and automatic (B toggles)")
                            .clicked()
                            {
                                self.view.view = View::Biomes;
                            }
                            if icons::icon_selectable(
                                ui,
                                self.view.hide_water,
                                Icon::Dry,
                                None,
                                "Dry",
                            )
                            .on_hover_text("Hide water (D)")
                            .clicked()
                            {
                                self.view.hide_water = !self.view.hide_water;
                            }
                        });
                    });
            });
    }

    fn welcome(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let card = egui::Rect::from_center_size(rect.center(), vec2(420.0, 324.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(card), |ui| {
            egui::Frame::none()
                .fill(theme::SURFACE)
                .rounding(18.0)
                .stroke(egui::Stroke::new(1.0f32, theme::BORDER))
                .inner_margin(egui::Margin::same(28.0))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        icons::draw_inline(ui, Icon::Brand, 42.0, theme::ACCENT);
                        ui.add_space(4.0);
                        ui.label(RichText::new("Groundwork").size(28.0).strong());
                        ui.label(RichText::new("Paint Minecraft worlds.").color(theme::MUTED));
                        ui.add_space(18.0);
                        if icons::primary_icon_button(ui, Icon::New, "New world").clicked() {
                            self.dialog = Some(Dialog::NewWorld(NewWorldForm::default()));
                        }
                        ui.add_space(4.0);
                        if icons::icon_button(ui, Icon::Open, "Open a .gwork file", false).clicked()
                        {
                            self.open();
                        }
                        if ui
                            .add_enabled_ui(!self.is_mc_io_busy(), |ui| {
                                icons::icon_button(ui, Icon::Import, "Import MC map", false)
                            })
                            .inner
                            .clicked()
                        {
                            self.request(PendingAction::ImportMinecraft);
                        }
                        if icons::icon_button(ui, Icon::HeightMap, "Start from a height map", false)
                            .clicked()
                        {
                            self.dialog =
                                Some(Dialog::ImportHeightMap(dialogs::HeightMapForm::new(false)));
                        }
                        ui.add_space(14.0);
                        ui.label(
                            RichText::new("An unofficial Rust port of WorldPainter")
                                .small()
                                .color(theme::MUTED),
                        );
                    });
                });
        });
    }

    // ---------------------------------------------------- dialogs/toasts --

    fn dialogs(&mut self, ctx: &egui::Context) {
        if matches!(self.dialog, Some(Dialog::World)) {
            self.show_world_dialog(ctx);
            return;
        }
        let Some(dialog) = self.dialog.as_mut() else {
            return;
        };
        match dialog {
            Dialog::World => unreachable!(),
            Dialog::NewWorld(form) => match form.show(ctx) {
                Outcome::Open => {}
                Outcome::Cancel => self.dialog = None,
                Outcome::Accept(()) => {
                    let form = form.clone();
                    self.create_world(&form);
                }
            },
            Dialog::ImportHeightMap(form) => match form.show(ctx, &mut self.prefs) {
                Outcome::Open => {}
                Outcome::Cancel => self.dialog = None,
                Outcome::Accept(()) => {
                    let form = form.clone();
                    if form.new_world && self.dirty() {
                        // Reuse the standard Save / Don't save / Cancel confirmation
                        // instead of blocking on a nonexistent "close" action.
                        self.dialog = Some(Dialog::Confirm(PendingAction::ImportHeightMap(
                            Box::new(form),
                        )));
                    } else {
                        self.import_height_map(&form);
                    }
                }
            },
            Dialog::Export(form) => match form.show(ctx, &mut self.prefs) {
                Outcome::Open => {}
                Outcome::Cancel => self.dialog = None,
                Outcome::Accept(()) => {
                    let form = form.clone();
                    self.start_export(&form);
                }
            },
            Dialog::ImportMinecraft(form) => match form.show(ctx, &mut self.prefs) {
                Outcome::Open => {}
                Outcome::Cancel => self.dialog = None,
                Outcome::Accept(()) => {
                    let form = form.clone();
                    self.start_import_minecraft(&form);
                }
            },
            Dialog::MergeMinecraft(form) => match form.show(ctx, &mut self.prefs) {
                Outcome::Open => {}
                Outcome::Cancel => self.dialog = None,
                Outcome::Accept(()) => {
                    let form = form.clone();
                    self.start_merge_minecraft(&form);
                }
            },
            Dialog::Confirm(action) => {
                let action = action.clone();
                match dialogs::confirm_discard(ctx, &action) {
                    Outcome::Open => {}
                    Outcome::Cancel => self.dialog = None,
                    Outcome::Accept(save_first) => {
                        self.dialog = None;
                        if !save_first || self.save(false) {
                            if let Some(doc) = self.doc.as_mut() {
                                doc.dirty = false;
                            }
                            let is_quit = matches!(action, PendingAction::Quit);
                            self.perform(action);
                            if is_quit {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                    }
                }
            }
            Dialog::CustomTerrain(form) => match form.show(ctx) {
                CrudOutcome::Open => {}
                CrudOutcome::Cancel => self.dialog = None,
                CrudOutcome::Save => {
                    let form = form.clone();
                    self.save_custom_terrain(&form);
                }
                CrudOutcome::Delete => {
                    if let Some(slot) = form.editing_slot {
                        self.delete_custom_terrain(slot);
                    } else {
                        self.dialog = None;
                    }
                }
            },
            Dialog::CustomObjectLayer(form) => {
                let outcome = form.show(ctx, &mut self.prefs);
                let errors = std::mem::take(&mut form.import_errors);
                let form_snapshot =
                    matches!(outcome, ObjectLayerOutcome::Save).then(|| form.clone());
                let delete_id = matches!(outcome, ObjectLayerOutcome::Delete)
                    .then(|| form.editing_id.clone())
                    .flatten();
                for err in errors {
                    self.toast(ToastKind::Error, err);
                }
                match outcome {
                    ObjectLayerOutcome::Open => {}
                    ObjectLayerOutcome::Cancel => self.dialog = None,
                    ObjectLayerOutcome::EditAttributes(idx) => {
                        if let Some(Dialog::CustomObjectLayer(parent)) = self.dialog.take() {
                            if let Some(attrs) = ObjectAttributesForm::open(parent, idx) {
                                self.dialog = Some(Dialog::ObjectAttributes(Box::new(attrs)));
                            }
                        }
                    }
                    ObjectLayerOutcome::Save => {
                        if let Some(f) = form_snapshot {
                            let is_new = f.editing_id.is_none();
                            let id = f.editing_id.clone().unwrap_or_else(|| {
                                let existing = self
                                    .doc
                                    .as_ref()
                                    .map_or(&[][..], |d| d.world.custom_layers.as_slice());
                                dialogs::generate_custom_layer_id(&f.name, existing)
                            });
                            self.save_custom_layer(f.to_custom_layer(id), is_new);
                        }
                    }
                    ObjectLayerOutcome::Delete => {
                        if let Some(id) = delete_id {
                            self.delete_custom_layer(&id);
                        } else {
                            self.dialog = None;
                        }
                    }
                }
            }
            Dialog::ObjectAttributes(attrs) => match attrs.show(ctx) {
                Outcome::Open => {}
                Outcome::Cancel => {
                    if let Some(Dialog::ObjectAttributes(attrs)) = self.dialog.take() {
                        self.dialog = Some(Dialog::CustomObjectLayer(attrs.cancel()));
                    }
                }
                Outcome::Accept(()) => {
                    if let Some(Dialog::ObjectAttributes(attrs)) = self.dialog.take() {
                        self.dialog = Some(Dialog::CustomObjectLayer(attrs.commit()));
                    }
                }
            },
            Dialog::GroundCoverLayer(form) => {
                let outcome = form.show(ctx);
                match outcome {
                    CrudOutcome::Open => {}
                    CrudOutcome::Cancel => self.dialog = None,
                    CrudOutcome::Save => {
                        let f = form.clone();
                        let is_new = f.editing_id.is_none();
                        let id = f.editing_id.clone().unwrap_or_else(|| {
                            let existing = self
                                .doc
                                .as_ref()
                                .map_or(&[][..], |d| d.world.custom_layers.as_slice());
                            dialogs::generate_custom_layer_id(&f.name, existing)
                        });
                        self.save_custom_layer(f.to_custom_layer(id), is_new);
                    }
                    CrudOutcome::Delete => {
                        if let Some(id) = form.editing_id.clone() {
                            self.delete_custom_layer(&id);
                        } else {
                            self.dialog = None;
                        }
                    }
                }
            }
            Dialog::PlantsLayer(form) => {
                let outcome = form.show(ctx);
                match outcome {
                    CrudOutcome::Open => {}
                    CrudOutcome::Cancel => self.dialog = None,
                    CrudOutcome::Save => {
                        let f = form.clone();
                        let is_new = f.editing_id.is_none();
                        let id = f.editing_id.clone().unwrap_or_else(|| {
                            let existing = self
                                .doc
                                .as_ref()
                                .map_or(&[][..], |d| d.world.custom_layers.as_slice());
                            dialogs::generate_custom_layer_id(&f.name, existing)
                        });
                        self.save_custom_layer(f.to_custom_layer(id), is_new);
                    }
                    CrudOutcome::Delete => {
                        if let Some(id) = form.editing_id.clone() {
                            self.delete_custom_layer(&id);
                        } else {
                            self.dialog = None;
                        }
                    }
                }
            }
            Dialog::CaveLayer(form) => {
                let outcome = form.show(ctx);
                match outcome {
                    CrudOutcome::Open => {}
                    CrudOutcome::Cancel => self.dialog = None,
                    CrudOutcome::Save => {
                        let f = form.clone();
                        let is_new = f.editing_id.is_none();
                        let id = f.editing_id.clone().unwrap_or_else(|| {
                            let existing = self
                                .doc
                                .as_ref()
                                .map_or(&[][..], |d| d.world.custom_layers.as_slice());
                            dialogs::generate_custom_layer_id(&f.name, existing)
                        });
                        self.save_custom_layer(f.to_custom_layer(id), is_new);
                    }
                    CrudOutcome::Delete => {
                        if let Some(id) = form.editing_id.clone() {
                            self.delete_custom_layer(&id);
                        } else {
                            self.dialog = None;
                        }
                    }
                }
            }
            Dialog::OresLayer(form) => {
                let outcome = form.show(ctx);
                match outcome {
                    CrudOutcome::Open => {}
                    CrudOutcome::Cancel => self.dialog = None,
                    CrudOutcome::Save => {
                        let f = form.clone();
                        let is_new = f.editing_id.is_none();
                        let id = f.editing_id.clone().unwrap_or_else(|| {
                            let existing = self
                                .doc
                                .as_ref()
                                .map_or(&[][..], |d| d.world.custom_layers.as_slice());
                            dialogs::generate_custom_layer_id(&f.name, existing)
                        });
                        self.save_custom_layer(f.to_custom_layer(id), is_new);
                    }
                    CrudOutcome::Delete => {
                        if let Some(id) = form.editing_id.clone() {
                            self.delete_custom_layer(&id);
                        } else {
                            self.dialog = None;
                        }
                    }
                }
            }
        }
    }

    fn poll_lean_export(&mut self, ctx: &egui::Context) {
        let Some(state) = self.lean_export.as_mut() else {
            return;
        };
        let received = match &state.status {
            LeanExportStatus::Running { rx, .. } => match rx.try_recv() {
                Ok(res) => Some(res),
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    None
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Export stopped unexpectedly".into()))
                }
            },
            LeanExportStatus::Finished { .. } => None,
        };
        if let Some(result) = received {
            state.status = LeanExportStatus::Finished {
                elapsed_secs: state.started.elapsed().as_secs_f32(),
                result,
            };
        }
    }

    /// Minimal centered window rendered during low-memory lean export while editor
    /// world data and GPU textures are unloaded.
    fn show_lean_export(&mut self, ctx: &egui::Context) {
        let mut do_reopen = false;
        let mut do_close = false;

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme::BG))
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                let card = egui::Rect::from_center_size(rect.center(), vec2(480.0, 290.0));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(card), |ui| {
                    egui::Frame::none()
                        .fill(theme::SURFACE)
                        .rounding(16.0)
                        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                        .inner_margin(egui::Margin::same(24.0))
                        .show(ui, |ui| {
                            let Some(state) = self.lean_export.as_ref() else {
                                return;
                            };
                            ui.set_width(ui.available_width());
                            match &state.status {
                                LeanExportStatus::Running { progress, .. } => {
                                    let done = progress.0.load(Ordering::Relaxed);
                                    let total = progress.1.load(Ordering::Relaxed);
                                    ui.horizontal(|ui| {
                                        ui.add(egui::Spinner::new().size(20.0));
                                        ui.label(
                                            RichText::new(format!(
                                                "Exporting \"{}\"…",
                                                state.world_name
                                            ))
                                            .heading()
                                            .strong(),
                                        );
                                    });
                                    ui.add_space(10.0);
                                    if total > 0 {
                                        let frac = (done as f32 / total as f32).clamp(0.0, 1.0);
                                        ui.add(
                                            egui::ProgressBar::new(frac)
                                                .text(format!("{done} / {total} regions"))
                                                .desired_width(ui.available_width()),
                                        );
                                    } else {
                                        ui.add(
                                            egui::ProgressBar::new(0.0)
                                                .animate(true)
                                                .text(format!(
                                                    "Preparing export… {:.0}s",
                                                    state.started.elapsed().as_secs_f32()
                                                ))
                                                .desired_width(ui.available_width()),
                                        );
                                    }
                                    ui.add_space(10.0);
                                    ui.label(
                                        RichText::new(format!("Output: {}", state.target.display()))
                                            .small()
                                            .color(theme::TEXT),
                                    );
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new("Editor resources unloaded to free RAM")
                                            .small()
                                            .color(theme::MUTED),
                                    );
                                }
                                LeanExportStatus::Finished {
                                    elapsed_secs,
                                    result,
                                } => {
                                    match result {
                                        Ok(report) => {
                                            ui.horizontal(|ui| {
                                                icons::draw_inline(
                                                    ui,
                                                    Icon::Success,
                                                    20.0,
                                                    theme::ACCENT,
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Exported \"{}\"",
                                                        state.world_name
                                                    ))
                                                    .heading()
                                                    .strong(),
                                                );
                                            });
                                            ui.add_space(8.0);
                                            ui.label(format!(
                                                "{} chunks across {} region(s) in {elapsed_secs:.1}s",
                                                report.chunks, report.regions
                                            ));
                                            ui.label(
                                                RichText::new(format!(
                                                    "Output: {}",
                                                    state.target.display()
                                                ))
                                                .small()
                                                .color(theme::MUTED),
                                            );
                                            if !report.warnings.is_empty() {
                                                ui.add_space(6.0);
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} warning(s): {}",
                                                        report.warnings.len(),
                                                        report.warnings[0]
                                                    ))
                                                    .small()
                                                    .color(theme::DANGER),
                                                );
                                            }
                                        }
                                        Err(err) => {
                                            ui.horizontal(|ui| {
                                                icons::draw_inline(
                                                    ui,
                                                    Icon::Warning,
                                                    20.0,
                                                    theme::DANGER,
                                                );
                                                ui.label(
                                                    RichText::new("Export failed")
                                                        .heading()
                                                        .strong()
                                                        .color(theme::DANGER),
                                                );
                                            });
                                            ui.add_space(8.0);
                                            ui.add(egui::Label::new(err).wrap());
                                        }
                                    }

                                    ui.add_space(16.0);
                                    ui.horizontal(|ui| {
                                        if theme::primary_button(ui, "Reopen Project").clicked() {
                                            do_reopen = true;
                                        }
                                        if ui.button("Close Groundwork").clicked() {
                                            do_close = true;
                                        }
                                    });
                                }
                            }
                        });
                });
            });

        if do_reopen {
            if let Some(state) = self.lean_export.take() {
                match groundwork_core::io::load(&state.reopen_path) {
                    Ok(world) => {
                        let (doc_path, dirty) = if state.is_temp_snapshot {
                            let _ = std::fs::remove_file(&state.reopen_path);
                            (None, true)
                        } else {
                            (Some(state.reopen_path), false)
                        };
                        self.set_document(Document::new(world, doc_path, dirty));
                        self.reload_custom_brushes(ctx);
                        self.toast(ToastKind::Info, "Reopened project");
                    }
                    Err(e) => {
                        self.reload_custom_brushes(ctx);
                        self.toast(ToastKind::Error, format!("Couldn't reopen project: {e}"));
                    }
                }
            }
        } else if do_close {
            if let Some(state) = self.lean_export.take() {
                if state.is_temp_snapshot {
                    let _ = std::fs::remove_file(&state.reopen_path);
                }
            }
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.export_job else { return };
        match job.rx.try_recv() {
            Ok(Ok(report)) => {
                let warnings = format_warnings(&report.warnings);
                let text = format!(
                    "Exported {} chunks to {} in {:.1}s{warnings}",
                    report.chunks,
                    job.target.display(),
                    job.started.elapsed().as_secs_f32()
                );
                self.export_job = None;
                self.toast(ToastKind::Success, text);
            }
            Ok(Err(e)) => {
                self.export_job = None;
                self.toast(ToastKind::Error, format!("Export failed: {e}"));
            }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.export_job = None;
                self.toast(ToastKind::Error, "Export stopped unexpectedly");
            }
        }
    }

    fn poll_import(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.import_job else { return };
        match job.rx.try_recv() {
            Ok(Ok((world, stats))) => {
                let elapsed = job.started.elapsed().as_secs_f32();
                let world_name = world.name.clone();
                self.import_job = None;
                // set_document resets tile textures, bumps custom_rev, and fits the viewport.
                self.set_document(Document::new(world, None, false));
                self.view.view = render::View::Terrain;
                let warnings = format_warnings(&stats.warnings);
                self.toast(
                    ToastKind::Success,
                    format!(
                        "Imported \"{world_name}\" ({} chunks, {} tiles, {} read-only) in {elapsed:.1}s{warnings}",
                        stats.chunks_imported, stats.tiles_created, stats.read_only_chunks,
                    ),
                );
            }
            Ok(Err(e)) => {
                self.import_job = None;
                self.toast(ToastKind::Error, format!("Import failed: {e}"));
            }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.import_job = None;
                self.toast(ToastKind::Error, "Import stopped unexpectedly");
            }
        }
    }

    fn poll_merge(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.merge_job else { return };
        match job.rx.try_recv() {
            Ok(Ok(stats)) => {
                let elapsed = job.started.elapsed().as_secs_f32();
                let target = job.target.clone();
                self.merge_job = None;
                let backup = match &stats.backup_dir {
                    Some(dir) => format!(" · backup: {}", dir.display()),
                    None => String::new(),
                };
                let warnings = format_warnings(&stats.warnings);
                self.toast(
                    ToastKind::Success,
                    format!(
                        "Merged into {} in {elapsed:.1}s ({} merged, {} added, {} replaced, {} read-only skipped){backup}{warnings}",
                        target.display(),
                        stats.chunks_merged,
                        stats.chunks_added,
                        stats.chunks_replaced,
                        stats.chunks_skipped_readonly,
                    ),
                );
            }
            Ok(Err(e)) => {
                self.merge_job = None;
                self.toast(ToastKind::Error, format!("Merge failed: {e}"));
            }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.merge_job = None;
                self.toast(ToastKind::Error, "Merge stopped unexpectedly");
            }
        }
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        const LIFETIME: Duration = Duration::from_secs(6);
        self.toasts.retain(|t| t.born.elapsed() < LIFETIME);
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, [-18.0, -44.0])
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                for toast in &self.toasts {
                    let (icon, colour) = match toast.kind {
                        ToastKind::Info => (Icon::Info, theme::MUTED),
                        ToastKind::Success => (Icon::Success, theme::ACCENT),
                        ToastKind::Error => (Icon::Warning, theme::DANGER),
                    };
                    egui::Frame::none()
                        .fill(theme::SURFACE)
                        .rounding(10.0)
                        .stroke(egui::Stroke::new(1.0f32, colour.gamma_multiply(0.6)))
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .shadow(ctx.style().visuals.popup_shadow)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                icons::draw_inline(ui, icon, 15.0, colour);
                                ui.add(egui::Label::new(&toast.text).wrap());
                            });
                        });
                    ui.add_space(6.0);
                }
            });
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.lean_export.is_some() {
            self.poll_lean_export(ctx);
            let running = matches!(
                self.lean_export.as_ref().map(|s| &s.status),
                Some(LeanExportStatus::Running { .. })
            );
            if ctx.input(|i| i.viewport().close_requested()) {
                if running {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                } else if let Some(state) = self.lean_export.take() {
                    if state.is_temp_snapshot {
                        let _ = std::fs::remove_file(&state.reopen_path);
                    }
                }
            }
            let title = if running {
                "Exporting — Groundwork".to_owned()
            } else {
                "Export Complete — Groundwork".to_owned()
            };
            if title != self.window_title {
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
                self.window_title = title;
            }
            self.show_lean_export(ctx);
            self.toasts(ctx);
            return;
        }

        if ctx.input(|i| i.viewport().close_requested()) && self.dirty() && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::Confirm(PendingAction::Quit));
        }
        let title = match &self.doc {
            Some(doc) => format!("{} — Groundwork", doc.title()),
            None => "Groundwork".to_owned(),
        };
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }

        self.shortcuts(ctx);
        self.poll_export(ctx);
        self.poll_import(ctx);
        self.poll_merge(ctx);
        self.poll_erosion(ctx);
        self.top_bar(ctx);
        self.status_bar(ctx);
        self.left_sidebar(ctx);
        self.right_sidebar(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme::BG))
            .show(ctx, |ui| self.canvas(ui));
        self.dialogs(ctx);
        self.toasts(ctx);
    }
}

/// Builds a unique temporary `.gwork` snapshot path for lean export of an unsaved project.
fn make_lean_export_temp_path() -> PathBuf {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    std::env::temp_dir().join(format!(
        "groundwork-export-{}-{millis}.gwork",
        std::process::id()
    ))
}

/// Short type badge shown on each custom layer row in the left sidebar.
fn custom_layer_badge(layer: &CustomLayer) -> &'static str {
    match layer {
        CustomLayer::Objects(_) => "Obj",
        CustomLayer::GroundCover(_) => "Cover",
        CustomLayer::Plants(_) => "Plants",
        CustomLayer::Cave(_) => "Cave",
        CustomLayer::Ores(_) => "Ores",
    }
}

/// Vector icon used in the status bar for each custom layer kind.
fn custom_layer_icon(layer: &CustomLayer) -> Icon {
    match layer {
        CustomLayer::Cave(_) => Icon::Caverns,
        CustomLayer::Ores(_) => Icon::Ores,
        CustomLayer::Objects(_) | CustomLayer::GroundCover(_) | CustomLayer::Plants(_) => {
            Icon::CustomLayer
        }
    }
}

/// Short usage hint shown in the left overlay card and right strength card for a custom layer.
fn custom_layer_hint(layer: &CustomLayer) -> &'static str {
    match layer {
        CustomLayer::Objects(_) => "Higher strength places more objects; right-drag clears",
        CustomLayer::Plants(_) => "Higher strength places more plants; right-drag clears",
        CustomLayer::GroundCover(_) => "Drag to paint ground cover; right-drag erases",
        CustomLayer::Cave(_) => "Drag to carve caves/tunnels; right-drag erases",
        CustomLayer::Ores(_) => "Higher strength spawns richer ore pockets; right-drag clears",
    }
}

/// Formats an optional trailing summary of job warnings for toast notifications.
fn format_warnings(warnings: &[String]) -> String {
    if warnings.is_empty() {
        String::new()
    } else {
        format!(" · {} note(s), e.g. {}", warnings.len(), warnings[0])
    }
}

/// Maps a built-in [`layers::LayerDef`] to its layer-list icon, accent colour, and display label.
fn built_in_layer_ui(layer: &layers::LayerDef) -> (Icon, egui::Color32, &'static str) {
    match layer.id {
        "Frost" => (
            Icon::Frost,
            egui::Color32::from_rgb(0x93, 0xc5, 0xfd),
            "Frost — snow and ice",
        ),
        "Void" => (Icon::Void, theme::MUTED, "Void — remove everything"),
        "FloodWithLava" => (
            Icon::Lava,
            egui::Color32::from_rgb(0xfb, 0x92, 0x3c),
            "Lava instead of water",
        ),
        "Deciduous" => (
            Icon::Deciduous,
            egui::Color32::from_rgb(0x4a, 0xde, 0x80),
            "Deciduous forest — oak, birch",
        ),
        "Pine" => (
            Icon::Pine,
            egui::Color32::from_rgb(0x2d, 0xd4, 0xbf),
            "Pine forest — spruce",
        ),
        "Resources" => (
            Icon::Ores,
            layer
                .overlay
                .map_or(theme::ACCENT, |s| widgets::colour(s.colour)),
            "Ores — underground pockets",
        ),
        "Caverns" => (
            Icon::Caverns,
            layer
                .overlay
                .map_or(theme::ACCENT, |s| widgets::colour(s.colour)),
            "Caverns — underground caves",
        ),
        "ReadOnly" => (
            Icon::Lock,
            layer
                .overlay
                .map_or(egui::Color32::from_rgb(0xc8, 0x1e, 0x1e), |s| {
                    widgets::colour(s.colour)
                }),
            "Read-Only",
        ),
        _ => (Icon::Biome, theme::ACCENT, "Biome"),
    }
}

/// Returns the map view that renders `layer` (`Biomes` for the biome layer,
/// `Terrain` for surface features and underground overlays).
fn view_for_layer(layer: &layers::LayerDef) -> groundwork_core::render::View {
    if layer.id == layers::BIOME.id {
        groundwork_core::render::View::Biomes
    } else {
        groundwork_core::render::View::Terrain
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use groundwork_core::render::{LayerOverlay, View};

    #[test]
    fn selecting_non_biome_layer_returns_to_terrain_view_with_overlays() {
        assert_eq!(view_for_layer(layers::BIOME), View::Biomes);
        assert_eq!(
            LayerOverlay::default_for_view(view_for_layer(layers::BIOME)),
            LayerOverlay::None
        );

        for layer in [
            layers::RESOURCES,
            layers::CAVERNS,
            layers::READ_ONLY,
            layers::FROST,
            layers::DECIDUOUS,
            layers::PINE,
            layers::VOID,
            layers::FLOOD_WITH_LAVA,
        ] {
            let view = view_for_layer(layer);
            assert_eq!(
                view,
                View::Terrain,
                "layer {} should use Terrain view",
                layer.id
            );
            assert_eq!(LayerOverlay::default_for_view(view), LayerOverlay::All);
        }
    }

    #[test]
    fn read_only_layer_maps_to_lock_icon_and_crimson_overlay() {
        let (icon, color, label) = built_in_layer_ui(layers::READ_ONLY);
        assert_eq!(icon, Icon::Lock);
        assert_eq!(color, egui::Color32::from_rgb(0xc8, 0x1e, 0x1e));
        assert_eq!(label, "Read-Only");

        // No non-Biome built-in layer should fall through to the Biome fallback arm.
        for layer in layers::ALL {
            let (icon, _, label) = built_in_layer_ui(layer);
            if layer.id == layers::BIOME.id {
                assert_eq!(icon, Icon::Biome);
                assert_eq!(label, "Biome");
            } else {
                assert_ne!(
                    icon,
                    Icon::Biome,
                    "layer {} fell through to Biome icon",
                    layer.id
                );
            }
        }
    }

    #[test]
    fn custom_layer_badges_and_icons_cover_cave_and_ores() {
        use groundwork_core::layers::OverlayPattern;
        use groundwork_core::{
            CaveLayer, CustomObjectLayer, EdgeShape, GroundCoverLayer, MixedMaterial, OresLayer,
            PlantsLayer,
        };

        let obj = CustomLayer::Objects(CustomObjectLayer {
            id: "o".into(),
            name: "Obj".into(),
            colour: [0, 0, 0],
            pattern: OverlayPattern::Stipple,
            objects: Vec::new(),
            sparsity: 1280,
        });
        let gc = CustomLayer::GroundCover(GroundCoverLayer {
            id: "g".into(),
            name: "GC".into(),
            colour: [0, 0, 0],
            pattern: OverlayPattern::SolidTint,
            material: MixedMaterial::simple("minecraft:moss_block"),
            thickness: 1,
            edge_shape: EdgeShape::Smooth,
            edge_width: 2,
        });
        let pl = CustomLayer::Plants(PlantsLayer {
            id: "p".into(),
            name: "PL".into(),
            colour: [0, 0, 0],
            pattern: OverlayPattern::Stipple,
            plants: Vec::new(),
            clear_existing: false,
        });
        let cave = CustomLayer::Cave(CaveLayer::new("c", "Cave"));
        let ores = CustomLayer::Ores(OresLayer::new("r", "Ores"));

        assert_eq!(custom_layer_badge(&obj), "Obj");
        assert_eq!(custom_layer_badge(&gc), "Cover");
        assert_eq!(custom_layer_badge(&pl), "Plants");
        assert_eq!(custom_layer_badge(&cave), "Cave");
        assert_eq!(custom_layer_badge(&ores), "Ores");

        assert_eq!(custom_layer_icon(&cave), Icon::Caverns);
        assert_eq!(custom_layer_icon(&ores), Icon::Ores);
        assert_eq!(custom_layer_icon(&obj), Icon::CustomLayer);
    }

    #[test]
    fn smooth_snow_toggle_supports_undo_and_marks_dirty() {
        let dim = Dimension::new(DimensionKind::Overworld, -64, 320, 1);
        let world = World::new("SnowTest", 1, dim);
        let mut doc = Document::new(world, None, false);

        assert!(!doc.world.smooth_snow);
        assert!(!doc.dirty);

        doc.snapshot();
        doc.world.smooth_snow = true;
        doc.dirty = true;
        assert!(doc.world.smooth_snow);
        assert!(doc.dirty);

        assert!(doc.undo());
        assert!(!doc.world.smooth_snow);

        assert!(doc.redo());
        assert!(doc.world.smooth_snow);
    }
}
