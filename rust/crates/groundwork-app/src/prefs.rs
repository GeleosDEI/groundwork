//! Persistent cross-platform user preferences (last-used directories).

// Temporarily allowed until UI integration wires these helpers.
#![allow(dead_code)]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Logical category of file or folder dialog whose last-used directory is remembered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DirKind {
    Worlds,
    Objects,
    Brushes,
    Heightmaps,
    MinecraftSaves,
}

/// Persistent user preferences stored as a UTF-8 `key=value` file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct UserPrefs {
    pub last_dir: Option<PathBuf>,
    pub worlds_dir: Option<PathBuf>,
    pub objects_dir: Option<PathBuf>,
    pub brushes_dir: Option<PathBuf>,
    pub heightmaps_dir: Option<PathBuf>,
    pub mc_saves_dir: Option<PathBuf>,
}

/// Returns the default platform-specific preferences file path:
/// - Windows: `%APPDATA%\Groundwork\prefs.cfg`
/// - macOS: `$HOME/Library/Application Support/Groundwork/prefs.cfg`
/// - Linux/Unix: `$XDG_CONFIG_HOME/groundwork/prefs.cfg` or `$HOME/.config/groundwork/prefs.cfg`
pub fn default_prefs_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let xdg_config_home = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    prefs_path_for(
        std::env::consts::OS,
        appdata.as_deref(),
        home.as_deref(),
        xdg_config_home.as_deref(),
    )
}

/// Computes the preferences file path for a given target OS and environment values.
fn prefs_path_for(
    os: &str,
    appdata: Option<&Path>,
    home: Option<&Path>,
    xdg_config_home: Option<&Path>,
) -> Option<PathBuf> {
    fn non_empty(p: Option<&Path>) -> Option<&Path> {
        p.filter(|d| !d.as_os_str().is_empty())
    }
    match os {
        "windows" => non_empty(appdata).map(|a| a.join("Groundwork").join("prefs.cfg")),
        "macos" => non_empty(home).map(|h| {
            h.join("Library")
                .join("Application Support")
                .join("Groundwork")
                .join("prefs.cfg")
        }),
        _ => {
            if let Some(xdg) = non_empty(xdg_config_home) {
                Some(xdg.join("groundwork").join("prefs.cfg"))
            } else {
                non_empty(home).map(|h| h.join(".config").join("groundwork").join("prefs.cfg"))
            }
        }
    }
}

/// Walks up from `path` until it finds an existing directory.
fn closest_existing_dir(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() {
        return None;
    }
    let mut current = Some(path);
    while let Some(candidate) = current {
        if candidate.is_dir() {
            return Some(candidate.to_path_buf());
        }
        current = candidate.parent();
    }
    None
}

impl UserPrefs {
    /// Loads preferences from [`default_prefs_path`], returning defaults on missing or corrupt files.
    pub fn load() -> Self {
        default_prefs_path()
            .map(|path| Self::load_from(&path))
            .unwrap_or_default()
    }

    /// Loads preferences from an explicit `path`, returning defaults on I/O or parse errors.
    pub fn load_from(path: &Path) -> Self {
        let Ok(contents) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse(&contents)
    }

    /// Saves preferences to [`default_prefs_path`], ignoring I/O errors gracefully.
    pub fn save(&self) {
        #[cfg(not(test))]
        if let Some(path) = default_prefs_path() {
            let _ = self.save_to(&path);
        }
    }

    /// Atomically writes preferences to `path` via a sibling temporary file and rename.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("prefs.cfg");
        let tmp_name = format!("{file_name}.tmp.{}.{seq}", std::process::id());
        let tmp_path = path.with_file_name(tmp_name);

