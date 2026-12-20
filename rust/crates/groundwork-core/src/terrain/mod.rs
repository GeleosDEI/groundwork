//! Terrain types. Port of `org.pepsoft.worldpainter.Terrain`.

#[rustfmt::skip]
mod table;

pub use table::Terrain;
use table::TABLE;

/// How faithfully the Rust exporter reproduces the Java terrain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fidelity {
    /// A single top block over a single underground block, as in Java.
    Exact,
    /// Several materials mixed with noise, and/or plants on top. `top` and
    /// `under` are only representative (for previews); the exporter has the
    /// full rules.
    Mixed,
    /// User-configured custom material; not supported yet.
    Custom,
}

#[derive(Debug)]
pub struct TerrainInfo {
    pub terrain: Terrain,
    /// The Java enum constant name, e.g. `"BARE_GRASS"`.
    pub id: &'static str,
    /// Display name, e.g. `"Bare Grass"`.
    pub name: &'static str,
    /// Surface block.
    pub top: Option<&'static str>,
    /// Block used for the rest of the top layer.
    pub under: Option<&'static str>,
    pub fidelity: Fidelity,
    /// Biome for automatic biomes (WorldPainter biome id), e.g. desert for
    /// Desert and beach for Beaches.
    pub default_biome: u8,
}

impl Terrain {
    pub fn all() -> &'static [TerrainInfo] {
        &TABLE
    }

    pub fn info(self) -> &'static TerrainInfo {
        &TABLE[self as usize]
    }

    /// Java enum ordinal, which is what tiles store.
    pub fn ordinal(self) -> u8 {
        self as u8
    }

    pub fn from_ordinal(ordinal: u8) -> Option<Terrain> {
        TABLE.get(ordinal as usize).map(|i| i.terrain)
    }

    /// Looks up a terrain by Java constant name (`BARE_GRASS`), display name
    /// (`Bare Grass`) or Rust variant name (`BareGrass`), ignoring case,
    /// spaces and underscores.
    pub fn find(query: &str) -> Option<Terrain> {
        let key = normalise(query);
        TABLE
            .iter()
            .find(|i| normalise(i.id) == key || normalise(i.name) == key)
            .map(|i| i.terrain)
    }

    /// Returns the `Terrain::Custom1..=Custom96` variant for `slot` (`1..=96`).
    pub fn from_custom_slot(slot: u8) -> Option<Terrain> {
        if (1..=96).contains(&slot) {
            Some(CUSTOM_SLOTS[(slot - 1) as usize])
        } else {
            None
        }
    }

    /// Returns the `1..=96` custom slot index if this terrain is `Custom1..=Custom96`.
    pub fn custom_slot(self) -> Option<u8> {
        Some(match self {
            Terrain::Custom1 => 1,
            Terrain::Custom2 => 2,
            Terrain::Custom3 => 3,
            Terrain::Custom4 => 4,
            Terrain::Custom5 => 5,
            Terrain::Custom6 => 6,
            Terrain::Custom7 => 7,
            Terrain::Custom8 => 8,
            Terrain::Custom9 => 9,
            Terrain::Custom10 => 10,
            Terrain::Custom11 => 11,
            Terrain::Custom12 => 12,
            Terrain::Custom13 => 13,
            Terrain::Custom14 => 14,
            Terrain::Custom15 => 15,
            Terrain::Custom16 => 16,
            Terrain::Custom17 => 17,
            Terrain::Custom18 => 18,
            Terrain::Custom19 => 19,
            Terrain::Custom20 => 20,
            Terrain::Custom21 => 21,
            Terrain::Custom22 => 22,
            Terrain::Custom23 => 23,
            Terrain::Custom24 => 24,
            Terrain::Custom25 => 25,
            Terrain::Custom26 => 26,
            Terrain::Custom27 => 27,
            Terrain::Custom28 => 28,
            Terrain::Custom29 => 29,
            Terrain::Custom30 => 30,
            Terrain::Custom31 => 31,
            Terrain::Custom32 => 32,
            Terrain::Custom33 => 33,
            Terrain::Custom34 => 34,
            Terrain::Custom35 => 35,
            Terrain::Custom36 => 36,
            Terrain::Custom37 => 37,
            Terrain::Custom38 => 38,
            Terrain::Custom39 => 39,
            Terrain::Custom40 => 40,
            Terrain::Custom41 => 41,
            Terrain::Custom42 => 42,
            Terrain::Custom43 => 43,
            Terrain::Custom44 => 44,
            Terrain::Custom45 => 45,
            Terrain::Custom46 => 46,
            Terrain::Custom47 => 47,
            Terrain::Custom48 => 48,
            Terrain::Custom49 => 49,
            Terrain::Custom50 => 50,
            Terrain::Custom51 => 51,
            Terrain::Custom52 => 52,
            Terrain::Custom53 => 53,
            Terrain::Custom54 => 54,
            Terrain::Custom55 => 55,
            Terrain::Custom56 => 56,
            Terrain::Custom57 => 57,
            Terrain::Custom58 => 58,
            Terrain::Custom59 => 59,
            Terrain::Custom60 => 60,
            Terrain::Custom61 => 61,
            Terrain::Custom62 => 62,
            Terrain::Custom63 => 63,
            Terrain::Custom64 => 64,
            Terrain::Custom65 => 65,
            Terrain::Custom66 => 66,
            Terrain::Custom67 => 67,
            Terrain::Custom68 => 68,
            Terrain::Custom69 => 69,
            Terrain::Custom70 => 70,
            Terrain::Custom71 => 71,
            Terrain::Custom72 => 72,
            Terrain::Custom73 => 73,
            Terrain::Custom74 => 74,
            Terrain::Custom75 => 75,
            Terrain::Custom76 => 76,
            Terrain::Custom77 => 77,
            Terrain::Custom78 => 78,
            Terrain::Custom79 => 79,
            Terrain::Custom80 => 80,
            Terrain::Custom81 => 81,
            Terrain::Custom82 => 82,
            Terrain::Custom83 => 83,
            Terrain::Custom84 => 84,
            Terrain::Custom85 => 85,
            Terrain::Custom86 => 86,
            Terrain::Custom87 => 87,
            Terrain::Custom88 => 88,
            Terrain::Custom89 => 89,
            Terrain::Custom90 => 90,
            Terrain::Custom91 => 91,
            Terrain::Custom92 => 92,
            Terrain::Custom93 => 93,
            Terrain::Custom94 => 94,
            Terrain::Custom95 => 95,
            Terrain::Custom96 => 96,
            _ => return None,
        })
    }
}

