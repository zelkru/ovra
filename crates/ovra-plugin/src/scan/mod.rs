//! Plugin discovery: search paths, `moduleinfo.json`, cache, blocklist, and
//! out-of-process scanning.

mod describe;
mod moduleinfo;
mod oop;
mod paths;
mod store;

pub use describe::{
    describe_file, describe_file_default, describe_file_isolated, resolve_plugin_path,
};
pub use moduleinfo::{parse_moduleinfo, read_moduleinfo};
pub use oop::{
    default_scanner_exe, scan_out_of_process, scan_out_of_process_with, OopOptions, ScanMessage,
    DEFAULT_SCAN_TIMEOUT, RESULT_PREFIX,
};
pub use paths::{discover, search_paths, search_paths_with, Os};
pub use store::{BlockEntry, Blocklist, Fingerprint, ScanCache};

use crate::descriptor::{PluginDescriptor, PluginFormat};
use crate::error::{PluginError, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Main binary of a plugin: the file itself, or the library inside a VST3 bundle.
///
/// Returns `None` when a bundle has no recognizable binary.
pub(crate) fn module_binary(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    match PluginFormat::from_path(path)? {
        PluginFormat::Vst3 => vst3_bundle_binary(path),
        PluginFormat::Clap => clap_bundle_binary(path),
    }
}

fn clap_bundle_binary(bundle: &Path) -> Option<PathBuf> {
    // macOS style bundle: Contents/MacOS/<name>.
    let macos = bundle.join("Contents").join("MacOS");
    first_file(&macos)
}

fn first_file(dir: &Path) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    files.into_iter().next()
}

fn vst3_bundle_binary(bundle: &Path) -> Option<PathBuf> {
    let stem = bundle.file_stem()?.to_string_lossy().into_owned();
    let contents = bundle.join("Contents");
    let (arch_dirs, ext): (&[&str], &str) = if cfg!(windows) {
        if cfg!(target_arch = "aarch64") {
            (&["arm64ec-win", "arm64-win", "x86_64-win"], "vst3")
        } else {
            (&["x86_64-win"], "vst3")
        }
    } else if cfg!(target_arch = "aarch64") {
        (&["aarch64-linux"], "so")
    } else if cfg!(target_arch = "x86") {
        (&["i386-linux"], "so")
    } else {
        (&["x86_64-linux"], "so")
    };
    for arch in arch_dirs {
        let dir = contents.join(arch);
        let exact = dir.join(format!("{stem}.{ext}"));
        if exact.is_file() {
            return Some(exact);
        }
        // Binary name differs from the bundle name.
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut candidates: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
                })
                .collect();
            candidates.sort();
            if let Some(first) = candidates.into_iter().next() {
                return Some(first);
            }
        }
    }
    None
}

/// Outcome of a full scan.
#[derive(Debug, Default, Clone)]
pub struct ScanReport {
    /// Every plugin class found, effects and instruments.
    pub descriptors: Vec<PluginDescriptor>,
    /// Files skipped because they are blocklisted, with the recorded reason.
    pub blocked: Vec<(PathBuf, String)>,
    /// Files that failed in this run (now blocklisted), with the error.
    pub failed: Vec<(PathBuf, String)>,
    /// Files answered by the cache.
    pub from_cache: usize,
    /// Files answered by reading `moduleinfo.json`.
    pub from_moduleinfo: usize,
    /// Files scanned in a helper process.
    pub scanned: usize,
}

/// Configuration for [`Scanner`].
#[derive(Debug, Clone)]
pub struct ScannerOptions {
    /// Search roots per format; `None` uses [`search_paths`].
    pub roots: Option<Vec<PathBuf>>,
    /// Helper executable and per-plugin timeout.
    pub oop: OopOptions,
    /// Read VST3 `moduleinfo.json` instead of loading the binary when possible.
    pub use_moduleinfo: bool,
}

impl Default for ScannerOptions {
    fn default() -> Self {
        Self {
            roots: None,
            oop: OopOptions::default(),
            use_moduleinfo: true,
        }
    }
}

/// Orchestrates discovery, cache, blocklist, and out-of-process scanning.
///
/// Call [`Scanner::save`] to persist the cache and blocklist.
#[derive(Debug)]
pub struct Scanner {
    /// Descriptor cache.
    pub cache: ScanCache,
    /// Failed plugins.
    pub blocklist: Blocklist,
    /// Behaviour.
    pub options: ScannerOptions,
    cache_path: Option<PathBuf>,
    blocklist_path: Option<PathBuf>,
}

impl Scanner {
    /// Scanner with empty state that is not persisted.
    pub fn in_memory(options: ScannerOptions) -> Self {
        Self {
            cache: ScanCache::default(),
            blocklist: Blocklist::default(),
            options,
            cache_path: None,
            blocklist_path: None,
        }
    }

    /// Scanner that keeps `plugin-cache.json` and `plugin-blocklist.json` in `dir`.
    pub fn open(dir: &Path, options: ScannerOptions) -> Self {
        let cache_path = dir.join("plugin-cache.json");
        let blocklist_path = dir.join("plugin-blocklist.json");
        Self {
            cache: ScanCache::load(&cache_path),
            blocklist: Blocklist::load(&blocklist_path),
            options,
            cache_path: Some(cache_path),
            blocklist_path: Some(blocklist_path),
        }
    }

