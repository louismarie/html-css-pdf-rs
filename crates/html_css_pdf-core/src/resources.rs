//! Sandboxed resolution of external resources (`<img src>`, `background-image: url()`,
//! `@font-face src: url()`).
//!
//! Every byte the engine reads from outside the HTML string flows through
//! [`ResourceLoader`], which enforces a [`FileAccess`] policy:
//!
//! * [`FileAccess::Unrestricted`] — CLI default: relative paths resolve against `base_dir`,
//!   absolute paths and `file://` URLs are honoured (same as Chromium rendering a `file://` page).
//! * [`FileAccess::BaseDirOnly`] — only files that canonicalize *inside* `base_dir` are readable
//!   (`..` traversal and symlink escapes are rejected).
//! * [`FileAccess::Deny`] — no filesystem access at all; only `data:` URIs and the in-memory
//!   [`RenderOptions::assets`](crate::RenderOptions::assets) map (Gotenberg-style uploaded files)
//!   are resolvable. This is what `html-css-pdf-rs serve` uses for untrusted HTML.
//!
//! Regardless of the policy, only *regular* files no larger than the caller's byte cap are read,
//! so `/dev/zero`, FIFOs, sockets, and `/proc` pseudo-files can never hang or exhaust memory.
//! Remote `http(s)://` URLs are never fetched (no SSRF surface).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Hard cap for a single external image read (64 MiB).
pub const MAX_IMAGE_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Hard cap for a single external `@font-face` read (32 MiB).
pub const MAX_FONT_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// Local filesystem access policy for external resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileAccess {
    /// Absolute paths, `file://` URLs, and `base_dir`-relative paths are readable.
    #[default]
    Unrestricted,
    /// Only regular files located inside `base_dir` (after canonicalization) are readable.
    BaseDirOnly,
    /// No filesystem access; only `data:` URIs and in-memory assets resolve.
    Deny,
}

impl FileAccess {
    /// Parse a CLI policy name (`unrestricted`, `base-dir`, `deny`).
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "unrestricted" | "all" | "allow" => Some(FileAccess::Unrestricted),
            "base-dir" | "base-dir-only" | "basedir" => Some(FileAccess::BaseDirOnly),
            "deny" | "none" | "off" => Some(FileAccess::Deny),
            _ => None,
        }
    }
}

/// Where a resolved resource came from (used as a cache key for fonts).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResourceKey {
    /// A canonical filesystem path.
    File(PathBuf),
    /// An in-memory asset name.
    Asset(String),
}

/// Policy-enforcing resource resolver shared by images and fonts.
#[derive(Debug, Clone, Copy)]
pub struct ResourceLoader<'a> {
    access: FileAccess,
    base_dir: Option<&'a Path>,
    assets: Option<&'a BTreeMap<String, Vec<u8>>>,
}

impl Default for ResourceLoader<'_> {
    fn default() -> Self {
        Self {
            access: FileAccess::Unrestricted,
            base_dir: None,
            assets: None,
        }
    }
}

fn strip_ascii_prefix_ci<'s>(s: &'s str, prefix: &str) -> Option<&'s str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        s.get(prefix.len()..)
    } else {
        None
    }
}

