//! A loaded map package: Info.dat parsed, files reachable, difficulties loaded on demand.

use super::beatmap::{parse_audio_data, parse_beatmap, parse_lightshow};
use super::info::parse_info;
use super::model::{Beatmap, DifficultyInfo, MapInfo, Schema};
use super::source::{MapFiles, MapSource};
use super::MapError;
use crate::game::bpm_map::BpmMap;

pub struct MapPackage {
    pub info: MapInfo,
    files: MapFiles,
}

impl MapPackage {
    /// Locate and parse Info.dat in the source.
    pub fn open(source: Box<dyn MapSource>) -> Result<Self, MapError> {
        let files = MapFiles::new(source)?;
        let info = parse_info(&files.read("Info.dat")?, "Info.dat")?;
        Ok(Self { info, files })
    }

    /// Parse one difficulty, with its timing resolved (v4 tempo comes from the audio-data file).
    pub fn load_beatmap(&self, diff: &DifficultyInfo) -> Result<Beatmap, MapError> {
        let file = &diff.beatmap_file;
        let mut map = parse_beatmap(&self.files.read(file)?, file, self.info.bpm)?;
        if map.schema == Schema::V4 {
            match self.info.audio_data_file.as_deref().map(|f| (f, self.files.read(f))) {
                Some((f, Ok(bytes))) => match parse_audio_data(&bytes, f) {
                    Ok((freq, regions)) => map.timing = BpmMap::from_regions(self.info.bpm, freq, &regions),
                    Err(e) => map.warnings.push(format!("ignored audio data: {e}")),
                },
                Some((f, Err(_))) => map.warnings.push(format!("audio data file {f} is missing; using a constant BPM")),
                None => {}
            }
            if let Some(f) = diff.lightshow_file.as_deref() {
                match self.files.read(f).and_then(|bytes| parse_lightshow(&bytes, f)) {
                    Ok(lights) => map.lights = lights,
                    Err(e) => map.warnings.push(format!("no lighting: {e}")),
                }
            }
        }
        Ok(map)
    }

    /// The song audio (`.egg` = Ogg Vorbis).
    pub fn song_bytes(&self) -> Result<Vec<u8>, MapError> {
        self.files.read(&self.info.song_file)
    }

    /// Cover image bytes, if the map has a readable one.
    pub fn cover_bytes(&self) -> Option<Vec<u8>> {
        self.files.read(self.info.cover_file.as_deref()?).ok()
    }

    /// Whether a map-relative file exists (case-insensitive).
    pub fn has_file(&self, name: &str) -> bool {
        self.files.exists(name)
    }

    /// The level hash BeatSaver uses: SHA-1 (lowercase hex) of `Info.dat` followed by every
    /// difficulty file in Info.dat order. Files that are listed but missing are skipped.
    pub fn level_hash(&self) -> String {
        let mut sha = sha1_smol::Sha1::new();
        if let Ok(info) = self.files.read("Info.dat") {
            sha.update(&info);
        }
        for d in &self.info.difficulties {
            if let Ok(bytes) = self.files.read(&d.beatmap_file) {
                sha.update(&bytes);
            }
        }
        sha.digest().to_string()
    }
}

/// A map opened for play: its playable difficulties, the default one parsed, and the song file.
/// Pure Rust, so it can be built on a background thread; only decoding the audio needs the engine.
pub struct PlayableMap {
    pub package: MapPackage,
    /// Playable difficulties only, in Info.dat order.
    pub difficulties: Vec<DifficultyInfo>,
    pub selected: usize,
    pub beatmap: Beatmap,
    /// BeatSaver level hash, keys the high scores.
    pub hash: String,
    /// The song file's bytes (Ogg Vorbis).
    pub song: Vec<u8>,
}

