//! Where a map's files come from: a zip in memory, or a folder on disk.
//!
//! Zips from BeatSaver usually hold the files at the top level, but some (hand-made ones especially)
//! wrap them in a folder, use `info.dat` instead of `Info.dat`, or use Windows `\` separators.
//! Lookups are case-insensitive and relative to the folder that holds Info.dat.

use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::{Path, PathBuf};

use super::MapError;

/// Biggest single file we'll decompress (audio included). Guards against zip bombs.
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// `Send`, so maps can be opened and parsed on a background thread.
pub trait MapSource: Send {
    /// Every file path in the source, `/`-separated.
    fn file_names(&self) -> Vec<String>;
    /// Read a file by its exact path from `file_names`.
    fn read_exact(&self, path: &str) -> Result<Vec<u8>, MapError>;
}

/// A whole zip held in memory (read via Godot's FileAccess so `res://` works on Android too).
pub struct ZipSource {
    bytes: Vec<u8>,
    names: Vec<String>,
}

impl ZipSource {
    /// Wrap zip bytes, reading the file list up front.
    pub fn new(bytes: Vec<u8>) -> Result<Self, MapError> {
        let archive = zip::ZipArchive::new(Cursor::new(&bytes[..])).map_err(zip_err)?;
        Ok(Self { names: archive_names(&archive), bytes })
    }
}

impl MapSource for ZipSource {
    /// File names cached at construction.
    fn file_names(&self) -> Vec<String> {
        self.names.clone()
    }

    /// Decompress one entry.
    fn read_exact(&self, path: &str) -> Result<Vec<u8>, MapError> {
        read_entry(&mut zip::ZipArchive::new(Cursor::new(&self.bytes[..])).map_err(zip_err)?, path)
    }
}

/// A zip on the local filesystem, read file by file (only the parts we need are ever in memory).
pub struct ZipFileSource {
    path: PathBuf,
    names: Vec<String>,
}

impl ZipFileSource {
    /// Open a zip on disk and read its file list.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, MapError> {
        let path = path.into();
        let archive = open_archive(&path)?;
        Ok(Self { names: archive_names(&archive), path })
    }
}

impl MapSource for ZipFileSource {
    /// File names cached at construction.
    fn file_names(&self) -> Vec<String> {
        self.names.clone()
    }

    /// Decompress one entry from disk.
    fn read_exact(&self, path: &str) -> Result<Vec<u8>, MapError> {
        // Reopening only re-reads the central directory: cheap next to the file itself.
        read_entry(&mut open_archive(&self.path)?, path)
    }
}

/// Wrap a zip error.
fn zip_err(e: zip::result::ZipError) -> MapError {
    MapError::Zip(e.to_string())
}

/// Open a zip file for reading.
fn open_archive(path: &Path) -> Result<zip::ZipArchive<BufReader<File>>, MapError> {
    let file = File::open(path).map_err(|e| MapError::Zip(format!("{}: {e}", path.display())))?;
    zip::ZipArchive::new(BufReader::new(file)).map_err(zip_err)
}

/// Entry names with `/` separators (some zips use `\`).
fn archive_names<R: Read + Seek>(archive: &zip::ZipArchive<R>) -> Vec<String> {
    archive.file_names().filter_map(Result::ok).map(|n| n.replace('\\', "/")).collect()
}

/// Read the entry whose normalised name is `path`, capped at `MAX_FILE_BYTES`.
fn read_entry<R: Read + Seek>(archive: &mut zip::ZipArchive<R>, path: &str) -> Result<Vec<u8>, MapError> {
    let name_matches = |i: usize| {
        let name = archive.name_for_index(i).and_then(Result::ok);
        name.is_some_and(|n| n.replace('\\', "/") == path)
    };
    let index = (0..archive.len())
        .find(|&i| name_matches(i))
        .ok_or_else(|| MapError::MissingFile(path.to_string()))?;
    let file = archive.by_index(index).map_err(zip_err)?;
    if file.size() > MAX_FILE_BYTES {
        return Err(MapError::Zip(format!("{path} is too large ({} bytes)", file.size())));
    }
    let mut out = Vec::with_capacity(file.size() as usize);
    file.take(MAX_FILE_BYTES).read_to_end(&mut out).map_err(|e| MapError::Zip(e.to_string()))?;
    Ok(out)
}

/// An unzipped map folder on the local filesystem.
pub struct DirSource {
    root: PathBuf,
}

impl DirSource {
    /// Map folder at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
}

impl MapSource for DirSource {
    /// Files in the folder and its direct subfolders, `/`-separated.
    fn file_names(&self) -> Vec<String> {
        // One level of subfolders is enough for every real-world layout.
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.root) else { return out };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            match e.file_type() {
                Ok(t) if t.is_dir() => {
                    if let Ok(sub) = std::fs::read_dir(e.path()) {
                        out.extend(sub.flatten().map(|s| format!("{name}/{}", s.file_name().to_string_lossy())));
                    }
                }
                Ok(_) => out.push(name),
                Err(_) => {}
            }
        }
        out
    }

    /// Read a file under the root; `..` is refused.
    fn read_exact(&self, path: &str) -> Result<Vec<u8>, MapError> {
        if path.split('/').any(|part| part == "..") {
            return Err(MapError::MissingFile(path.to_string()));
        }
        std::fs::read(self.root.join(path)).map_err(|_| MapError::MissingFile(path.to_string()))
    }
}