/// Decode `%XX` escapes (used by `file://` URLs and asset references); invalid escapes are kept.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            let hex = bytes
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = hex {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Normalize an asset reference (`./img/logo.png?v=2#x` -> `img/logo.png`).
fn normalize_asset_name(src: &str) -> String {
    let no_frag = src.split(['?', '#']).next().unwrap_or("");
    let decoded = percent_decode(no_frag);
    let mut parts: Vec<&str> = Vec::new();
    for seg in decoded.split(['/', '\\']) {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// Read at most `max_bytes` from a *regular* file (rejects devices, FIFOs, directories).
fn read_regular_file_capped(path: &Path, max_bytes: u64) -> Option<Vec<u8>> {
    // `metadata` follows symlinks; checking `is_file()` *before* opening guarantees we never
    // block on a FIFO or stream an infinite character device such as `/dev/zero`.
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    // `take` guards against files that grow between `metadata` and `read`.
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() as u64 > max_bytes {
        return None;
    }
    Some(buf)
}

impl<'a> ResourceLoader<'a> {
    /// Build a loader enforcing `access`, resolving relative paths against `base_dir`, and
    /// consulting the in-memory `assets` map first.
    pub fn new(
        access: FileAccess,
        base_dir: Option<&'a Path>,
        assets: Option<&'a BTreeMap<String, Vec<u8>>>,
    ) -> Self {
        Self {
            access,
            base_dir,
            assets,
        }
    }

    /// Active filesystem policy.
    pub fn access(&self) -> FileAccess {
        self.access
    }

    fn lookup_asset(&self, src: &str) -> Option<(ResourceKey, &'a [u8])> {
        let assets = self.assets?;
        if assets.is_empty() {
            return None;
        }
        let name = normalize_asset_name(src);
        if name.is_empty() {
            return None;
        }
        if let Some((k, v)) = assets.get_key_value(&name) {
            return Some((ResourceKey::Asset(k.clone()), v.as_slice()));
        }
        // Gotenberg flattens uploaded files into one directory: fall back to the basename.
        let base = name.rsplit('/').next().unwrap_or(&name);
        assets
            .get_key_value(base)
            .map(|(k, v)| (ResourceKey::Asset(k.clone()), v.as_slice()))
    }

    /// Resolve a filesystem path for `src` under the active policy (no I/O beyond
    /// canonicalization for [`FileAccess::BaseDirOnly`]).
    fn resolve_path(&self, src: &str) -> Option<PathBuf> {
        if self.access == FileAccess::Deny {
            return None;
        }
        // Like Chromium resolving a URL against a `file://` page: drop the query/fragment and
        // percent-decode the path.
        let (rest, is_file_url) = match strip_ascii_prefix_ci(src, "file://") {
            Some(rest) => (rest, true),
            None => (src, false),
        };
        let raw = percent_decode(rest.split(['?', '#']).next().unwrap_or(""));
        if raw.is_empty() || raw.contains('\0') {
            return None;
        }
        let p = Path::new(&raw);
        match self.access {
            FileAccess::Deny => None,
            FileAccess::Unrestricted => {
                if p.is_absolute() || is_file_url {
                    Some(p.to_path_buf())
                } else if let Some(base) = self.base_dir {
                    Some(base.join(p))
                } else {
                    Some(p.to_path_buf())
                }
            }
            FileAccess::BaseDirOnly => {
                let base = self.base_dir?;
                if p.is_absolute()
                    || is_file_url
                    || p.components()
                        .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
                {
                    return None;
                }
                let canon_base = fs::canonicalize(base).ok()?;
                let canon = fs::canonicalize(canon_base.join(p)).ok()?;
                canon.starts_with(&canon_base).then_some(canon)
            }
        }
    }

    /// Fetch the raw bytes of a non-`data:` resource reference, enforcing the policy and
    /// `max_bytes`. Returns `None` for remote URLs, denied paths, non-regular files, or
    /// oversized files.
    pub fn fetch(&self, src: &str, max_bytes: u64) -> Option<(ResourceKey, Cow<'a, [u8]>)> {
        let src = src.trim();
        if src.is_empty()
            || strip_ascii_prefix_ci(src, "data:").is_some()
            || strip_ascii_prefix_ci(src, "http://").is_some()
            || strip_ascii_prefix_ci(src, "https://").is_some()
            || src.starts_with("//")
        {
            return None;
        }
        let is_file_url = strip_ascii_prefix_ci(src, "file://").is_some();
        if !is_file_url {
            // Reject any other URL scheme (`ftp:`, `javascript:`, `blob:`...), but keep Windows
            // drive letters (`C:\...`) working in unrestricted mode.
            if let Some((scheme, _)) = src.split_once(':') {
                let looks_like_scheme = scheme.len() > 1
                    && scheme
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
                if looks_like_scheme {
                    return None;
                }
            }
            if let Some((key, bytes)) = self.lookup_asset(src) {
                if bytes.len() as u64 > max_bytes {
                    return None;
                }
                return Some((key, Cow::Borrowed(bytes)));
            }
        }
        let path = self.resolve_path(src)?;
        let bytes = read_regular_file_capped(&path, max_bytes)?;
        let key = fs::canonicalize(&path).unwrap_or(path);
        Some((ResourceKey::File(key), Cow::Owned(bytes)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hcp-res-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let _ = fs::create_dir_all(d.join("sub"));
        d
    }

    #[test]
    fn deny_blocks_all_filesystem_access_but_serves_assets() {
        let dir = tmp_dir("deny");
        let f = dir.join("a.bin");
        let _ = fs::write(&f, b"hello");
        let mut assets = BTreeMap::new();
        assets.insert("logo.png".to_string(), b"PNGDATA".to_vec());
        let l = ResourceLoader::new(FileAccess::Deny, Some(&dir), Some(&assets));
        let abs = f.to_string_lossy().to_string();
        assert!(l.fetch(&abs, 1024).is_none());
        assert!(l.fetch(&format!("file://{abs}"), 1024).is_none());
        assert!(l.fetch("a.bin", 1024).is_none());
        assert!(l.fetch("../../../../etc/hostname", 1024).is_none());
        assert!(l.fetch("http://127.0.0.1/x.png", 1024).is_none());
        let got = l.fetch("./logo.png?v=3", 1024).map(|(_, b)| b.into_owned());
        assert_eq!(got.as_deref(), Some(&b"PNGDATA"[..]));
        let got = l
            .fetch("assets/img/logo.png", 1024)
            .map(|(_, b)| b.into_owned());
        assert_eq!(got.as_deref(), Some(&b"PNGDATA"[..]));
        assert!(l.fetch("logo.png", 3).is_none(), "asset cap enforced");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn base_dir_only_rejects_traversal_and_absolute_paths() {
        let dir = tmp_dir("based");
        let _ = fs::write(dir.join("sub/ok.bin"), b"ok");
        let outside = dir.with_extension("outside");
        let _ = fs::write(&outside, b"secret");
        let l = ResourceLoader::new(FileAccess::BaseDirOnly, Some(&dir), None);
        assert!(l.fetch("sub/ok.bin", 1024).is_some());
        assert!(l.fetch("sub/../sub/ok.bin", 1024).is_some());
        let name = outside
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        assert!(l.fetch(&format!("../{name}"), 1024).is_none());
        assert!(l.fetch(&outside.to_string_lossy(), 1024).is_none());
        let _ = fs::remove_file(&outside);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unrestricted_never_reads_devices_dirs_or_oversized_files() {
        let dir = tmp_dir("unres");
        let l = ResourceLoader::new(FileAccess::Unrestricted, Some(&dir), None);
        assert!(l.fetch("/dev/zero", MAX_IMAGE_FILE_BYTES).is_none());
        assert!(l
            .fetch("file:///dev/urandom", MAX_IMAGE_FILE_BYTES)
            .is_none());
        assert!(l.fetch(&dir.to_string_lossy(), 1024).is_none());
        let _ = fs::write(dir.join("big.bin"), vec![0u8; 2048]);
        assert!(l.fetch("big.bin", 1024).is_none());
        assert!(l.fetch("big.bin", 4096).is_some());
        let enc = format!(
            "file://{}",
            dir.join("big.bin").to_string_lossy().replace('/', "%2F")
        );
        assert!(l.fetch(&enc, 4096).is_some(), "percent-decoded file URL");
        assert!(l.fetch("ftp://example.com/x", 4096).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_policy_names() {
        assert_eq!(FileAccess::parse("deny"), Some(FileAccess::Deny));
        assert_eq!(FileAccess::parse("BASE-DIR"), Some(FileAccess::BaseDirOnly));
        assert_eq!(
            FileAccess::parse("unrestricted"),
            Some(FileAccess::Unrestricted)
        );
        assert_eq!(FileAccess::parse("bogus"), None);
    }
}
