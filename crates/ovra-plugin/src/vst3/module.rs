//! Loading a VST3 binary and reading its class factory.

use crate::descriptor::{classify_vst3, PluginDescriptor, PluginFormat};
use crate::error::{PluginError, Result};
use std::path::{Path, PathBuf};
use vst3::Steinberg::{
    kResultOk, IPluginFactory, IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait,
    PClassInfo, PClassInfo2, PFactoryInfo, TUID,
};
use vst3::{uid, ComPtr, Interface};

/// Convert 32 hex digits (the textual class id used in `moduleinfo.json`) to a TUID.
pub fn tuid_from_hex(hex: &str) -> Option<TUID> {
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let word = |i: usize| u32::from_str_radix(&hex[i * 8..i * 8 + 8], 16).ok();
    Some(uid(word(0)?, word(1)?, word(2)?, word(3)?))
}

/// Inverse of [`tuid_from_hex`]: 32 upper-case hex digits.
pub fn tuid_to_hex(tuid: &TUID) -> String {
    let b: [u8; 16] = std::array::from_fn(|i| tuid[i] as u8);
    let be = |s: &[u8]| u32::from_be_bytes([s[0], s[1], s[2], s[3]]);
    // `uid` stores the first three words with COM byte order on Windows.
    let (a, w1, w2, w3) = if cfg!(windows) {
        let a = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let hi = u16::from_le_bytes([b[4], b[5]]) as u32;
        let lo = u16::from_le_bytes([b[6], b[7]]) as u32;
        (a, (hi << 16) | lo, be(&b[8..12]), be(&b[12..16]))
    } else {
        (be(&b[0..4]), be(&b[4..8]), be(&b[8..12]), be(&b[12..16]))
    };
    format!("{a:08X}{w1:08X}{w2:08X}{w3:08X}")
}

/// Fixed-size C string array to `String`.
fn c_chars(chars: &[i8]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// UTF-16 array (VST3 `String128`) to `String`.
pub fn utf16_string(chars: &[u16]) -> String {
    let end = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
    String::from_utf16_lossy(&chars[..end])
}

type GetFactoryFn = unsafe extern "C" fn() -> *mut IPluginFactory;
#[cfg(windows)]
type InitFn = unsafe extern "C" fn() -> bool;
type ExitFn = unsafe extern "C" fn() -> bool;

/// A loaded VST3 library with its plugin factory.
///
/// Dropping releases the factory, calls the module exit hook, and unloads the
/// library, in that order.
pub struct Module {
    factory: Option<ComPtr<IPluginFactory>>,
    #[cfg(windows)]
    library: Option<libloading::Library>,
    #[cfg(unix)]
    library: Option<libloading::os::unix::Library>,
    path: PathBuf,
    exit_symbol: Option<ExitFn>,
}

impl std::fmt::Debug for Module {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Module").field("path", &self.path).finish()
    }
}

impl Module {
    /// Load the binary of the VST3 file or bundle at `path`.
    ///
    /// Executes plugin code (`DllMain`, `InitDll`, static constructors).
    pub fn load(path: &Path) -> Result<Self> {
        let binary = crate::scan::module_binary(path)
            .ok_or_else(|| PluginError::load(path, "bundle has no binary for this platform"))?;

        #[cfg(windows)]
        // SAFETY: loading a plugin DLL runs its initializers, which is the point of
        // hosting; the caller opted in. LOAD_WITH_ALTERED_SEARCH_PATH (0x8) makes
        // sibling DLLs resolvable the way hosts conventionally do.
        let library: libloading::Library = unsafe {
            libloading::os::windows::Library::load_with_flags(&binary, 0x0000_0008)
                .map_err(|e| PluginError::load(path, e))?
                .into()
        };
        #[cfg(unix)]
        // SAFETY: as above.
        let library = unsafe {
            libloading::os::unix::Library::open(Some(&binary), libloading::os::unix::RTLD_NOW)
                .map_err(|e| PluginError::load(path, e))?
        };

        // Optional per-module init hook: `InitDll` (Windows) or `ModuleEntry` (Linux).
        #[cfg(windows)]
        // SAFETY: symbol types follow the VST3 module specification.
        let (init, exit): (Option<InitFn>, Option<ExitFn>) = unsafe {
            (
                library.get::<InitFn>(b"InitDll\0").ok().map(|s| *s),
                library.get::<ExitFn>(b"ExitDll\0").ok().map(|s| *s),
            )
        };
        #[cfg(unix)]
        // SAFETY: symbol types follow the VST3 module specification.
        let (init, exit): (
            Option<unsafe extern "C" fn(*mut std::ffi::c_void) -> bool>,
            Option<ExitFn>,
        ) = unsafe {
            (
                library
                    .get::<unsafe extern "C" fn(*mut std::ffi::c_void) -> bool>(b"ModuleEntry\0")
                    .ok()
                    .map(|s| *s),
                library.get::<ExitFn>(b"ModuleExit\0").ok().map(|s| *s),
            )
        };

        #[cfg(windows)]
        if let Some(init) = init {
            // SAFETY: calling the plugin's documented init entry point once.
            if !unsafe { init() } {
                return Err(PluginError::load(path, "InitDll returned false"));
            }
        }
        #[cfg(unix)]
        if let Some(init) = init {
            // SAFETY: as above. Passing null instead of the dl handle is accepted by
            // plugins that do not need their own module path.
            if !unsafe { init(std::ptr::null_mut()) } {
                return Err(PluginError::load(path, "ModuleEntry returned false"));
            }
        }

        // SAFETY: `GetPluginFactory` is the mandatory VST3 export.
        let get_factory: GetFactoryFn = unsafe {
            *library
                .get::<GetFactoryFn>(b"GetPluginFactory\0")
                .map_err(|e| PluginError::load(path, format!("no GetPluginFactory: {e}")))?
        };
        // SAFETY: the returned pointer carries one owned reference (or is null).
        let factory = unsafe { ComPtr::from_raw(get_factory()) }
            .ok_or_else(|| PluginError::load(path, "GetPluginFactory returned null"))?;

        Ok(Self {
            factory: Some(factory),
            library: Some(library),
            path: path.to_path_buf(),
            exit_symbol: exit,
        })
    }

