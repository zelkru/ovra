//! Direct-by-path description of plugin files: "pick the file, done".

use crate::descriptor::{PluginDescriptor, PluginFormat};
use crate::error::{PluginError, Result};
use crate::scan::{read_moduleinfo, scan_out_of_process_with, OopOptions};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Resolve what the user picked to the canonical plugin path and its format.
///
/// Accepts a `.clap` file, a folder named `X.clap` that holds `X.clap`, a
/// `.vst3` bundle folder, or the binary inside a bundle
/// (`X.vst3/Contents/<arch>/X.vst3`), which maps back to the bundle. A VST2
/// `.dll` yields an explanatory error.
pub fn resolve_plugin_path(path: &Path) -> Result<(PluginFormat, PathBuf)> {
    if !path.exists() {
        return Err(PluginError::load(path, "no such file or folder"));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("clap") => {
            if path.is_dir() && !cfg!(target_os = "macos") {
                let inner = path.join(path.file_name().unwrap_or_default());
                if inner.is_file() {
                    return Ok((PluginFormat::Clap, inner));
                }
                return Err(PluginError::load(path, "folder contains no .clap file"));
            }
            Ok((PluginFormat::Clap, path.to_path_buf()))
        }
        Some("vst3") => {
            // Binary inside a bundle: <bundle>.vst3/Contents/<arch>/<name>.vst3
            if path.is_file() {
                let bundle = path
                    .parent()
                    .and_then(Path::parent)
                    .and_then(Path::parent)
                    .filter(|b| {
                        b.extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("vst3"))
                            && path
                                .parent()
                                .and_then(Path::parent)
                                .and_then(Path::file_name)
                                .is_some_and(|n| n == "Contents")
                    });
                if let Some(b) = bundle {
                    return Ok((PluginFormat::Vst3, b.to_path_buf()));
                }
            }
            Ok((PluginFormat::Vst3, path.to_path_buf()))
        }
        Some("dll") | Some("so") | Some("dylib") | Some("vst") => {
            Err(PluginError::Unsupported(format!(
                "{} looks like a VST2 plugin or a plain library; VST2 is not supported. \
                 Pick the .clap or .vst3 file shipped next to it.",
                path.display()
            )))
        }
        _ => Err(PluginError::Unsupported(format!(
            "{} is not a .clap or .vst3 plugin",
            path.display()
        ))),
    }
}

/// List the plugins in a file the user picked, loading it in this process.
///
/// VST3 bundles with `moduleinfo.json` are answered without loading. Loading
/// runs plugin code; use [`describe_file_isolated`] when a hang or crash must
/// not take the caller down.
pub fn describe_file(path: &Path) -> Result<Vec<PluginDescriptor>> {
    let (format, resolved) = resolve_plugin_path(path)?;
    match format {
        PluginFormat::Clap => crate::clap::scan_file(&resolved),
        PluginFormat::Vst3 => {
            if let Ok(Some(d)) = read_moduleinfo(&resolved) {
                if !d.is_empty() {
                    return Ok(d);
                }
            }
            crate::vst3::scan_file(&resolved)
        }
    }
}

/// Like [`describe_file`] but runs the `ovra-scan` helper with a timeout.
pub fn describe_file_isolated(path: &Path, options: &OopOptions) -> Result<Vec<PluginDescriptor>> {
    let (format, resolved) = resolve_plugin_path(path)?;
    if format == PluginFormat::Vst3 {
        if let Ok(Some(d)) = read_moduleinfo(&resolved) {
            if !d.is_empty() {
                return Ok(d);
            }
        }
    }
    scan_out_of_process_with(&resolved, options)
}

/// Convenience with the default 5 second timeout and helper lookup.
pub fn describe_file_default(path: &Path) -> Result<Vec<PluginDescriptor>> {
    describe_file_isolated(
        path,
        &OopOptions {
            exe: None,
            timeout: Duration::from_secs(5),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vst2_dll_is_rejected_clearly() {
        let tmp = tempfile::tempdir().unwrap();
        let dll = tmp.path().join("Reverb.dll");
        std::fs::write(&dll, b"x").unwrap();
        let err = resolve_plugin_path(&dll).unwrap_err().to_string();
        assert!(
            err.contains("VST2") && err.contains(".clap or .vst3"),
            "{err}"
        );
    }

    #[test]
    fn resolves_clap_folder_and_vst3_inner_binary() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("R.clap");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("R.clap"), b"x").unwrap();
        let (f, p) = resolve_plugin_path(&folder).unwrap();
        assert_eq!((f, p), (PluginFormat::Clap, folder.join("R.clap")));

        let bundle = tmp.path().join("R.vst3");
        let inner_dir = bundle.join("Contents").join("x86_64-win");
        std::fs::create_dir_all(&inner_dir).unwrap();
        let inner = inner_dir.join("R.vst3");
        std::fs::write(&inner, b"x").unwrap();
        assert_eq!(
            resolve_plugin_path(&inner).unwrap(),
            (PluginFormat::Vst3, bundle.clone())
        );
        assert_eq!(
            resolve_plugin_path(&bundle).unwrap(),
            (PluginFormat::Vst3, bundle)
        );
    }

    #[test]
    fn missing_and_unknown_files() {
        assert!(resolve_plugin_path(Path::new("/nope/x.clap")).is_err());
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a.txt");
        std::fs::write(&f, b"x").unwrap();
        assert!(matches!(
            resolve_plugin_path(&f),
            Err(PluginError::Unsupported(_))
        ));
    }
}