        let data = self.serialize();
        std::fs::write(&tmp_path, data.as_bytes())?;
        if let Err(err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err);
        }
        Ok(())
    }

    /// Returns the best existing starting directory for a dialog of `kind`, checking:
    /// 1. Category-specific remembered directory (walking up to closest existing ancestor)
    /// 2. Global `last_dir` (walking up to closest existing ancestor)
    /// 3. Optional `fallback` path (walking up to closest existing ancestor)
    pub fn initial_dir(&self, kind: DirKind, fallback: Option<&Path>) -> Option<PathBuf> {
        let category = self.dir_slot(kind).as_deref();
        [category, self.last_dir.as_deref(), fallback]
            .into_iter()
            .flatten()
            .find_map(closest_existing_dir)
    }

    /// Extracts the parent directory of `file_path`, updates both the category slot
    /// and `last_dir`, and persists the preferences.
    pub fn remember_file(&mut self, kind: DirKind, file_path: &Path) {
        if let Some(parent) = file_path.parent() {
            if !parent.as_os_str().is_empty() {
                self.remember_dir(kind, parent);
            }
        }
    }

    /// Updates both the category slot and `last_dir` to `dir_path` and persists the preferences.
    pub fn remember_dir(&mut self, kind: DirKind, dir_path: &Path) {
        if dir_path.as_os_str().is_empty() {
            return;
        }
        let dir = dir_path.to_path_buf();
        *self.dir_slot_mut(kind) = Some(dir.clone());
        self.last_dir = Some(dir);
        self.save();
    }

    fn dir_slot(&self, kind: DirKind) -> &Option<PathBuf> {
        match kind {
            DirKind::Worlds => &self.worlds_dir,
            DirKind::Objects => &self.objects_dir,
            DirKind::Brushes => &self.brushes_dir,
            DirKind::Heightmaps => &self.heightmaps_dir,
            DirKind::MinecraftSaves => &self.mc_saves_dir,
        }
    }

    fn dir_slot_mut(&mut self, kind: DirKind) -> &mut Option<PathBuf> {
        match kind {
            DirKind::Worlds => &mut self.worlds_dir,
            DirKind::Objects => &mut self.objects_dir,
            DirKind::Brushes => &mut self.brushes_dir,
            DirKind::Heightmaps => &mut self.heightmaps_dir,
            DirKind::MinecraftSaves => &mut self.mc_saves_dir,
        }
    }

    fn parse(contents: &str) -> Self {
        let mut prefs = Self::default();
        for raw_line in contents.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            let path = Some(PathBuf::from(value));
            match key {
                "last_dir" => prefs.last_dir = path,
                "worlds_dir" => prefs.worlds_dir = path,
                "objects_dir" => prefs.objects_dir = path,
                "brushes_dir" => prefs.brushes_dir = path,
                "heightmaps_dir" => prefs.heightmaps_dir = path,
                "mc_saves_dir" => prefs.mc_saves_dir = path,
                _ => {}
            }
        }
        prefs
    }

    fn serialize(&self) -> String {
        let mut out = String::from("# Groundwork user preferences\n");
        let entries: [(&str, Option<&PathBuf>); 6] = [
            ("last_dir", self.last_dir.as_ref()),
            ("worlds_dir", self.worlds_dir.as_ref()),
            ("objects_dir", self.objects_dir.as_ref()),
            ("brushes_dir", self.brushes_dir.as_ref()),
            ("heightmaps_dir", self.heightmaps_dir.as_ref()),
            ("mc_saves_dir", self.mc_saves_dir.as_ref()),
        ];
        for (key, value) in entries {
            if let Some(path) = value.and_then(|p| p.to_str()) {
                let sanitized = path.replace(['\r', '\n'], "");
                if !sanitized.is_empty() {
                    out.push_str(key);
                    out.push('=');
                    out.push_str(&sanitized);
                    out.push('\n');
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn unique_temp_dir(label: &str) -> PathBuf {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "groundwork_prefs_{label}_{}_{id}",
            std::process::id()
        ))
    }

    #[test]
    fn round_trip_save_and_load() {
        let root = unique_temp_dir("roundtrip");
        let cfg_path = root.join("nested").join("prefs.cfg");

        let prefs = UserPrefs {
            last_dir: Some(PathBuf::from("/tmp/last")),
            worlds_dir: Some(PathBuf::from("/tmp/my worlds")),
            objects_dir: Some(PathBuf::from("/tmp/objects")),
            brushes_dir: Some(PathBuf::from("/tmp/brushes")),
            heightmaps_dir: Some(PathBuf::from("/tmp/heightmaps")),
            mc_saves_dir: Some(PathBuf::from("/tmp/Application Support/minecraft/saves")),
        };

        prefs.save_to(&cfg_path).expect("save_to should succeed");
        let loaded = UserPrefs::load_from(&cfg_path);
        assert_eq!(loaded, prefs);

        // Overwrite existing file atomically with updated values.
        let mut updated = prefs.clone();
        updated.brushes_dir = None;
        updated.worlds_dir = Some(PathBuf::from("/tmp/new_worlds"));
        updated
            .save_to(&cfg_path)
            .expect("overwrite should succeed");
        assert_eq!(UserPrefs::load_from(&cfg_path), updated);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn load_from_missing_or_corrupt_returns_default() {
        let root = unique_temp_dir("corrupt");
        let missing = root.join("does_not_exist.cfg");
        assert_eq!(UserPrefs::load_from(&missing), UserPrefs::default());

        std::fs::create_dir_all(&root).unwrap();
        let weird = root.join("weird.cfg");
        std::fs::write(
            &weird,
            "# comment\nnot_a_pair\nunknown_key=/foo\nworlds_dir=\n  objects_dir = /valid/path \n",
        )
        .unwrap();
        let loaded = UserPrefs::load_from(&weird);
        assert_eq!(loaded.worlds_dir, None);
        assert_eq!(loaded.objects_dir, Some(PathBuf::from("/valid/path")));
        assert_eq!(loaded.last_dir, None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn initial_dir_walks_ancestors_and_falls_back() {
        let root = unique_temp_dir("ancestors");
        let existing_parent = root.join("existing_parent");
        let fallback_dir = root.join("fallback");
        let last_existing = root.join("last_existing");
        std::fs::create_dir_all(&existing_parent).unwrap();
        std::fs::create_dir_all(&fallback_dir).unwrap();
        std::fs::create_dir_all(&last_existing).unwrap();

        // Missing child under an existing parent walks up to that parent.
        let prefs = UserPrefs {
            worlds_dir: Some(existing_parent.join("deleted_sub").join("deep")),
            last_dir: Some(last_existing.clone()),
            ..Default::default()
        };
        assert_eq!(
            prefs.initial_dir(DirKind::Worlds, Some(&fallback_dir)),
            Some(existing_parent.clone())
        );

        // When category slot is None, falls back to last_dir.
        assert_eq!(
            prefs.initial_dir(DirKind::Brushes, Some(&fallback_dir)),
            Some(last_existing.clone())
        );

        // When both category and last_dir are None, falls back to fallback (walking up from file path).
        let empty = UserPrefs::default();
        let fallback_file = fallback_dir.join("heightmap.png");
        assert_eq!(
            empty.initial_dir(DirKind::Heightmaps, Some(&fallback_file)),
            Some(fallback_dir.clone())
        );
        assert_eq!(empty.initial_dir(DirKind::Heightmaps, None), None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remember_file_and_dir_update_slots() {
        let mut prefs = UserPrefs::default();
        let file = PathBuf::from("alpha").join("beta").join("world.gw");
        prefs.remember_file(DirKind::Worlds, &file);
        let expected_parent = PathBuf::from("alpha").join("beta");
        assert_eq!(prefs.worlds_dir, Some(expected_parent.clone()));
        assert_eq!(prefs.last_dir, Some(expected_parent));

        let mc_dir = PathBuf::from("saves").join("Survival");
        prefs.remember_dir(DirKind::MinecraftSaves, &mc_dir);
        assert_eq!(prefs.mc_saves_dir, Some(mc_dir.clone()));
        assert_eq!(prefs.last_dir, Some(mc_dir));
    }

    #[test]
    fn platform_prefs_paths_match_conventions() {
        assert_eq!(
            prefs_path_for("windows", Some(Path::new(r"C:\AppData")), None, None),
            Some(
                PathBuf::from(r"C:\AppData")
                    .join("Groundwork")
                    .join("prefs.cfg")
            )
        );
        assert_eq!(
            prefs_path_for("macos", None, Some(Path::new("/Users/alice")), None),
            Some(
                PathBuf::from("/Users/alice")
                    .join("Library")
                    .join("Application Support")
                    .join("Groundwork")
                    .join("prefs.cfg")
            )
        );
        assert_eq!(
            prefs_path_for(
                "linux",
                None,
                Some(Path::new("/home/alice")),
                Some(Path::new("/home/alice/.xdg"))
            ),
            Some(
                PathBuf::from("/home/alice/.xdg")
                    .join("groundwork")
                    .join("prefs.cfg")
            )
        );
        assert_eq!(
            prefs_path_for(
                "linux",
                None,
                Some(Path::new("/home/alice")),
                Some(Path::new(""))
            ),
            Some(
                PathBuf::from("/home/alice")
                    .join(".config")
                    .join("groundwork")
                    .join("prefs.cfg")
            )
        );
        // Smoke-check runtime platform helper doesn't panic.
        let _ = default_prefs_path();
    }
}
