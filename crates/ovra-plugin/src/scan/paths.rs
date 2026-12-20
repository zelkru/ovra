//! Standard plugin search locations and recursive file discovery.

use crate::descriptor::PluginFormat;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Operating system family used to pick the search locations.
///
/// Any Unix that is not Windows uses the Linux layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// Windows.
    Windows,
    /// Linux and other Unix systems.
    Linux,
}

impl Os {
    /// The operating system this binary was compiled for.
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// Maximum directory depth explored below a search root.
const MAX_DEPTH: usize = 8;

/// Search locations for `format` on the current machine, existing or not.
pub fn search_paths(format: PluginFormat) -> Vec<PathBuf> {
    search_paths_with(format, Os::current(), &|k| std::env::var_os(k))
}

/// Search locations for `format` on `os`, resolving variables through `env`.
///
/// Pure with respect to the machine, which makes it testable for either OS.
pub fn search_paths_with(
    format: PluginFormat,
    os: Os,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Vec<PathBuf> {
    let var = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut out: Vec<PathBuf> = Vec::new();
    let name = match format {
        PluginFormat::Vst3 => "VST3",
        PluginFormat::Clap => "CLAP",
    };
    match os {
        Os::Windows => {
            if let Some(local) = var("LOCALAPPDATA") {
                out.push(local.join("Programs").join("Common").join(name));
            }
            let common = var("COMMONPROGRAMFILES")
                .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Common Files"));
            out.push(common.join(name));
        }
        Os::Linux => {
            let lower = name.to_ascii_lowercase();
            if let Some(home) = var("HOME") {
                out.push(home.join(format!(".{lower}")));
            }
            match format {
                PluginFormat::Vst3 => {
                    for p in [
                        "/usr/lib/vst3",
                        "/usr/lib64/vst3",
                        "/usr/local/lib/vst3",
                        "/usr/local/lib64/vst3",
                    ] {
                        out.push(PathBuf::from(p));
                    }
                }
                PluginFormat::Clap => {
                    for p in ["/usr/lib/clap", "/usr/lib64/clap", "/usr/local/lib/clap"] {
                        out.push(PathBuf::from(p));
                    }
                }
            }
        }
    }
    let mut extra_vars = vec!["OVRA_PLUGIN_PATH"];
    if format == PluginFormat::Clap {
        extra_vars.push("CLAP_PATH");
    }
    for name in extra_vars {
        if let Some(list) = env(name) {
            out.extend(std::env::split_paths(&list).filter(|p| !p.as_os_str().is_empty()));
        }
    }
    let mut seen = BTreeSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

/// True when `path` looks like a plugin of `format` (file or bundle directory).
fn is_plugin_path(path: &Path, format: PluginFormat) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(format.extension()))
}

/// Recursively find every plugin file or bundle of `format` below `roots`.
///
/// Bundles (`Foo.vst3/`) are returned as a unit and never descended into.
/// Symbolic links are followed, bounded by a depth limit. The result is sorted
/// and free of duplicates. Missing roots are ignored.
pub fn discover(format: PluginFormat, roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = BTreeSet::new();
    for root in roots {
        walk(root, format, 0, &mut found);
    }
    found.into_iter().collect()
}

fn walk(dir: &Path, format: PluginFormat, depth: usize, found: &mut BTreeSet<PathBuf>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // `metadata` follows symlinks, which is what we want.
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        // Some installers create a folder named `X.clap` holding the real `X.clap` file;
        // only macOS uses directories as CLAP bundles.
        let clap_dir_container =
            format == PluginFormat::Clap && meta.is_dir() && !cfg!(target_os = "macos");
        if is_plugin_path(&path, format) && !clap_dir_container {
            found.insert(path);
        } else if meta.is_dir() {
            walk(&path, format, depth + 1, found);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| {
            map.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| OsString::from(v))
        }
    }

