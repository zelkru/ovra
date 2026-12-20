//! Insert helpers: building slots from plugin files and scanning the
//! standard plugin folders.

use std::path::{Path, PathBuf};

use ovra_scene::{InsertProcessor, PluginFormat};

/// Plugin format from a file extension.
pub fn format_for(path: &Path) -> Option<PluginFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "clap" => Some(PluginFormat::Clap),
        "vst3" => Some(PluginFormat::Vst3),
        _ => None,
    }
}

/// Builds a plugin processor from a picked file. Until the host reports the
/// real plugin id, the file stem serves as id and name.
pub fn plugin_from_path(path: &Path) -> Option<InsertProcessor> {
    let format = format_for(path)?;
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    Some(InsertProcessor::Plugin {
        format,
        id: stem.clone(),
        name: stem,
        path: path.to_string_lossy().into_owned(),
        state: None,
    })
}

/// Built-in processors with their default parameters.
pub fn builtin(kind: &str) -> Option<InsertProcessor> {
    toml::from_str::<InsertProcessor>(&format!("type = \"{kind}\"")).ok()
}

/// Display name of an insert.
pub fn processor_name(p: &InsertProcessor) -> String {
    match p {
        InsertProcessor::Plugin { name, .. } => name.clone(),
        InsertProcessor::DeEsser { .. } => "De-esser".into(),
        InsertProcessor::Limiter { .. } => "Limiter".into(),
    }
}

/// Short format tag shown beside the name.
pub fn processor_tag(p: &InsertProcessor) -> &'static str {
    match p {
        InsertProcessor::Plugin {
            format: PluginFormat::Clap,
            ..
        } => "CLAP",
        InsertProcessor::Plugin {
            format: PluginFormat::Vst3,
            ..
        } => "VST3",
        _ => "Built-in",
    }
}

fn search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(windows)]
    {
        for var in ["CommonProgramFiles", "ProgramFiles"] {
            if let Some(base) = std::env::var_os(var) {
                let base = PathBuf::from(base);
                roots.push(base.join("VST3"));
                roots.push(base.join("CLAP"));
                roots.push(base.join("Common Files").join("VST3"));
                roots.push(base.join("Common Files").join("CLAP"));
            }
        }
        if let Some(local) = dirs::data_local_dir() {
            roots.push(local.join("Programs").join("Common").join("VST3"));
            roots.push(local.join("Programs").join("Common").join("CLAP"));
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = dirs::home_dir() {
            roots.push(home.join(".vst3"));
            roots.push(home.join(".clap"));
        }
        for p in [
            "/usr/lib/vst3",
            "/usr/local/lib/vst3",
            "/usr/lib/clap",
            "/usr/local/lib/clap",
        ] {
            roots.push(PathBuf::from(p));
        }
    }
    roots.sort();
    roots.dedup();
    roots
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if format_for(&p).is_some() {
            out.push(p);
        } else if depth > 0 && p.is_dir() {
            walk(&p, depth - 1, out);
        }
        if out.len() >= 400 {
            return;
        }
    }
}

/// Lists plugin files in the standard folders, sorted by name.
pub fn scan() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in search_roots() {
        walk(&root, 2, &mut out);
    }
    out.sort_by_key(|p| p.file_name().map(|n| n.to_ascii_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_format_from_extension() {
        assert_eq!(
            format_for(Path::new("a/TAL-Reverb-4.vst3")),
            Some(PluginFormat::Vst3)
        );
        assert_eq!(format_for(Path::new("x.CLAP")), Some(PluginFormat::Clap));
        assert_eq!(format_for(Path::new("x.dll")), None);
    }

    #[test]
    fn builds_a_plugin_slot_from_a_path() {
        let p = plugin_from_path(Path::new("C:/Plugins/TAL-Reverb-4.vst3")).unwrap();
        match p {
            InsertProcessor::Plugin {
                format,
                id,
                name,
                path,
                state,
            } => {
                assert_eq!(format, PluginFormat::Vst3);
                assert_eq!(id, "TAL-Reverb-4");
                assert_eq!(name, "TAL-Reverb-4");
                assert!(path.ends_with("TAL-Reverb-4.vst3"));
                assert!(state.is_none());
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(plugin_from_path(Path::new("readme.txt")).is_none());
    }

    #[test]
    fn builtins_use_scene_defaults() {
        assert!(matches!(
            builtin("de-esser"),
            Some(InsertProcessor::DeEsser { .. })
        ));
        assert!(matches!(
            builtin("limiter"),
            Some(InsertProcessor::Limiter { .. })
        ));
        assert!(builtin("nope").is_none());
    }
}
