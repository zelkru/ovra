//! Scan cache and blocklist, both persisted as JSON.

use crate::descriptor::PluginDescriptor;
use crate::error::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Cheap identity of a plugin file: size and modification time.
///
/// For a VST3 bundle the stat is taken from the main binary, so rebuilding the
/// plugin invalidates cache and blocklist entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    /// Size in bytes.
    pub size: u64,
    /// Modification time, whole seconds since the Unix epoch.
    pub mtime_secs: u64,
    /// Sub second part of the modification time.
    pub mtime_nanos: u32,
}

impl Fingerprint {
    /// Fingerprint of `path` (file or bundle).
    pub fn of(path: &Path) -> Result<Self> {
        let target = crate::scan::module_binary(path).unwrap_or_else(|| path.to_path_buf());
        let meta = std::fs::metadata(target)?;
        let since = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            .unwrap_or_default();
        Ok(Self {
            size: meta.len(),
            mtime_secs: since.as_secs(),
            mtime_nanos: since.subsec_nanos(),
        })
    }
}

fn read_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

const CACHE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheEntry {
    fingerprint: Fingerprint,
    descriptors: Vec<PluginDescriptor>,
}

/// Descriptor cache keyed by plugin path and validated by [`Fingerprint`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanCache {
    version: u32,
    entries: BTreeMap<String, CacheEntry>,
}

impl Default for ScanCache {
    fn default() -> Self {
        Self {
            version: CACHE_VERSION,
            entries: BTreeMap::new(),
        }
    }
}

impl ScanCache {
    /// Load the cache; a missing, corrupt, or outdated file yields an empty cache.
    pub fn load(path: &Path) -> Self {
        let cache: Self = read_json(path);
        if cache.version == CACHE_VERSION {
            cache
        } else {
            Self::default()
        }
    }

    /// Persist the cache atomically.
    pub fn save(&self, path: &Path) -> Result<()> {
        write_json(path, self)
    }

    /// Cached descriptors for `path` if the fingerprint still matches.
    pub fn get(&self, path: &Path, fp: &Fingerprint) -> Option<&[PluginDescriptor]> {
        self.entries
            .get(&key(path))
            .filter(|e| &e.fingerprint == fp)
            .map(|e| e.descriptors.as_slice())
    }

    /// Store descriptors for `path`.
    pub fn insert(&mut self, path: &Path, fp: Fingerprint, descriptors: Vec<PluginDescriptor>) {
        self.entries.insert(
            key(path),
            CacheEntry {
                fingerprint: fp,
                descriptors,
            },
        );
    }

    /// Drop entries whose file no longer exists.
    pub fn prune_missing(&mut self) {
        self.entries.retain(|k, _| Path::new(k).exists());
    }

    /// Number of cached plugin files.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no file is cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// A blocklisted plugin file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockEntry {
    /// Plugin file or bundle.
    pub path: PathBuf,
    /// Fingerprint at the time of failure; a changed file is retried.
    pub fingerprint: Fingerprint,
    /// Why the plugin was blocked.
    pub reason: String,
}

/// Plugins that crashed, hung, or failed to load during a scan.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Blocklist {
    entries: BTreeMap<String, BlockEntry>,
}

impl Blocklist {
    /// Load the blocklist; a missing or corrupt file yields an empty list.
    pub fn load(path: &Path) -> Self {
        read_json(path)
    }

    /// Persist the blocklist atomically.
    pub fn save(&self, path: &Path) -> Result<()> {
        write_json(path, self)
    }

    /// True when `path` is blocked and has not changed since.
    pub fn is_blocked(&self, path: &Path, fp: &Fingerprint) -> bool {
        self.entries
            .get(&key(path))
            .is_some_and(|e| &e.fingerprint == fp)
    }

    /// Reason recorded for `path`, if any.
    pub fn reason(&self, path: &Path) -> Option<&str> {
        self.entries.get(&key(path)).map(|e| e.reason.as_str())
    }

    /// Add or replace an entry.
    pub fn block(&mut self, path: &Path, fingerprint: Fingerprint, reason: impl Into<String>) {
        self.entries.insert(
            key(path),
            BlockEntry {
                path: path.to_path_buf(),
                fingerprint,
                reason: reason.into(),
            },
        );
    }

    /// Remove one entry. Returns true if it existed.
    pub fn unblock(&mut self, path: &Path) -> bool {
        self.entries.remove(&key(path)).is_some()
    }

    /// Remove every entry.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// All entries.
    pub fn entries(&self) -> impl Iterator<Item = &BlockEntry> {
        self.entries.values()
    }
}

fn key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptor::PluginFormat;

    fn desc(path: &Path) -> PluginDescriptor {
        PluginDescriptor {
            format: PluginFormat::Clap,
            id: "x.y".into(),
            name: "Y".into(),
            vendor: "V".into(),
            version: String::new(),
            path: path.to_path_buf(),
            categories: vec![],
            is_effect: true,
            is_instrument: false,
        }
    }

    #[test]
    fn cache_roundtrip_and_invalidation() {
        let tmp = tempfile::tempdir().unwrap();
        let plugin = tmp.path().join("a.clap");
        std::fs::write(&plugin, b"one").unwrap();
        let fp = Fingerprint::of(&plugin).unwrap();

        let mut cache = ScanCache::default();
        cache.insert(&plugin, fp, vec![desc(&plugin)]);
        let file = tmp.path().join("cache.json");
        cache.save(&file).unwrap();

        let loaded = ScanCache::load(&file);
        assert_eq!(loaded.get(&plugin, &fp).unwrap().len(), 1);

        std::fs::write(&plugin, b"changed size").unwrap();
        let fp2 = Fingerprint::of(&plugin).unwrap();
        assert!(loaded.get(&plugin, &fp2).is_none());
    }

    #[test]
    fn corrupt_files_yield_empty_state() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("c.json");
        std::fs::write(&f, b"{{{{").unwrap();
        assert!(ScanCache::load(&f).is_empty());
        assert_eq!(Blocklist::load(&f).entries().count(), 0);
    }

    #[test]
    fn blocklist_semantics() {
        let tmp = tempfile::tempdir().unwrap();
        let plugin = tmp.path().join("bad.clap");
        std::fs::write(&plugin, b"1").unwrap();
        let fp = Fingerprint::of(&plugin).unwrap();
        let mut bl = Blocklist::default();
        bl.block(&plugin, fp, "crash");
        assert!(bl.is_blocked(&plugin, &fp));
        assert_eq!(bl.reason(&plugin), Some("crash"));

        let file = tmp.path().join("bl.json");
        bl.save(&file).unwrap();
        let mut bl = Blocklist::load(&file);
        assert!(bl.is_blocked(&plugin, &fp));

        let changed = Fingerprint {
            size: fp.size + 1,
            ..fp
        };
        assert!(!bl.is_blocked(&plugin, &changed));
        assert!(bl.unblock(&plugin));
        assert!(!bl.is_blocked(&plugin, &fp));
        bl.block(&plugin, fp, "x");
        bl.clear();
        assert_eq!(bl.entries().count(), 0);
    }
}