    #[test]
    fn windows_vst3_paths() {
        let env = env_of(&[
            ("LOCALAPPDATA", r"C:\Users\x\AppData\Local"),
            ("COMMONPROGRAMFILES", r"C:\Program Files\Common Files"),
        ]);
        let p = search_paths_with(PluginFormat::Vst3, Os::Windows, &env);
        assert_eq!(p.len(), 2);
        assert!(p[0].ends_with(Path::new("Programs").join("Common").join("VST3")));
        assert!(p[1].ends_with("VST3"));
    }

    #[test]
    fn windows_clap_includes_clap_path() {
        let joined = std::env::join_paths(["/plug/a", "/plug/b"]).unwrap();
        let joined = joined.to_str().unwrap().to_string();
        let env = env_of(&[
            ("LOCALAPPDATA", "L"),
            ("COMMONPROGRAMFILES", "C"),
            ("CLAP_PATH", &joined),
        ]);
        let p = search_paths_with(PluginFormat::Clap, Os::Windows, &env);
        assert!(p.contains(&PathBuf::from("/plug/a")));
        assert!(p.contains(&PathBuf::from("/plug/b")));
        assert!(p.iter().any(|x| x.ends_with("CLAP")));
    }

    #[test]
    fn linux_vst3_paths() {
        let env = env_of(&[("HOME", "/home/u")]);
        let p = search_paths_with(PluginFormat::Vst3, Os::Linux, &env);
        assert_eq!(p[0], PathBuf::from("/home/u/.vst3"));
        assert!(p.contains(&PathBuf::from("/usr/lib/vst3")));
        assert!(p.contains(&PathBuf::from("/usr/local/lib/vst3")));
        assert!(p.contains(&PathBuf::from("/usr/lib64/vst3")));
    }

    #[test]
    fn linux_clap_paths() {
        let env = env_of(&[("HOME", "/home/u")]);
        let p = search_paths_with(PluginFormat::Clap, Os::Linux, &env);
        assert_eq!(p[0], PathBuf::from("/home/u/.clap"));
        assert!(p.contains(&PathBuf::from("/usr/lib/clap")));
    }

    #[test]
    fn discovery_finds_bundles_and_files_without_descending() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let bundle = root.join("Vendor").join("Rev.vst3");
        std::fs::create_dir_all(bundle.join("Contents").join("x86_64-win")).unwrap();
        // A nested bundle-like entry inside a bundle must not be reported.
        std::fs::create_dir_all(bundle.join("Contents").join("Inner.vst3")).unwrap();
        std::fs::write(root.join("Single.vst3"), b"x").unwrap();
        std::fs::write(root.join("Other.clap"), b"x").unwrap();
        std::fs::write(root.join("notes.txt"), b"x").unwrap();

        let vst3 = discover(
            PluginFormat::Vst3,
            &[root.to_path_buf(), root.join("missing")],
        );
        assert_eq!(vst3.len(), 2, "{vst3:?}");
        assert!(vst3.contains(&bundle));
        assert!(vst3.contains(&root.join("Single.vst3")));
        let clap = discover(PluginFormat::Clap, &[root.to_path_buf()]);
        assert_eq!(clap, vec![root.join("Other.clap")]);
    }
}

#[cfg(test)]
mod extra_path_tests {
    use super::*;

    #[test]
    fn ovra_plugin_path_applies_to_both_formats() {
        let joined = std::env::join_paths(["/x/one", "/x/two"]).unwrap();
        let joined = joined.to_str().unwrap().to_owned();
        let env = move |k: &str| (k == "OVRA_PLUGIN_PATH").then(|| OsString::from(&joined));
        for fmt in [PluginFormat::Vst3, PluginFormat::Clap] {
            let p = search_paths_with(fmt, Os::Linux, &env);
            assert!(p.contains(&PathBuf::from("/x/one")), "{fmt:?}");
            assert!(p.contains(&PathBuf::from("/x/two")), "{fmt:?}");
        }
    }
}