impl PlayableMap {
    /// Open a map and load its default playable difficulty and song; errors are user-facing text.
    pub fn open(source: Box<dyn MapSource>) -> Result<Self, String> {
        let package = MapPackage::open(source).map_err(|e| e.to_string())?;
        let difficulties: Vec<DifficultyInfo> = package.info.playable_difficulties().cloned().collect();
        let Some(default) = package.info.default_difficulty() else {
            let mut mods: Vec<String> = package.info.difficulties.iter().flat_map(|d| d.requirements.clone()).collect();
            mods.sort();
            mods.dedup();
            return Err(if mods.is_empty() {
                "no playable difficulties (only 360°/90°/Lightshow)".to_string()
            } else {
                format!("every difficulty needs mods: {}", mods.join(", "))
            });
        };
        let selected = difficulties.iter().position(|d| d == default).unwrap_or(0);
        let beatmap = package.load_beatmap(&difficulties[selected]).map_err(|e| e.to_string())?;
        let song = package.song_bytes().map_err(|e| e.to_string())?;
        let hash = package.level_hash();
        Ok(Self { package, difficulties, selected, beatmap, hash, song })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::model::Difficulty;
    use crate::maps::source::tests::make_zip;
    use crate::maps::source::ZipSource;

    /// Package from an in-memory zip of `files`.
    fn open_zip(files: &[(&str, &[u8])]) -> MapPackage {
        MapPackage::open(Box::new(ZipSource::new(make_zip(files)).unwrap())).unwrap()
    }

    #[test]
    fn v2_package_end_to_end() {
        let pkg = open_zip(&[
            ("Info.dat", include_bytes!("../../fixtures/v2/Info.dat")),
            ("ExpertStandard.dat", include_bytes!("../../fixtures/v2/ExpertStandard.dat")),
            ("song.egg", b"OggS..."),
        ]);
        let diff = pkg.info.default_difficulty().unwrap().clone();
        assert_eq!(diff.difficulty, Difficulty::Expert);
        let map = pkg.load_beatmap(&diff).unwrap();
        assert_eq!(map.notes.len(), 4);
        assert_eq!(pkg.song_bytes().unwrap(), b"OggS...");
        assert!(pkg.cover_bytes().is_none()); // listed but not in the zip
        // A difficulty whose file is missing is an error, not a panic.
        let easy = pkg.info.difficulties[0].clone();
        assert!(matches!(pkg.load_beatmap(&easy), Err(MapError::MissingFile(_))));

        let mut sha = sha1_smol::Sha1::new();
        sha.update(include_bytes!("../../fixtures/v2/Info.dat"));
        sha.update(include_bytes!("../../fixtures/v2/ExpertStandard.dat"));
        assert_eq!(pkg.level_hash(), sha.digest().to_string());
        assert_eq!(pkg.level_hash().len(), 40);
    }

    #[test]
    fn playable_map_picks_the_default_and_reads_the_song() {
        let bytes = make_zip(&[
            ("Info.dat", include_bytes!("../../fixtures/v2/Info.dat")),
            ("ExpertStandard.dat", include_bytes!("../../fixtures/v2/ExpertStandard.dat")),
            ("song.egg", b"OggS..."),
        ]);
        let map = PlayableMap::open(Box::new(ZipSource::new(bytes).unwrap())).unwrap();
        assert_eq!(map.difficulties[map.selected].difficulty, Difficulty::Expert);
        assert_eq!(map.beatmap.notes.len(), 4);
        assert_eq!(map.song, b"OggS...");
        assert_eq!(map.hash.len(), 40);
        let no_song = make_zip(&[
            ("Info.dat", include_bytes!("../../fixtures/v2/Info.dat")),
            ("ExpertStandard.dat", include_bytes!("../../fixtures/v2/ExpertStandard.dat")),
        ]);
        assert!(PlayableMap::open(Box::new(ZipSource::new(no_song).unwrap())).is_err());
    }

    #[test]
    fn v4_package_uses_audio_data_for_timing() {
        let pkg = open_zip(&[
            ("Info.dat", include_bytes!("../../fixtures/v4/Info.dat")),
            ("ExpertPlusStandard.dat", include_bytes!("../../fixtures/v4/ExpertPlusStandard.dat")),
            ("bpminfo.dat", include_bytes!("../../fixtures/v4/BPMInfo.dat")),
            ("Lightshow.dat", include_bytes!("../../fixtures/v4/Lightshow.dat")),
            ("song.ogg", b"OggS"),
        ]);
        let diff = pkg.info.default_difficulty().unwrap().clone();
        let map = pkg.load_beatmap(&diff).unwrap();
        // Info says 100 BPM, but the audio data's first region is 120 BPM.
        assert!((map.timing.bpm_at(0.0) - 120.0).abs() < 1e-9);
        // Its lighting comes from the lightshow file.
        assert_eq!(map.lights.len(), 4);
    }

    /// Run against real BeatSaver zips:
    /// `JELLO_MAP_DIR=/path/to/zips cargo test real_maps -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_maps() {
        let dir = std::env::var("JELLO_MAP_DIR").expect("set JELLO_MAP_DIR to a folder of map zips");
        let mut zips: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")))
            .collect();
        zips.sort();
        assert!(!zips.is_empty(), "no zips found");
        for path in zips {
            let start = std::time::Instant::now();
            let pkg = MapPackage::open(Box::new(ZipSource::new(std::fs::read(&path).unwrap()).unwrap()))
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(pkg.has_file(&pkg.info.song_file), "{}: song file missing", path.display());
            println!(
                "{} — {} / {} [{}] Info v{} {} BPM",
                path.file_name().unwrap().to_string_lossy(),
                pkg.info.title(),
                pkg.info.song_author,
                pkg.info.mapper,
                pkg.info.version,
                pkg.info.bpm
            );
            for d in &pkg.info.difficulties {
                match pkg.load_beatmap(d) {
                    Ok(m) => println!(
                        "   {:<10} {:<11} v{:<6} {:>5} notes {:>4} bombs {:>4} walls {:>3} arcs {:>3} chains {:>5} lights {:>2} bpm segs  {:>5.2} nps {}{}",
                        d.characteristic,
                        d.display_name(),
                        m.version,
                        m.notes.len(),
                        m.bombs.len(),
                        m.walls.len(),
                        m.arcs.len(),
                        m.chains.len(),
                        m.lights.len(),
                        m.timing.segment_count(),
                        m.nps(),
                        if d.is_playable() { "" } else { "(not playable) " },
                        m.warnings.join("; "),
                    ),
                    Err(e) => panic!("{}: {}: {e}", path.display(), d.beatmap_file),
                }
            }
            println!("   loaded in {:?}", start.elapsed());
        }
    }
}
