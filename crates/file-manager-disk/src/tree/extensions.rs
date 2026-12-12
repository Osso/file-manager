//! Suffixes keep their original bytes except for ASCII case. Only labels escape invalid bytes.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fmt::Write;
use std::os::unix::ffi::OsStrExt;
use std::sync::Arc;

/// Aggregated statistics for a single file extension across the scanned tree.
#[derive(Debug, Clone)]
pub struct ExtensionStat {
    pub ext: String,
    pub(super) suffix: Arc<OsStr>,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub file_count: u64,
    pub percent_of_total: f32,
}

impl ExtensionStat {
    /// Unlike a numeric ID, the key also works on the next scan. No extension is not clickable.
    pub fn filter_key(&self) -> Option<Arc<OsStr>> {
        (!self.suffix.is_empty()).then(|| Arc::clone(&self.suffix))
    }
}

/// The bare suffix for an extension cell or filter chip, never a path or filter key.
pub fn extension_label(ext: &OsStr) -> Cow<'_, str> {
    if let Some(text) = ext.to_str() {
        return Cow::Borrowed(text);
    }
    let mut label = String::new();
    for chunk in ext.as_bytes().utf8_chunks() {
        label.push_str(chunk.valid());
        for byte in chunk.invalid() {
            write!(label, "\\x{byte:02x}").expect("writing to a String cannot fail");
        }
    }
    Cow::Owned(label)
}

/// Extension IDs have the same capacity as node IDs: every file can have a distinct suffix.
#[derive(Debug, Clone)]
pub struct ExtInterner {
    to_id: HashMap<Arc<OsStr>, u32>,
    suffixes: Vec<Arc<OsStr>>,
    escaped: HashMap<u32, String>,
    lookup: OsString,
}

impl Default for ExtInterner {
    fn default() -> Self {
        Self {
            to_id: HashMap::new(),
            suffixes: vec![Arc::from(OsStr::new(""))],
            escaped: HashMap::new(),
            lookup: OsString::new(),
        }
    }
}

impl ExtInterner {
    pub(super) fn intern_name(&mut self, name: &OsStr) -> u32 {
        let bytes = name.as_bytes();
        let Some(dot) = bytes.iter().rposition(|&b| b == b'.') else {
            return 0;
        };
        let suffix = &bytes[dot + 1..];
        if dot == 0 || suffix.len() > 24 || suffix.iter().any(|b| matches!(b, b' ' | b'\\' | b'/'))
        {
            return 0;
        }
        self.intern(OsStr::from_bytes(suffix))
    }

    pub fn intern(&mut self, ext: impl AsRef<OsStr>) -> u32 {
        let ext = ext.as_ref();
        if ext.is_empty() {
            return 0;
        }
        ext.clone_into(&mut self.lookup);
        self.lookup.make_ascii_lowercase();
        if let Some(&id) = self.to_id.get(self.lookup.as_os_str()) {
            return id;
        }
        let id = u32::try_from(self.suffixes.len()).expect("more extensions than disk nodes");
        let suffix: Arc<OsStr> = Arc::from(self.lookup.as_os_str());
        if let Cow::Owned(label) = extension_label(&suffix) {
            self.escaped.insert(id, label);
        }
        self.suffixes.push(Arc::clone(&suffix));
        self.to_id.insert(suffix, id);
        id
    }

    pub(super) fn suffix(&self, id: u32) -> &Arc<OsStr> {
        &self.suffixes[id as usize]
    }

    pub fn resolve(&self, id: u32) -> &str {
        let Some(suffix) = self.suffixes.get(id as usize) else {
            return "";
        };
        suffix.to_str().unwrap_or_else(|| &self.escaped[&id])
    }
}
