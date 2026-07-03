use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use age::secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::crypto::age_io;
use crate::error::{AppError, AppResult};
use crate::space::git::commit_paths;
use crate::space::paths::with_age_suffix;
use crate::space::Space;

/// Per-file metadata (currently just tags). Stored in one encrypted index at
/// the space root so a tag edit costs one decrypt + encrypt, not a sidecar per
/// file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileMeta {
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetaIndex {
    #[serde(default)]
    pub paths: BTreeMap<String, FileMeta>,
}

/// Copy-on-write editor over the cached meta index. Mutations clone the
/// underlying map only when they would actually change it, and dirtiness is
/// tracked here so callers don't juggle `meta_changed` flags.
pub(crate) struct MetaEdit {
    cached: Arc<MetaIndex>,
    dirty: Option<MetaIndex>,
}

impl MetaEdit {
    pub fn new(cached: Arc<MetaIndex>) -> Self {
        Self {
            cached,
            dirty: None,
        }
    }

    fn current(&self) -> &MetaIndex {
        self.dirty.as_ref().unwrap_or(&self.cached)
    }

    fn to_mut(&mut self) -> &mut MetaIndex {
        self.dirty.get_or_insert_with(|| (*self.cached).clone())
    }

    /// Move the entry at `from` to `to`, if one exists.
    pub fn move_entry(&mut self, from: &str, to: &str) {
        if self.current().paths.contains_key(from) {
            let idx = self.to_mut();
            if let Some(entry) = idx.paths.remove(from) {
                idx.paths.insert(to.to_string(), entry);
            }
        }
    }

    /// Rewrite every entry under the `from/` prefix to sit under `to/`.
    pub fn move_subtree(&mut self, from: &str, to: &str) {
        let from_prefix = format!("{from}/");
        if !self
            .current()
            .paths
            .keys()
            .any(|key| key.starts_with(&from_prefix))
        {
            return;
        }
        let to_prefix = format!("{to}/");
        let idx = self.to_mut();
        let keys: Vec<String> = idx
            .paths
            .keys()
            .filter(|key| key.starts_with(&from_prefix))
            .cloned()
            .collect();
        for old_key in keys {
            let new_key = old_key.replacen(&from_prefix, &to_prefix, 1);
            if let Some(entry) = idx.paths.remove(&old_key) {
                idx.paths.insert(new_key, entry);
            }
        }
    }

    /// Replace the tags for `path`; empty tags removes the entry. A no-op
    /// (and no clone) when the stored value already matches.
    pub fn set_tags(&mut self, path: &str, tags: Vec<String>) {
        if tags.is_empty() {
            if self.current().paths.contains_key(path) {
                self.to_mut().paths.remove(path);
            }
        } else if self.current().paths.get(path).map(|meta| &meta.tags) != Some(&tags) {
            self.to_mut()
                .paths
                .entry(path.to_string())
                .or_default()
                .tags = tags;
        }
    }

    /// The modified index, or `None` if no mutation changed anything.
    pub fn into_dirty(self) -> Option<MetaIndex> {
        self.dirty
    }
}

/// In-memory cache for the decrypted meta index. Each load otherwise pays a
/// deliberately slow scrypt-derived age decrypt, and the index is read on every
/// tag edit, search, rename, and delete. Stays consistent with disk because
/// every `save` replaces the cached value with the freshly-persisted index.
#[derive(Clone, Default)]
pub struct MetaCache {
    inner: Arc<Mutex<Option<Arc<MetaIndex>>>>,
}

impl MetaCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn read(&self) -> Option<Arc<MetaIndex>> {
        self.inner.lock().ok().and_then(|g| g.clone())
    }

    pub fn replace(&self, idx: Arc<MetaIndex>) {
        if let Ok(mut g) = self.inner.lock() {
            *g = Some(idx);
        }
    }
}

const META_REL: &str = ".space-meta.toml";

fn index_path(space: &Space) -> std::path::PathBuf {
    with_age_suffix(&space.root().join(META_REL))
}

