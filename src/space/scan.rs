//! Shared walk-and-decrypt skeleton for the full-vault readers (search and
//! excerpts), so the WalkDir + cache-or-decrypt logic lives in one place.

use std::sync::Arc;
use std::time::SystemTime;

use age::secrecy::SecretString;
use walkdir::WalkDir;

use crate::crypto::age_io;
use crate::space::cache::DecryptedCache;
use crate::space::paths::visible_markdown_rel;
use crate::space::Space;

/// A decrypted markdown note yielded by [`for_each_markdown_note`].
pub(crate) struct DecryptedNote<'c> {
    pub rel_path: String,
    pub text: Arc<str>,
    cache: &'c DecryptedCache,
    cache_key: String,
    mtime: SystemTime,
}

impl DecryptedNote<'_> {
    /// ASCII-lowercased mirror of `text`, memoized in the decrypted cache so
    /// repeated searches lowercase each note only once.
    pub fn lowered(&self) -> Arc<str> {
        self.cache
            .get_with_lowered(&self.cache_key, self.mtime)
            .map(|(_, lowered)| lowered)
            .unwrap_or_else(|| Arc::from(self.text.to_ascii_lowercase()))
    }
}

/// Walk every visible `.md.age` under the space root, decrypt each one (via
/// the per-`(path, mtime)` plaintext cache), and call `f` per note. Entries
/// that can't be read, decrypted, or parsed as UTF-8 are skipped, matching
/// the tolerant behavior both callers always had.
pub(crate) fn for_each_markdown_note(
    space: &Space,
    passphrase: &SecretString,
    mut f: impl FnMut(DecryptedNote<'_>),
) {
    let root = space.root();
    if !root.is_dir() {
        return;
    }
    let cache = space.cache();

    for entry in WalkDir::new(&root).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(rel_path) = visible_markdown_rel(&root, path) else {
            continue;
        };
        let Some(mtime) = entry.metadata().ok().and_then(|m| m.modified().ok()) else {
            continue;
        };
        let cache_key = path.to_string_lossy().into_owned();
        let text = if let Some(cached) = cache.get(&cache_key, mtime) {
            cached
        } else {
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            let Ok(plaintext) = age_io::decrypt_bytes(&bytes, passphrase) else {
                continue;
            };
            let Ok(text) = String::from_utf8(plaintext) else {
                continue;
            };
            let arc: Arc<str> = Arc::from(text);
            cache.put(cache_key.clone(), mtime, arc.clone());
            arc
        };

        f(DecryptedNote {
            rel_path,
            text,
            cache,
            cache_key,
            mtime,
        });
    }
}
