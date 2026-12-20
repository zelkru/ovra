//! VST3 `moduleinfo.json` reader (VST 3.7.5 and later).
//!
//! Lets the scanner list a plugin's classes without loading its binary.

use crate::descriptor::{classify_vst3, PluginDescriptor, PluginFormat};
use crate::error::Result;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize)]
struct ModuleInfo {
    #[serde(rename = "Name")]
    name: Option<String>,
    #[serde(rename = "Version")]
    version: Option<String>,
    #[serde(rename = "Factory Info")]
    factory: Option<FactoryInfo>,
    #[serde(rename = "Classes", default)]
    classes: Vec<ClassInfo>,
}

#[derive(Debug, Deserialize)]
struct FactoryInfo {
    #[serde(rename = "Vendor")]
    vendor: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ClassInfo {
    #[serde(rename = "CID")]
    cid: String,
    #[serde(rename = "Category")]
    category: String,
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Vendor")]
    vendor: Option<String>,
    #[serde(rename = "Version")]
    version: Option<String>,
    #[serde(rename = "Sub Categories", default)]
    sub_categories: Vec<String>,
}

/// Locations (relative to the bundle) where `moduleinfo.json` may live.
fn candidates(bundle: &Path) -> [PathBuf; 2] {
    [
        bundle
            .join("Contents")
            .join("Resources")
            .join("moduleinfo.json"),
        bundle.join("Contents").join("moduleinfo.json"),
    ]
}

/// Read the classes of a VST3 bundle from `moduleinfo.json`.
///
/// Returns `Ok(None)` when the bundle has no such file (the plugin must be
/// scanned by loading it). Only audio module classes are reported.
pub fn read_moduleinfo(bundle: &Path) -> Result<Option<Vec<PluginDescriptor>>> {
    for file in candidates(bundle) {
        if let Ok(text) = std::fs::read_to_string(&file) {
            return Ok(Some(parse_moduleinfo(&text, bundle)?));
        }
    }
    Ok(None)
}

/// Parse the text of a `moduleinfo.json` for the bundle at `bundle`.
pub fn parse_moduleinfo(text: &str, bundle: &Path) -> Result<Vec<PluginDescriptor>> {
    let text = text.trim_start_matches('\u{feff}');
    let info: ModuleInfo = match serde_json::from_str(text) {
        Ok(v) => v,
        // The format allows comments; retry with them stripped.
        Err(_) => serde_json::from_str(&strip_comments(text))?,
    };
    let factory_vendor = info.factory.and_then(|f| f.vendor).unwrap_or_default();
    let module_name = info.name.unwrap_or_default();
    let module_version = info.version.unwrap_or_default();

    let mut out = Vec::new();
    for class in info.classes {
        let (is_effect, is_instrument) = classify_vst3(&class.category, &class.sub_categories);
        if !is_effect && !is_instrument {
            continue;
        }
        out.push(PluginDescriptor {
            format: PluginFormat::Vst3,
            id: class.cid.to_ascii_uppercase(),
            name: if class.name.is_empty() {
                module_name.clone()
            } else {
                class.name
            },
            vendor: class
                .vendor
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| factory_vendor.clone()),
            version: class
                .version
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| module_version.clone()),
            path: bundle.to_path_buf(),
            categories: class.sub_categories,
            is_effect,
            is_instrument,
        });
    }
    Ok(out)
}

/// Remove `//` and `/* */` comments outside of string literals.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => {
                for n in chars.by_ref() {
                    if n == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut prev = '\0';
                for n in chars.by_ref() {
                    if prev == '*' && n == '/' {
                        break;
                    }
                    prev = n;
                }
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "Name": "Rev",
        "Version": "1.2.3",
        "Factory Info": { "Vendor": "Acme", "URL": "https://x", "E-Mail": "a@b", "Flags": {} },
        "Compatibility": [],
        "Classes": [
            { "CID": "abcdef0123456789abcdef0123456789", "Category": "Audio Module Class",
              "Name": "Big Reverb", "Vendor": "", "Version": "", "SDKVersion": "VST 3.7",
              "Sub Categories": ["Fx", "Reverb"], "Class Flags": 0, "Cardinality": 2147483647 },
            { "CID": "11111111111111111111111111111111", "Category": "Component Controller Class",
              "Name": "Big Reverb", "Sub Categories": [] },
            { "CID": "22222222222222222222222222222222", "Category": "Audio Module Class",
              "Name": "Synth", "Vendor": "Other", "Sub Categories": ["Instrument", "Synth"] }
        ]
    }"#;

    #[test]
    fn parses_classes_and_skips_controllers() {
        let d = parse_moduleinfo(SAMPLE, Path::new("/x/Rev.vst3")).unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].id, "ABCDEF0123456789ABCDEF0123456789");
        assert_eq!(d[0].name, "Big Reverb");
        assert_eq!(d[0].vendor, "Acme");
        assert_eq!(d[0].version, "1.2.3");
        assert!(d[0].is_effect && !d[0].is_instrument);
        assert_eq!(d[0].categories, vec!["Fx", "Reverb"]);
        assert!(d[1].is_instrument && !d[1].is_effect);
        assert_eq!(d[1].vendor, "Other");
    }

    #[test]
    fn tolerates_comments_and_bom() {
        let text = format!(
            "\u{feff}// header\n{}",
            SAMPLE.replace("\"Name\": \"Rev\",", "\"Name\": \"Rev\", /* inline */")
        );
        let d = parse_moduleinfo(&text, Path::new("p.vst3")).unwrap();
        assert_eq!(d.len(), 2);
    }

    #[test]
    fn reads_from_fake_bundle_both_locations() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("A.vst3");
        std::fs::create_dir_all(a.join("Contents").join("Resources")).unwrap();
        std::fs::write(a.join("Contents/Resources/moduleinfo.json"), SAMPLE).unwrap();
        let b = tmp.path().join("B.vst3");
        std::fs::create_dir_all(b.join("Contents")).unwrap();
        std::fs::write(b.join("Contents/moduleinfo.json"), SAMPLE).unwrap();
        let c = tmp.path().join("C.vst3");
        std::fs::create_dir_all(c.join("Contents")).unwrap();

        assert_eq!(read_moduleinfo(&a).unwrap().unwrap().len(), 2);
        assert_eq!(read_moduleinfo(&b).unwrap().unwrap()[0].path, b);
        assert!(read_moduleinfo(&c).unwrap().is_none());
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_moduleinfo("not json", Path::new("x.vst3")).is_err());
    }
}