/// Load the meta index. First call after a lock pays the age decrypt; later
/// calls return the cached `Arc<MetaIndex>` until a `save` replaces it.
pub fn load(space: &Space, passphrase: &SecretString) -> AppResult<Arc<MetaIndex>> {
    if let Some(cached) = space.meta_cache().read() {
        return Ok(cached);
    }
    let p = index_path(space);
    let idx = if !p.is_file() {
        MetaIndex::default()
    } else {
        let bytes = std::fs::read(&p)?;
        let plaintext = age_io::decrypt_bytes(&bytes, passphrase)?;
        let text =
            String::from_utf8(plaintext).map_err(|_| AppError::Internal("non-utf8 meta".into()))?;
        toml::from_str(&text).map_err(|e| AppError::Internal(format!("parse meta: {e}")))?
    };
    let arc = Arc::new(idx);
    space.meta_cache().replace(arc.clone());
    Ok(arc)
}

/// Encrypt and write the index, refreshing the cache but without committing.
/// Use when bundling the meta change with another filesystem change into one
/// commit; otherwise prefer `save`.
pub fn write_index(space: &Space, passphrase: &SecretString, index: &MetaIndex) -> AppResult<()> {
    let p = index_path(space);
    let text = toml::to_string_pretty(index)
        .map_err(|e| AppError::Internal(format!("serialize meta: {e}")))?;
    let ciphertext = age_io::encrypt_bytes(text.as_bytes(), passphrase)?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&p, &ciphertext)?;
    space.meta_cache().replace(Arc::new(index.clone()));
    Ok(())
}

/// Write the index, commit "meta: update", and refresh the cache. The default
/// path for tag-only changes; staging is narrowed to the meta blob so the commit
/// doesn't scan the whole working tree.
pub fn save(space: &Space, passphrase: &SecretString, index: &MetaIndex) -> AppResult<()> {
    write_index(space, passphrase, index)?;
    space.with_repo(|repo| {
        commit_paths(
            repo,
            "meta: update",
            [std::path::PathBuf::from(META_BLOB_REL)],
        )
    })
}

const META_BLOB_REL: &str = ".space-meta.toml.age";

/// Apply a sequence of `(path, tags)` updates atomically: one load, one
/// save, one commit, regardless of how many files are touched. Empty tags
/// removes the entry for that path. Whitespace-only tags are dropped.
pub fn set_tags_bulk(
    space: &Space,
    passphrase: &SecretString,
    updates: Vec<(String, Vec<String>)>,
) -> AppResult<()> {
    if updates.is_empty() {
        return Ok(());
    }
    let mut edit = MetaEdit::new(load(space, passphrase)?);
    for (path, tags) in updates {
        let trimmed: Vec<String> = tags
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        edit.set_tags(&path, trimmed);
    }
    if let Some(idx) = edit.into_dirty() {
        save(space, passphrase, &idx)?;
    }
    Ok(())
}

