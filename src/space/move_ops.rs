//! Shared engine for bulk relocations (delete-to-trash and rename/move).
//!
//! Both operations are the same loop — resolve source and destination, move
//! the encrypted file or directory on disk, keep the decrypted cache and meta
//! index in step, and record everything as one commit — so the loop lives
//! here once and the callers only differ in destination computation and
//! commit-line wording.

use age::secrecy::SecretString;

use crate::error::{AppError, AppResult};
use crate::space::git::{batch_commit_message, commit_all};
use crate::space::meta::{self, MetaEdit};
use crate::space::paths::{resolve_under, with_age_suffix};
use crate::space::Space;

/// A single `from → to` relocation of a visible path within the space.
pub(crate) struct MoveSpec {
    pub from: String,
    pub to: String,
}

/// Where a spec ended up and whether it was a directory move.
pub(crate) struct MovedEntry {
    pub to: String,
    pub is_directory: bool,
}

pub(crate) struct MoveOptions {
    /// Commit-summary verb, e.g. `"delete"` or `"move"`.
    pub verb: &'static str,
    /// Reject a move whose destination already exists (rename semantics).
    /// Trash moves overwrite instead: the timestamped trash dir keeps
    /// collisions to re-deletions of the same path within one second.
    pub ensure_destination_free: bool,
}

/// Apply `specs` in order and record the whole batch as a single commit
/// covering the filesystem moves and the meta-index update.
pub(crate) fn move_entries_bulk(
    space: &Space,
    passphrase: &SecretString,
    specs: Vec<MoveSpec>,
    opts: MoveOptions,
    commit_line: impl Fn(&MoveSpec, bool) -> String,
) -> AppResult<Vec<MovedEntry>> {
    if specs.is_empty() {
        return Ok(vec![]);
    }
    let root = space.root();
    let mut edit = MetaEdit::new(meta::load(space, passphrase)?);
    let mut results: Vec<MovedEntry> = Vec::with_capacity(specs.len());
    let mut commit_lines: Vec<String> = Vec::with_capacity(specs.len());
    let mut clear_full_cache = false;

    for spec in specs {
        let from_resolved = resolve_under(&root, &spec.from)?;
        let to_resolved = resolve_under(&root, &spec.to)?;
        let from_file = with_age_suffix(&from_resolved);
        let to_file = with_age_suffix(&to_resolved);

        if from_file.is_file() {
            if opts.ensure_destination_free && to_file.exists() {
                return Err(AppError::BadRequest("destination exists".into()));
            }
            if let Some(parent) = to_file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(&from_file, &to_file)?;
            space.cache().invalidate(&from_file.to_string_lossy());
            space.cache().invalidate(&to_file.to_string_lossy());
            edit.move_entry(&spec.from, &spec.to);
            commit_lines.push(commit_line(&spec, false));
            results.push(MovedEntry {
                to: spec.to,
                is_directory: false,
            });
        } else if from_resolved.is_dir() {
            if opts.ensure_destination_free && to_resolved.exists() {
                return Err(AppError::BadRequest("destination exists".into()));
            }
            if let Some(parent) = to_resolved.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(&from_resolved, &to_resolved)?;
            clear_full_cache = true;
            edit.move_subtree(&spec.from, &spec.to);
            commit_lines.push(commit_line(&spec, true));
            results.push(MovedEntry {
                to: spec.to,
                is_directory: true,
            });
        } else {
            return Err(AppError::NotFound);
        }
    }

    if clear_full_cache {
        space.cache().clear();
    }
    if let Some(dirty) = edit.into_dirty() {
        meta::write_index(space, passphrase, &dirty)?;
    }

    let summary = batch_commit_message(opts.verb, &commit_lines);
    space.with_repo(|repo| commit_all(repo, &summary))?;

    Ok(results)
}