    /// Write cache and blocklist if this scanner is persistent.
    pub fn save(&self) -> Result<()> {
        if let Some(p) = &self.cache_path {
            self.cache.save(p)?;
        }
        if let Some(p) = &self.blocklist_path {
            self.blocklist.save(p)?;
        }
        Ok(())
    }

    /// Discover and scan every plugin of the given formats.
    pub fn scan(&mut self, formats: &[PluginFormat]) -> ScanReport {
        let mut report = ScanReport::default();
        for &format in formats {
            let roots = self
                .options
                .roots
                .clone()
                .unwrap_or_else(|| search_paths(format));
            for path in discover(format, &roots) {
                self.scan_into(&path, &mut report);
            }
        }
        self.cache.prune_missing();
        report
            .descriptors
            .sort_by(|a, b| (a.format, &a.name, &a.id).cmp(&(b.format, &b.name, &b.id)));
        report
    }

    fn scan_into(&mut self, path: &Path, report: &mut ScanReport) {
        let Ok(fp) = Fingerprint::of(path) else {
            return;
        };
        if self.blocklist.is_blocked(path, &fp) {
            let reason = self.blocklist.reason(path).unwrap_or_default().to_owned();
            report.blocked.push((path.to_path_buf(), reason));
            return;
        }
        if let Some(cached) = self.cache.get(path, &fp) {
            report.from_cache += 1;
            report.descriptors.extend_from_slice(cached);
            return;
        }
        let result = self.scan_uncached(path, report);
        match result {
            Ok(descriptors) => {
                self.cache.insert(path, fp, descriptors.clone());
                report.descriptors.extend(descriptors);
            }
            Err(e) => {
                self.blocklist.block(path, fp, e.to_string());
                report.failed.push((path.to_path_buf(), e.to_string()));
            }
        }
    }

    fn scan_uncached(&self, path: &Path, report: &mut ScanReport) -> Result<Vec<PluginDescriptor>> {
        if self.options.use_moduleinfo && PluginFormat::from_path(path) == Some(PluginFormat::Vst3)
        {
            if let Ok(Some(d)) = read_moduleinfo(path) {
                report.from_moduleinfo += 1;
                return Ok(d);
            }
        }
        report.scanned += 1;
        scan_out_of_process_with(path, &self.options.oop)
    }

    /// Scan a single file now, ignoring blocklist and cache.
    pub fn scan_one(&self, path: &Path, timeout: Duration) -> Result<Vec<PluginDescriptor>> {
        if !path.exists() {
            return Err(PluginError::load(path, "no such file"));
        }
        let mut oop = self.options.oop.clone();
        oop.timeout = timeout;
        scan_out_of_process_with(path, &oop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanner_uses_moduleinfo_and_cache_without_loading() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = tmp.path().join("plugins").join("Rev.vst3");
        std::fs::create_dir_all(bundle.join("Contents/Resources")).unwrap();
        std::fs::create_dir_all(bundle.join("Contents/x86_64-win")).unwrap();
        std::fs::create_dir_all(bundle.join("Contents/x86_64-linux")).unwrap();
        std::fs::write(bundle.join("Contents/x86_64-win/Rev.vst3"), b"MZ").unwrap();
        std::fs::write(bundle.join("Contents/x86_64-linux/Rev.so"), b"ELF").unwrap();
        std::fs::write(
            bundle.join("Contents/Resources/moduleinfo.json"),
            r#"{"Name":"Rev","Factory Info":{"Vendor":"Acme"},"Classes":[
            {"CID":"aa","Category":"Audio Module Class","Name":"Rev","Sub Categories":["Fx"]}]}"#,
        )
        .unwrap();

        let opts = ScannerOptions {
            roots: Some(vec![tmp.path().join("plugins")]),
            oop: OopOptions {
                exe: Some(tmp.path().join("does-not-exist")),
                timeout: Duration::from_secs(1),
            },
            use_moduleinfo: true,
        };
        let state = tmp.path().join("state");
        let mut scanner = Scanner::open(&state, opts.clone());
        let r = scanner.scan(&[PluginFormat::Vst3]);
        assert_eq!(r.descriptors.len(), 1);
        assert_eq!(r.from_moduleinfo, 1);
        assert_eq!(r.scanned, 0);
        scanner.save().unwrap();

        let mut again = Scanner::open(&state, opts);
        let r = again.scan(&[PluginFormat::Vst3]);
        assert_eq!(r.from_cache, 1);
        assert_eq!(r.descriptors[0].vendor, "Acme");
    }

    #[test]
    fn failing_helper_blocklists_the_plugin() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("bad.clap");
        std::fs::write(&file, b"not a library").unwrap();
        let mut scanner = Scanner::in_memory(ScannerOptions {
            roots: Some(vec![tmp.path().to_path_buf()]),
            oop: OopOptions {
                exe: Some(tmp.path().join("missing-helper")),
                timeout: Duration::from_secs(1),
            },
            use_moduleinfo: true,
        });
        let r = scanner.scan(&[PluginFormat::Clap]);
        assert_eq!(r.failed.len(), 1);
        let r2 = scanner.scan(&[PluginFormat::Clap]);
        assert_eq!(r2.blocked.len(), 1);
        assert!(r2.failed.is_empty());
    }
}
