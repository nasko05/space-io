//! Test fixtures shared across the `space::*` test modules, using cheap KDF
//! parameters (`log_n=4`) so tests skip the production ~150ms scrypt cost.
//!
//! Also compiled under the `test-util` cargo feature so the integration-test
//! binary shares the same fixtures instead of duplicating them.

use std::path::Path;

use rand::RngCore;

use crate::config::SpaceConfig;
use crate::crypto::kdf;

/// Cheap scrypt params for tests — produces correct verifier hashes but
/// runs in <1ms.
const TEST_LOG_N: u8 = 4;
const TEST_R: u32 = 8;
const TEST_P: u32 = 1;

/// A `SpaceConfig` with a fresh salt and a cheap-KDF verifier for `passphrase`.
fn cheap_space_config(owner: &str, passphrase: &str) -> SpaceConfig {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    let verifier =
        kdf::derive_verifier(passphrase, &salt, TEST_LOG_N, TEST_R, TEST_P).expect("kdf");
    SpaceConfig {
        owner: owner.into(),
        salt_verify_hex: hex::encode(salt),
        verifier_hash_hex: hex::encode(verifier),
        kdf_log_n: TEST_LOG_N,
        kdf_r: TEST_R,
        kdf_p: TEST_P,
        passkey: None,
    }
}

/// Materialise the on-disk shape `Space::open` expects under `space_dir`: a
/// cheap-KDF `.space.toml` plus an initialised git repo at the space root.
pub fn seed_space_dir(space_dir: &Path, owner: &str, passphrase: &str) {
    let space_root = SpaceConfig::space_root(space_dir);
    std::fs::create_dir_all(&space_root).expect("mkdir space root");
    cheap_space_config(owner, passphrase)
        .save(space_dir)
        .expect("save config");
    git2::Repository::init(&space_root).expect("git init");
}

#[cfg(test)]
pub fn make_space(
    passphrase: &str,
) -> (
    tempfile::TempDir,
    crate::space::Space,
    age::secrecy::SecretString,
) {
    let dir = tempfile::TempDir::new().expect("tempdir");
    seed_space_dir(dir.path(), "test@home.lan", passphrase);
    let space = crate::space::Space::open(dir.path().to_path_buf()).expect("space open");
    let pass = age::secrecy::SecretString::from(passphrase.to_string());
    (dir, space, pass)
}

/// Count the total commits reachable from HEAD.
pub fn count_commits(repo_path: &std::path::Path) -> usize {
    let repo = git2::Repository::open(repo_path).unwrap();
    let mut walk = repo.revwalk().unwrap();
    if walk.push_head().is_err() {
        return 0;
    }
    walk.filter_map(Result::ok).count()
}

/// Convenience: build a space and pre-populate a single encrypted note.
#[cfg(test)]
pub fn make_space_with_note(
    passphrase: &str,
    rel_path: &str,
    content: &str,
) -> (
    tempfile::TempDir,
    crate::space::Space,
    age::secrecy::SecretString,
) {
    let (dir, space, pass) = make_space(passphrase);
    let result =
        crate::space::write::write_file(&space, &pass, rel_path, content, None).expect("seed note");
    assert_eq!(result.path, rel_path);
    (dir, space, pass)
}