/// Replace the tags for `path`. Empty tags removes the entry.
pub fn set_tags(
    space: &Space,
    passphrase: &SecretString,
    path: &str,
    tags: Vec<String>,
) -> AppResult<()> {
    set_tags_bulk(space, passphrase, vec![(path.to_string(), tags)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::test_helpers::{count_commits, make_space};
    use crate::space::write;

    #[test]
    fn empty_space_has_no_meta() {
        let (_dir, space, pass) = make_space("p");
        let idx = load(&space, &pass).unwrap();
        assert!(idx.paths.is_empty());
    }

    #[test]
    fn set_tags_persists_and_roundtrips() {
        let (_dir, space, pass) = make_space("p");
        set_tags(&space, &pass, "a.md", vec!["one".into(), "two".into()]).unwrap();
        let idx = load(&space, &pass).unwrap();
        assert_eq!(idx.paths.len(), 1);
        assert_eq!(idx.paths["a.md"].tags, vec!["one", "two"]);
    }

    #[test]
    fn empty_tags_removes_entry() {
        let (_dir, space, pass) = make_space("p");
        set_tags(&space, &pass, "a.md", vec!["one".into()]).unwrap();
        set_tags(&space, &pass, "a.md", vec![]).unwrap();
        let idx = load(&space, &pass).unwrap();
        assert!(!idx.paths.contains_key("a.md"));
    }

    #[test]
    fn whitespace_only_tags_are_dropped() {
        let (_dir, space, pass) = make_space("p");
        set_tags(
            &space,
            &pass,
            "a.md",
            vec![" ok ".into(), "   ".into(), "".into()],
        )
        .unwrap();
        let idx = load(&space, &pass).unwrap();
        assert_eq!(idx.paths["a.md"].tags, vec!["ok"]);
    }

    #[test]
    fn set_tags_bulk_applies_all_updates_in_one_commit() {
        let (dir, space, pass) = make_space("p");
        write::write_file(&space, &pass, "a.md", "x", None).unwrap();
        write::write_file(&space, &pass, "b.md", "y", None).unwrap();
        write::write_file(&space, &pass, "c.md", "z", None).unwrap();

        let commits_before = count_commits(&dir.path().join("space"));
        set_tags_bulk(
            &space,
            &pass,
            vec![
                ("a.md".into(), vec!["one".into()]),
                ("b.md".into(), vec!["two".into()]),
                ("c.md".into(), vec!["three".into()]),
            ],
        )
        .unwrap();
        let commits_after = count_commits(&dir.path().join("space"));
        assert_eq!(
            commits_after - commits_before,
            1,
            "bulk set_tags should produce exactly one commit",
        );

        let idx = load(&space, &pass).unwrap();
        assert_eq!(idx.paths["a.md"].tags, vec!["one"]);
        assert_eq!(idx.paths["b.md"].tags, vec!["two"]);
        assert_eq!(idx.paths["c.md"].tags, vec!["three"]);
    }

    #[test]
    fn set_tags_bulk_empty_input_is_a_noop() {
        let (dir, space, pass) = make_space("p");
        let before = count_commits(&dir.path().join("space"));
        set_tags_bulk(&space, &pass, vec![]).unwrap();
        assert_eq!(count_commits(&dir.path().join("space")), before);
    }

    #[test]
    fn set_tags_bulk_skips_commit_when_nothing_changed() {
        let (dir, space, pass) = make_space("p");
        set_tags(&space, &pass, "a.md", vec!["same".into()]).unwrap();
        let before = count_commits(&dir.path().join("space"));
        set_tags_bulk(&space, &pass, vec![("a.md".into(), vec!["same".into()])]).unwrap();
        assert_eq!(count_commits(&dir.path().join("space")), before);
    }

    #[test]
    fn cache_makes_repeated_loads_return_same_arc() {
        let (_dir, space, pass) = make_space("p");
        set_tags(&space, &pass, "a.md", vec!["t".into()]).unwrap();
        let first = load(&space, &pass).unwrap();
        let second = load(&space, &pass).unwrap();
        assert!(
            Arc::ptr_eq(&first, &second),
            "cached load should return the same Arc",
        );
    }

    #[test]
    fn meta_edit_noop_mutations_leave_index_clean() {
        let mut edit = MetaEdit::new(Arc::new(MetaIndex::default()));
        edit.move_entry("a.md", "b.md");
        edit.move_subtree("F", "G");
        edit.set_tags("a.md", vec![]);
        assert!(edit.into_dirty().is_none(), "no clone/write for no-ops");
    }

    #[test]
    fn meta_edit_moves_entry_and_subtree() {
        let mut idx = MetaIndex::default();
        idx.paths.insert(
            "a.md".into(),
            FileMeta {
                tags: vec!["t".into()],
            },
        );
        idx.paths.insert(
            "F/b.md".into(),
            FileMeta {
                tags: vec!["u".into()],
            },
        );
        let mut edit = MetaEdit::new(Arc::new(idx));
        edit.move_entry("a.md", "c.md");
        edit.move_subtree("F", "G");
        let dirty = edit.into_dirty().expect("mutations should dirty the index");
        assert_eq!(dirty.paths["c.md"].tags, vec!["t"]);
        assert_eq!(dirty.paths["G/b.md"].tags, vec!["u"]);
        assert!(!dirty.paths.contains_key("a.md"));
        assert!(!dirty.paths.contains_key("F/b.md"));
    }

    #[test]
    fn meta_edit_set_tags_to_same_value_is_clean() {
        let mut idx = MetaIndex::default();
        idx.paths.insert(
            "a.md".into(),
            FileMeta {
                tags: vec!["t".into()],
            },
        );
        let mut edit = MetaEdit::new(Arc::new(idx));
        edit.set_tags("a.md", vec!["t".into()]);
        assert!(edit.into_dirty().is_none());
    }

    #[test]
    fn save_invalidates_cache_with_new_value() {
        let (_dir, space, pass) = make_space("p");
        set_tags(&space, &pass, "a.md", vec!["one".into()]).unwrap();
        let first = load(&space, &pass).unwrap();
        set_tags(&space, &pass, "a.md", vec!["two".into()]).unwrap();
        let second = load(&space, &pass).unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(second.paths["a.md"].tags, vec!["two"]);
    }
}
