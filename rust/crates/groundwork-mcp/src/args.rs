//! Typed access to tool-call arguments.

use groundwork_core::brush::{default_brushes_dir, load_brushes_from_dir, CustomBrush};
use groundwork_core::ops::{BrushFilter, Falloff, MaterialTarget, Shape};
use groundwork_core::{layers, Terrain};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;

/// Maximum number of columns accepted by a single brush or filtered operation.
pub const MAX_AREA: u64 = 16 * 1024 * 1024;

pub struct Args<'a>(pub &'a Value);

impl Args<'_> {
    fn raw(&self, key: &str) -> Option<&Value> {
        self.0.get(key).filter(|v| !v.is_null())
    }

    pub fn has(&self, key: &str) -> bool {
        self.raw(key).is_some()
    }

    pub fn f64(&self, key: &str) -> Result<Option<f64>, String> {
        self.raw(key)
            .map(|v| v.as_f64().ok_or_else(|| format!("{key} must be a number")))
            .transpose()
    }

    pub fn f32(&self, key: &str) -> Result<Option<f32>, String> {
        Ok(self.f64(key)?.map(|v| v as f32))
    }

    pub fn i32(&self, key: &str) -> Result<Option<i32>, String> {
        self.f64(key)?
            .map(|v| {
                if v.fract() != 0.0 || v < i32::MIN as f64 || v > i32::MAX as f64 {
                    Err(format!("{key} must be a whole number"))
                } else {
                    Ok(v as i32)
                }
            })
            .transpose()
    }

    pub fn u64(&self, key: &str) -> Result<Option<u64>, String> {
        match self.raw(key) {
            None => Ok(None),
            Some(Value::Number(n)) => n
                .as_u64()
                .or_else(|| n.as_i64().map(|i| i as u64))
                .map(Some)
                .ok_or_else(|| format!("{key} must be an integer")),
            // Minecraft seeds are often quoted to survive JSON number precision.
            Some(Value::String(s)) => s
                .parse::<i64>()
                .map(|i| Some(i as u64))
                .or_else(|_| s.parse::<u64>().map(Some))
                .map_err(|_| format!("{key} must be an integer")),
            Some(_) => Err(format!("{key} must be an integer")),
        }
    }

    pub fn bool(&self, key: &str) -> Result<Option<bool>, String> {
        self.raw(key)
            .map(|v| {
                v.as_bool()
                    .ok_or_else(|| format!("{key} must be true or false"))
            })
            .transpose()
    }

    pub fn str(&self, key: &str) -> Result<Option<&str>, String> {
        self.raw(key)
            .map(|v| v.as_str().ok_or_else(|| format!("{key} must be a string")))
            .transpose()
    }

    pub fn req_i32(&self, key: &str) -> Result<i32, String> {
        self.i32(key)?
            .ok_or_else(|| format!("missing required argument {key}"))
    }

    pub fn req_f32(&self, key: &str) -> Result<f32, String> {
        self.f32(key)?
            .ok_or_else(|| format!("missing required argument {key}"))
    }

    pub fn req_str(&self, key: &str) -> Result<&str, String> {
        self.str(key)?
            .ok_or_else(|| format!("missing required argument {key}"))
    }

    /// Brush area: a rectangle if `x0..y1` are given, otherwise a circle,
    /// square, organic, or custom bitmap brush of `radius` around `x`, `y`.
    pub fn shape(&self) -> Result<Shape, String> {
        let shape = if ["x0", "y0", "x1", "y1"].iter().any(|k| self.has(k)) {
            Shape::Rect {
                x0: self.req_i32("x0")?,
                y0: self.req_i32("y0")?,
                x1: self.req_i32("x1")?,
                y1: self.req_i32("y1")?,
            }
        } else {
            let (x, y) = (self.req_i32("x")?, self.req_i32("y")?);
            let radius = self.f32("radius")?.unwrap_or(0.0);
            if !radius.is_finite() || radius < 0.0 {
                return Err("radius must not be negative".into());
            }
            match self.str("brush")?.unwrap_or("circle") {
                "circle" => Shape::Circle { x, y, radius },
                "square" => Shape::Square {
                    x,
                    y,
                    radius: radius.round() as i32,
                },
                // Noise fixed in world space, so overlapping dabs agree.
                "organic" => Shape::Organic {
                    x,
                    y,
                    radius,
                    seed: 0x6f72_6761_6e69,
                },
                "custom" => {
                    let rotation_deg = self.f32("rotation")?.unwrap_or(0.0);
                    if !rotation_deg.is_finite() {
                        return Err("rotation must be a finite number".into());
                    }
                    let brush = self.custom_brush()?;
                    Shape::Custom {
                        x,
                        y,
                        radius,
                        rotation_deg,
                        brush,
                    }
                }
                other => {
                    return Err(format!(
                        "unknown brush {other:?}; use circle, square, organic or custom"
                    ))
                }
            }
        };
        if shape.area() > MAX_AREA {
            return Err(format!(
                "area of {} columns is too large (limit {MAX_AREA})",
                shape.area()
            ));
        }
        Ok(shape)
    }

    /// Loads a custom bitmap brush from either `brush_name` (installed brushes
    /// directory) or `brush_path` (direct PNG file path).
    fn custom_brush(&self) -> Result<Arc<CustomBrush>, String> {
        match (self.str("brush_name")?, self.str("brush_path")?) {
            (Some(_), Some(_)) => Err("specify either brush_name or brush_path, not both".into()),
            (None, None) => Err("custom brush requires brush_name or brush_path".into()),
            (Some(name), None) => {
                let dir = default_brushes_dir()
                    .ok_or_else(|| "cannot determine custom brushes directory".to_owned())?;
                find_custom_brush_in_dir(&dir, name)
            }
            (None, Some(path)) => CustomBrush::load_png(path)
                .map(Arc::new)
                .map_err(|e| format!("cannot load custom brush {path:?}: {e}")),
        }
    }

    /// Parses per-column brush filter arguments (`above_y`, `below_y`,
    /// `above_slope`, `below_slope`, `only_on`, `except_on`, and legacy
    /// `dry_land_only`).
    pub fn filter(&self) -> Result<BrushFilter, String> {
        let at_or_above = self.i32("above_y")?;
        let at_or_below = self.i32("below_y")?;
        let above_slope_deg = self.slope_deg("above_slope")?;
        let below_slope_deg = self.slope_deg("below_slope")?;

        let dry_land_only = self.bool("dry_land_only")?.unwrap_or(false);
        let mut only_on = self
            .str("only_on")?
            .map(parse_material_target)
            .transpose()?;
        if dry_land_only {
            if only_on.is_some() {
                return Err("cannot specify both dry_land_only: true and only_on".into());
            }
            only_on = Some(MaterialTarget::DryLand);
        }
        let except_on = self
            .str("except_on")?
            .map(parse_material_target)
            .transpose()?;

        Ok(BrushFilter {
            at_or_above,
            at_or_below,
            above_slope_deg,
            below_slope_deg,
            only_on,
            except_on,
        })
    }

    fn slope_deg(&self, key: &str) -> Result<Option<f32>, String> {
        let Some(v) = self.f32(key)? else {
            return Ok(None);
        };
        if !v.is_finite() || !(0.0..=89.0).contains(&v) {
            return Err(format!("{key} must be between 0 and 89 degrees"));
        }
        Ok(Some(v))
    }

    pub fn falloff(&self, default: Falloff) -> Result<Falloff, String> {
        match self.str("falloff")? {
            None => Ok(default),
            Some(s) => Falloff::parse(s).ok_or_else(|| {
                format!("unknown falloff {s:?}; use constant, linear, smooth or spike")
            }),
        }
    }
}