/// How to open a map. Decided on the main thread (where Godot paths can be resolved and `res://`
/// read), opened on any thread.
pub enum SourceSpec {
    /// A zip already read into memory (`res://` maps inside the app package).
    Bytes(Vec<u8>),
    ZipFile(PathBuf),
    Dir(PathBuf),
}

impl SourceSpec {
    /// Open the source this spec describes.
    pub fn open(self) -> Result<Box<dyn MapSource>, MapError> {
        Ok(match self {
            Self::Bytes(bytes) => Box::new(ZipSource::new(bytes)?),
            Self::ZipFile(path) => Box::new(ZipFileSource::open(path)?),
            Self::Dir(path) => Box::new(DirSource::new(path)),
        })
    }
}

/// Resolves map-relative file names against the folder holding Info.dat, ignoring case.
pub struct MapFiles {
    source: Box<dyn MapSource>,
    names: Vec<String>,
    /// Folder prefix (with trailing `/`) of Info.dat, or empty.
    root: String,
}

impl MapFiles {
    /// Find Info.dat (the shallowest one) and treat its folder as the map root.
    pub fn new(source: Box<dyn MapSource>) -> Result<Self, MapError> {
        let names = source.file_names();
        let info = names
            .iter()
            .filter(|n| n.rsplit('/').next().is_some_and(|base| base.eq_ignore_ascii_case("info.dat")))
            .min_by_key(|n| n.matches('/').count())
            .ok_or_else(|| MapError::MissingFile("Info.dat".into()))?;
        let root = info.rfind('/').map(|i| info[..=i].to_string()).unwrap_or_default();
        Ok(Self { source, names, root })
    }

    /// Full path of `name` (relative to the map folder), matched case-insensitively.
    pub fn resolve(&self, name: &str) -> Option<&str> {
        let wanted = format!("{}{}", self.root, name.replace('\\', "/"));
        self.names
            .iter()
            .find(|n| **n == wanted)
            .or_else(|| self.names.iter().find(|n| n.eq_ignore_ascii_case(&wanted)))
            .map(String::as_str)
    }

    /// Read a map-relative file.
    pub fn read(&self, name: &str) -> Result<Vec<u8>, MapError> {
        let path = self.resolve(name).ok_or_else(|| MapError::MissingFile(name.to_string()))?;
        self.source.read_exact(path)
    }

    /// Whether a map-relative file exists.
    pub fn exists(&self, name: &str) -> bool {
        self.resolve(name).is_some()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::Write;

    /// In-memory source for tests.
    pub struct MemSource(pub HashMap<String, Vec<u8>>);

    impl MapSource for MemSource {
        /// Keys of the map.
        fn file_names(&self) -> Vec<String> {
            self.0.keys().cloned().collect()
        }
        /// Bytes stored under `path`.
        fn read_exact(&self, path: &str) -> Result<Vec<u8>, MapError> {
            self.0.get(path).cloned().ok_or_else(|| MapError::MissingFile(path.into()))
        }
    }

    /// Build a zip in memory from (name, bytes) pairs.
    pub fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn zip_with_subfolder_and_odd_case() {
        let bytes = make_zip(&[
            ("My Map/info.dat", b"{}"),
            ("My Map/Song.EGG", b"audio"),
            ("My Map/extras/Info.dat", b"nested"),
            ("readme.txt", b"hi"),
        ]);
        let files = MapFiles::new(Box::new(ZipSource::new(bytes).unwrap())).unwrap();
        assert_eq!(files.read("Info.dat").unwrap(), b"{}");
        assert_eq!(files.read("song.egg").unwrap(), b"audio");
        assert!(files.exists("extras/Info.dat"));
        assert!(matches!(files.read("cover.jpg"), Err(MapError::MissingFile(_))));
    }

    #[test]
    fn zip_without_info() {
        let bytes = make_zip(&[("song.egg", b"x")]);
        assert!(MapFiles::new(Box::new(ZipSource::new(bytes).unwrap())).is_err());
        assert!(ZipSource::new(b"definitely not a zip".to_vec()).is_err());
    }

    #[test]
    fn zip_file_source_reads_from_disk() {
        let path = std::env::temp_dir().join(format!("jello_zip_file_{}.zip", std::process::id()));
        std::fs::write(&path, make_zip(&[("Map/Info.dat", b"{}"), ("Map/song.egg", b"ogg")])).unwrap();
        let files = MapFiles::new(Box::new(ZipFileSource::open(&path).unwrap())).unwrap();
        assert_eq!(files.read("SONG.egg").unwrap(), b"ogg");
        assert!(ZipFileSource::open(path.with_extension("missing")).is_err());
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn dir_source() {
        let dir = std::env::temp_dir().join(format!("jello_dir_source_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        std::fs::write(dir.join("inner/Info.dat"), b"{}").unwrap();
        std::fs::write(dir.join("inner/song.egg"), b"ogg").unwrap();
        let files = MapFiles::new(Box::new(DirSource::new(&dir))).unwrap();
        assert_eq!(files.read("Song.egg").unwrap(), b"ogg");
        assert!(files.read("../../etc/passwd").is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