    /// The class factory.
    pub fn factory(&self) -> &ComPtr<IPluginFactory> {
        self.factory.as_ref().expect("present until drop")
    }

    /// Enumerate audio classes through the factory (loading-based scan).
    pub fn descriptors(&self) -> Vec<PluginDescriptor> {
        let factory = self.factory();
        // SAFETY: plain COM calls on a live factory with correctly sized out structs.
        unsafe {
            let mut finfo: PFactoryInfo = std::mem::zeroed();
            let factory_vendor = if factory.getFactoryInfo(&mut finfo) == kResultOk {
                c_chars(&finfo.vendor)
            } else {
                String::new()
            };
            let factory2 = factory.cast::<IPluginFactory2>();
            let count = factory.countClasses();
            let mut out = Vec::new();
            for i in 0..count {
                let (cid, category, name, vendor, version, subs) = if let Some(f2) = &factory2 {
                    let mut info: PClassInfo2 = std::mem::zeroed();
                    if f2.getClassInfo2(i, &mut info) != kResultOk {
                        continue;
                    }
                    (
                        info.cid,
                        c_chars(&info.category),
                        c_chars(&info.name),
                        c_chars(&info.vendor),
                        c_chars(&info.version),
                        c_chars(&info.subCategories),
                    )
                } else {
                    let mut info: PClassInfo = std::mem::zeroed();
                    if factory.getClassInfo(i, &mut info) != kResultOk {
                        continue;
                    }
                    (
                        info.cid,
                        c_chars(&info.category),
                        c_chars(&info.name),
                        String::new(),
                        String::new(),
                        String::new(),
                    )
                };
                let subs: Vec<String> = subs
                    .split('|')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                let (is_effect, is_instrument) = classify_vst3(&category, &subs);
                if !is_effect && !is_instrument {
                    continue;
                }
                out.push(PluginDescriptor {
                    format: PluginFormat::Vst3,
                    id: tuid_to_hex(&cid),
                    name,
                    vendor: if vendor.is_empty() {
                        factory_vendor.clone()
                    } else {
                        vendor
                    },
                    version,
                    path: self.path.clone(),
                    categories: subs,
                    is_effect,
                    is_instrument,
                });
            }
            out
        }
    }

    /// Class id (as stored in the factory) for a hex class id, if present.
    pub fn find_class(&self, hex_id: &str) -> Option<TUID> {
        let wanted = tuid_from_hex(hex_id)?;
        let factory = self.factory();
        // SAFETY: plain COM calls with zeroed out structs.
        unsafe {
            for i in 0..factory.countClasses() {
                let mut info: PClassInfo = std::mem::zeroed();
                if factory.getClassInfo(i, &mut info) == kResultOk && info.cid == wanted {
                    return Some(info.cid);
                }
            }
        }
        None
    }

    /// Raw class factory interface id, used by callers that create instances.
    pub fn iid_of<I: Interface>() -> *const std::ffi::c_char {
        I::IID.as_ptr().cast()
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // Release the factory before the exit hook and unloading.
        self.factory = None;
        if let Some(exit) = self.exit_symbol {
            // SAFETY: the symbol came from the library, which is still loaded.
            unsafe {
                exit();
            }
        }
        #[cfg(unix)]
        if let Some(lib) = self.library.take() {
            // Unloading plugin libraries is a classic source of crashes (static
            // destructors, thread-local state). Keep Linux libraries mapped.
            std::mem::forget(lib);
        }
        #[cfg(windows)]
        {
            self.library.take();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip_matches_uid_words() {
        let hex = "ABCDEF0123456789FEDCBA9876543210";
        let tuid = tuid_from_hex(hex).unwrap();
        assert_eq!(tuid, uid(0xABCDEF01, 0x23456789, 0xFEDCBA98, 0x76543210));
        assert_eq!(tuid_to_hex(&tuid), hex);
    }

    #[test]
    fn rejects_bad_hex() {
        assert!(tuid_from_hex("xyz").is_none());
        assert!(tuid_from_hex(&"G".repeat(32)).is_none());
    }

    #[test]
    fn utf16_conversion() {
        let mut buf = [0u16; 8];
        for (i, c) in "Ab\u{e9}".encode_utf16().enumerate() {
            buf[i] = c;
        }
        assert_eq!(utf16_string(&buf), "Ab\u{e9}");
    }
}