const CUSTOM_SLOTS: [Terrain; 96] = [
    Terrain::Custom1,
    Terrain::Custom2,
    Terrain::Custom3,
    Terrain::Custom4,
    Terrain::Custom5,
    Terrain::Custom6,
    Terrain::Custom7,
    Terrain::Custom8,
    Terrain::Custom9,
    Terrain::Custom10,
    Terrain::Custom11,
    Terrain::Custom12,
    Terrain::Custom13,
    Terrain::Custom14,
    Terrain::Custom15,
    Terrain::Custom16,
    Terrain::Custom17,
    Terrain::Custom18,
    Terrain::Custom19,
    Terrain::Custom20,
    Terrain::Custom21,
    Terrain::Custom22,
    Terrain::Custom23,
    Terrain::Custom24,
    Terrain::Custom25,
    Terrain::Custom26,
    Terrain::Custom27,
    Terrain::Custom28,
    Terrain::Custom29,
    Terrain::Custom30,
    Terrain::Custom31,
    Terrain::Custom32,
    Terrain::Custom33,
    Terrain::Custom34,
    Terrain::Custom35,
    Terrain::Custom36,
    Terrain::Custom37,
    Terrain::Custom38,
    Terrain::Custom39,
    Terrain::Custom40,
    Terrain::Custom41,
    Terrain::Custom42,
    Terrain::Custom43,
    Terrain::Custom44,
    Terrain::Custom45,
    Terrain::Custom46,
    Terrain::Custom47,
    Terrain::Custom48,
    Terrain::Custom49,
    Terrain::Custom50,
    Terrain::Custom51,
    Terrain::Custom52,
    Terrain::Custom53,
    Terrain::Custom54,
    Terrain::Custom55,
    Terrain::Custom56,
    Terrain::Custom57,
    Terrain::Custom58,
    Terrain::Custom59,
    Terrain::Custom60,
    Terrain::Custom61,
    Terrain::Custom62,
    Terrain::Custom63,
    Terrain::Custom64,
    Terrain::Custom65,
    Terrain::Custom66,
    Terrain::Custom67,
    Terrain::Custom68,
    Terrain::Custom69,
    Terrain::Custom70,
    Terrain::Custom71,
    Terrain::Custom72,
    Terrain::Custom73,
    Terrain::Custom74,
    Terrain::Custom75,
    Terrain::Custom76,
    Terrain::Custom77,
    Terrain::Custom78,
    Terrain::Custom79,
    Terrain::Custom80,
    Terrain::Custom81,
    Terrain::Custom82,
    Terrain::Custom83,
    Terrain::Custom84,
    Terrain::Custom85,
    Terrain::Custom86,
    Terrain::Custom87,
    Terrain::Custom88,
    Terrain::Custom89,
    Terrain::Custom90,
    Terrain::Custom91,
    Terrain::Custom92,
    Terrain::Custom93,
    Terrain::Custom94,
    Terrain::Custom95,
    Terrain::Custom96,
];

impl std::fmt::Display for Terrain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.info().name)
    }
}

fn normalise(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_order_matches_ordinals() {
        for (i, info) in Terrain::all().iter().enumerate() {
            assert_eq!(info.terrain as usize, i, "{}", info.id);
        }
    }

    #[test]
    fn java_ordinals_are_preserved() {
        // Spot checks against the Java enum declaration order.
        assert_eq!(Terrain::Grass.ordinal(), 0);
        assert_eq!(Terrain::Water.ordinal(), 6);
        assert_eq!(Terrain::PaleMoss.ordinal(), 161);
    }

    #[test]
    fn finds_by_any_name() {
        assert_eq!(Terrain::find("BARE_GRASS"), Some(Terrain::BareGrass));
        assert_eq!(Terrain::find("bare grass"), Some(Terrain::BareGrass));
        assert_eq!(Terrain::find("Terracotta"), Some(Terrain::HardenedClay));
        assert_eq!(Terrain::find("nope"), None);
    }

    #[test]
    fn custom_slots_round_trip_all_96() {
        assert_eq!(Terrain::from_custom_slot(0), None);
        assert_eq!(Terrain::from_custom_slot(97), None);
        assert_eq!(Terrain::Grass.custom_slot(), None);
        for slot in 1..=96 {
            let t = Terrain::from_custom_slot(slot).unwrap();
            assert_eq!(t.custom_slot(), Some(slot));
            assert_eq!(t.info().fidelity, Fidelity::Custom);
            assert_eq!(t.info().id, format!("CUSTOM_{slot}"));
        }
    }
}