/// Parses a `only_on`/`except_on` string into a [`MaterialTarget`].
pub fn parse_material_target(raw: &str) -> Result<MaterialTarget, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(
            "material target must not be empty; use dry_land, water, lava, layer:<name>, or a terrain from list_terrains"
                .into(),
        );
    }
    if s.eq_ignore_ascii_case("dry_land") || s.eq_ignore_ascii_case("dry land") {
        return Ok(MaterialTarget::DryLand);
    }
    if s.eq_ignore_ascii_case("water") {
        return Ok(MaterialTarget::Water);
    }
    if s.eq_ignore_ascii_case("lava") {
        return Ok(MaterialTarget::Lava);
    }
    if s.len() >= 6 && s.as_bytes()[..6].eq_ignore_ascii_case(b"layer:") {
        let layer_name = s[6..].trim();
        let layer = layers::find(layer_name).ok_or_else(|| {
            format!("unknown layer {layer_name:?} in material target {raw:?}; see list_layers")
        })?;
        return Ok(MaterialTarget::Layer(layer.id));
    }
    Terrain::find(s).map(MaterialTarget::Terrain).ok_or_else(|| {
        format!(
            "unknown material target {raw:?}; use dry_land, water, lava, layer:<name>, or a terrain from list_terrains"
        )
    })
}

/// Looks up an installed custom brush by name inside `dir` (exact stem match
/// first, then ASCII case-insensitive).
pub fn find_custom_brush_in_dir(dir: &Path, name: &str) -> Result<Arc<CustomBrush>, String> {
    let query = name.trim();
    let stem =
        if query.len() > 4 && query.as_bytes()[query.len() - 4..].eq_ignore_ascii_case(b".png") {
            &query[..query.len() - 4]
        } else {
            query
        };
    let brushes = load_brushes_from_dir(dir);
    if let Some(found) = brushes.iter().find(|b| b.name == stem) {
        return Ok(Arc::clone(found));
    }
    if let Some(found) = brushes.iter().find(|b| b.name.eq_ignore_ascii_case(stem)) {
        return Ok(Arc::clone(found));
    }
    Err(format!("unknown custom brush {name:?}; see list_brushes"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use groundwork_core::render::Image;
    use serde_json::json;

    fn write_test_png(path: &Path, width: u32, height: u32, grays: &[u8]) {
        let mut pixels = Vec::with_capacity(grays.len() * 4);
        for &g in grays {
            pixels.extend_from_slice(&[g, g, g, 255]);
        }
        let png = Image {
            width,
            height,
            pixels,
        }
        .to_png()
        .unwrap();
        std::fs::write(path, png).unwrap();
    }

    #[test]
    fn filter_defaults_height_and_slope_bounds() {
        let empty = json!({});
        let f = Args(&empty).filter().unwrap();
        assert!(f.is_empty());

        let bounded = json!({
            "above_y": -10,
            "below_y": 128,
            "above_slope": 0,
            "below_slope": 89,
        });
        let f = Args(&bounded).filter().unwrap();
        assert_eq!(f.at_or_above, Some(-10));
        assert_eq!(f.at_or_below, Some(128));
        assert_eq!(f.above_slope_deg, Some(0.0));
        assert_eq!(f.below_slope_deg, Some(89.0));

        let fractional = json!({ "above_slope": 22.5, "below_slope": 45.25 });
        let f = Args(&fractional).filter().unwrap();
        assert_eq!(f.above_slope_deg, Some(22.5));
        assert_eq!(f.below_slope_deg, Some(45.25));

        // Reject non-integer height and out-of-range slopes.
        assert!(Args(&json!({ "above_y": 12.5 })).filter().is_err());
        assert!(Args(&json!({ "below_y": "high" })).filter().is_err());
        assert!(Args(&json!({ "above_slope": -0.1 })).filter().is_err());
        assert!(Args(&json!({ "above_slope": 90 })).filter().is_err());
        assert!(Args(&json!({ "below_slope": 89.1 })).filter().is_err());
        assert!(Args(&json!({ "below_slope": -5 })).filter().is_err());
    }

    #[test]
    fn filter_material_targets_and_errors() {
        assert_eq!(
            parse_material_target("dry_land").unwrap(),
            MaterialTarget::DryLand
        );
        assert_eq!(
            parse_material_target("DRY_LAND").unwrap(),
            MaterialTarget::DryLand
        );
        assert_eq!(
            parse_material_target("water").unwrap(),
            MaterialTarget::Water
        );
        assert_eq!(parse_material_target("Lava").unwrap(), MaterialTarget::Lava);
        assert_eq!(
            parse_material_target("layer:frost").unwrap(),
            MaterialTarget::Layer("Frost")
        );
        assert_eq!(
            parse_material_target("LAYER:FloodWithLava").unwrap(),
            MaterialTarget::Layer("FloodWithLava")
        );
        assert_eq!(
            parse_material_target("layer:ReadOnly").unwrap(),
            MaterialTarget::Layer("ReadOnly")
        );
        assert_eq!(
            parse_material_target("layer:readonly").unwrap(),
            MaterialTarget::Layer("ReadOnly")
        );
        assert_eq!(
            parse_material_target("SAND").unwrap(),
            MaterialTarget::Terrain(Terrain::Sand)
        );
        assert_eq!(
            parse_material_target("Bare Grass").unwrap(),
            MaterialTarget::Terrain(Terrain::BareGrass)
        );

        let combo = json!({ "only_on": "layer:Deciduous", "except_on": "sand" });
        let f = Args(&combo).filter().unwrap();
        assert_eq!(f.only_on, Some(MaterialTarget::Layer("Deciduous")));
        assert_eq!(f.except_on, Some(MaterialTarget::Terrain(Terrain::Sand)));

        assert!(parse_material_target("").is_err());
        assert!(parse_material_target("layer:").is_err());
        assert!(parse_material_target("layer:NoSuchLayer").is_err());
        assert!(parse_material_target("unobtainium").is_err());
    }

    #[test]
    fn filter_dry_land_only_backward_compatibility() {
        let dry = json!({ "dry_land_only": true });
        let f = Args(&dry).filter().unwrap();
        assert_eq!(f.only_on, Some(MaterialTarget::DryLand));

        // dry_land_only: false does not conflict with only_on.
        let false_and_only = json!({ "dry_land_only": false, "only_on": "sand" });
        let f = Args(&false_and_only).filter().unwrap();
        assert_eq!(f.only_on, Some(MaterialTarget::Terrain(Terrain::Sand)));

        // dry_land_only: true combines cleanly with except_on.
        let dry_except = json!({ "dry_land_only": true, "except_on": "layer:Frost" });
        let f = Args(&dry_except).filter().unwrap();
        assert_eq!(f.only_on, Some(MaterialTarget::DryLand));
        assert_eq!(f.except_on, Some(MaterialTarget::Layer("Frost")));

        // dry_land_only: true + only_on returns a clear error.
        let conflict = json!({ "dry_land_only": true, "only_on": "sand" });
        let msg = Args(&conflict).filter().unwrap_err();
        assert!(msg.contains("dry_land_only") && msg.contains("only_on"));
    }

    #[test]
    fn custom_brush_shape_parsing_and_dir_lookup() {
        let dir =
            std::env::temp_dir().join(format!("groundwork-mcp-args-brush-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let png_path = dir.join("RidgePeak.png");
        write_test_png(&png_path, 2, 2, &[0, 255, 0, 255]);

        // Missing both brush_name and brush_path fails.
        let missing = json!({ "x": 0, "y": 0, "radius": 8, "brush": "custom" });
        assert!(Args(&missing).shape().unwrap_err().contains("brush_name"));

        // Providing both fails.
        let both = json!({
            "x": 0,
            "y": 0,
            "radius": 8,
            "brush": "custom",
            "brush_name": "RidgePeak",
            "brush_path": png_path,
        });
        assert!(Args(&both).shape().unwrap_err().contains("not both"));

        // Loading directly from brush_path defaults rotation to 0.0 and honours explicit rotation.
        let direct = json!({
            "x": 12,
            "y": -4,
            "radius": 10,
            "brush": "custom",
            "brush_path": png_path,
            "rotation": 90,
        });
        match Args(&direct).shape().unwrap() {
            Shape::Custom {
                x,
                y,
                radius,
                rotation_deg,
                brush,
            } => {
                assert_eq!((x, y), (12, -4));
                assert_eq!(radius, 10.0);
                assert_eq!(rotation_deg, 90.0);
                assert_eq!((brush.width, brush.height), (2, 2));
                assert_eq!(brush.name, "RidgePeak");
            }
            other => panic!("expected Shape::Custom, got {other:?}"),
        }

        // Directory lookup matches exact, case-insensitive, and .png suffix.
        assert_eq!(
            find_custom_brush_in_dir(&dir, "RidgePeak").unwrap().name,
            "RidgePeak"
        );
        assert_eq!(
            find_custom_brush_in_dir(&dir, "ridgepeak").unwrap().name,
            "RidgePeak"
        );
        assert_eq!(
            find_custom_brush_in_dir(&dir, "ridgepeak.PNG")
                .unwrap()
                .name,
            "RidgePeak"
        );
        assert!(find_custom_brush_in_dir(&dir, "missing").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
