//! Unlocked sessions: the passphrase that decrypts a space, held while the
//! owner is signed in.
//!
//! Sessions live in memory and are also persisted under `<root>/.sessions/` so
//! an unlock survives a process restart (every deploy recreates the container).
//! The persisted record holds the passphrase **sealed to a per-session age
//! X25519 key whose secret half exists only in the browser's session cookie**:
//!
//! - the disk alone holds ciphertext, so "ciphertext only at rest" still holds;
//! - the cookie alone is the same bearer secret it always was;
//! - Lock (or expiry) deletes the record, after which the cookie is useless.
//!
//! The cookie value is `<session id>.<AGE-SECRET-KEY-1…>`. Record files are
//! named by a hash of the session id, so listing the directory reveals nothing a
//! request could use.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use age::secrecy::{ExposeSecret, SecretString};
use age::x25519;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::fs_atomic::write_atomic;

/// Directory under the data root that holds the persisted session records.
pub const SESSIONS_DIRNAME: &str = ".sessions";

/// Sliding idle window: a session survives this long after its last touch, so a
/// normal week of intermittent use needs no fresh sign-in.
pub const SESSION_IDLE_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Hard ceiling on a session's total lifetime regardless of activity, so a
/// leaked cookie can't stay a standing vault key forever.
pub const SESSION_ABSOLUTE_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// How stale the persisted `last_seen` may get before a touch rewrites it.
/// Bounds disk writes to one per session per hour; after a restart the idle
/// window may therefore end up to this much early.
const PERSIST_TOUCH_EVERY: Duration = Duration::from_secs(60 * 60);

/// One live unlock: the passphrase (to decrypt) and the user's UUID (to route to
/// their directory). `last_seen` slides forward on each resolve to keep active
/// sessions within the idle window; `created_at` is fixed and enforces the
/// absolute cap.
#[derive(Clone)]
pub struct Session {
    pub passphrase: SecretString,
    pub user_uuid: Uuid,
    pub last_seen: SystemTime,
    pub created_at: SystemTime,
    /// Hash of the cookie's secret key; a cookie must present the matching key.
    key_digest: [u8; 32],
    /// When `last_seen` was last written to the session's record.
    persisted_seen: SystemTime,
}

/// On-disk form of a session. `sealed` is the passphrase encrypted to the
/// session's X25519 recipient (base64 of the binary age file).
#[derive(Serialize, Deserialize)]
struct SessionRecord {
    user_uuid: Uuid,
    created_at: u64,
    last_seen: u64,
    sealed: String,
}

/// `session_id → Session` store, persisted under `dir`. Entries end on lock,
/// idle past `SESSION_IDLE_TTL`, or crossing the `SESSION_ABSOLUTE_TTL` cap.
#[derive(Clone)]
pub struct SessionStore {
    inner: Arc<DashMap<Uuid, Session>>,
    dir: Arc<PathBuf>,
}

impl SessionStore {
    /// A store persisting its sessions under `dir` (created on first write).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            inner: Arc::new(DashMap::new()),
            dir: Arc::new(dir.into()),
        }
    }

    /// Start a session and return the cookie value that resumes it. If the
    /// record can't be written the session still works, but only until the
    /// process restarts.
    pub fn create(&self, passphrase: SecretString, user_uuid: Uuid) -> String {
        let id = Uuid::new_v4();
        let identity = x25519::Identity::generate();
        let key = identity.to_string();
        let now = SystemTime::now();
        if let Err(e) = self.write_new_record(&id, &identity, &passphrase, user_uuid, now) {
            tracing::warn!("session record not saved; this unlock ends on restart: {e}");
        }
        self.inner.insert(
            id,
            Session {
                passphrase,
                user_uuid,
                last_seen: now,
                created_at: now,
                key_digest: digest(key.expose_secret()),
                persisted_seen: now,
            },
        );
        format!("{id}.{}", key.expose_secret())
    }

    /// Resolve a session cookie, sliding the idle window. Falls back to the
    /// persisted record when the session isn't in memory (after a restart).
    /// Returns `None` for an unknown, expired, or mismatched cookie, dropping an
    /// expired session on the spot.
    pub fn resolve(&self, cookie: &str) -> Option<Session> {
        let (id, key) = cookie.split_once('.')?;
        let id = Uuid::parse_str(id).ok()?;
        let key_digest = digest(key);
        let now = SystemTime::now();

        let session = match self.inner.get_mut(&id) {
            Some(mut entry) => {
                if entry.key_digest != key_digest {
                    return None;
                }
                if is_expired(entry.created_at, entry.last_seen, now) {
                    drop(entry);
                    self.forget(&id);
                    return None;
                }
                entry.last_seen = now;
                entry.clone()
            }
            None => {
                let mut session = self.restore(&id, key, now)?;
                session.last_seen = now;
                self.inner.insert(id, session.clone());
                session
            }
        };

        if elapsed(session.persisted_seen, now) >= PERSIST_TOUCH_EVERY {
            self.touch_record(&id, now);
            if let Some(mut entry) = self.inner.get_mut(&id) {
                entry.persisted_seen = now;
            }
        }
        Some(session)
    }

    /// End the session a cookie names (Lock): memory and record both go.
    pub fn drop(&self, cookie: &str) {
        let id = cookie.split_once('.').map_or(cookie, |(id, _)| id);
        if let Ok(id) = Uuid::parse_str(id) {
            self.forget(&id);
        }
    }

    /// Evict everything past either TTL, in memory and on disk. Cheap enough for
    /// a periodic task. Unreadable records are removed too.
    pub fn sweep_expired(&self) {
        let now = SystemTime::now();
        self.inner
            .retain(|_, session| !is_expired(session.created_at, session.last_seen, now));
        let Ok(entries) = fs::read_dir(self.dir.as_path()) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let keep = read_record(&path).is_some_and(|record| {
                !is_expired(
                    from_unix(record.created_at),
                    from_unix(record.last_seen),
                    now,
                )
            });
            if !keep {
                let _ = fs::remove_file(&path);
            }
        }
    }

    fn record_path(&self, id: &Uuid) -> PathBuf {
        let hash = Sha256::digest(id.as_bytes());
        let name: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        self.dir.join(format!("{name}.toml"))
    }

    fn forget(&self, id: &Uuid) {
        self.inner.remove(id);
        let _ = fs::remove_file(self.record_path(id));
    }

    fn write_new_record(
        &self,
        id: &Uuid,
        identity: &x25519::Identity,
        passphrase: &SecretString,
        user_uuid: Uuid,
        now: SystemTime,
    ) -> std::io::Result<()> {
        let sealed = age::encrypt(&identity.to_public(), passphrase.expose_secret().as_bytes())
            .map_err(std::io::Error::other)?;
        let record = SessionRecord {
            user_uuid,
            created_at: to_unix(now),
            last_seen: to_unix(now),
            sealed: BASE64.encode(sealed),
        };
        self.write_record(id, &record)
    }

    fn write_record(&self, id: &Uuid, record: &SessionRecord) -> std::io::Result<()> {
        ensure_private_dir(self.dir.as_path())?;
        let text = toml::to_string(record).map_err(std::io::Error::other)?;
        write_atomic(&self.record_path(id), text.as_bytes())
    }

    /// Rebuild a session from its record, if the cookie's key opens it. A
    /// record that is unreadable or expired is deleted; one the key doesn't open
    /// is left alone (a wrong cookie must not destroy someone's session).
    fn restore(&self, id: &Uuid, key: &str, now: SystemTime) -> Option<Session> {
        let path = self.record_path(id);
        if !path.exists() {
            return None;
        }
        let Some(record) = read_record(&path) else {
            let _ = fs::remove_file(&path);
            return None;
        };
        let created_at = from_unix(record.created_at);
        let last_seen = from_unix(record.last_seen);
        if is_expired(created_at, last_seen, now) {
            let _ = fs::remove_file(&path);
            return None;
        }
        let identity: x25519::Identity = key.parse().ok()?;
        let sealed = BASE64.decode(record.sealed.as_bytes()).ok()?;
        let plaintext = age::decrypt(&identity, &sealed).ok()?;
        let passphrase = String::from_utf8(plaintext).ok()?;
        Some(Session {
            passphrase: SecretString::from(passphrase),
            user_uuid: record.user_uuid,
            last_seen,
            created_at,
            key_digest: digest(key),
            persisted_seen: last_seen,
        })
    }

    fn touch_record(&self, id: &Uuid, now: SystemTime) {
        let path = self.record_path(id);
        if let Some(mut record) = read_record(&path) {
            record.last_seen = to_unix(now);
            if let Err(e) = self.write_record(id, &record) {
                tracing::warn!("session record not refreshed: {e}");
            }
        }
    }
}

fn read_record(path: &Path) -> Option<SessionRecord> {
    toml::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// The sessions directory holds sealed passphrases; keep it owner-only.
fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn digest(key: &str) -> [u8; 32] {
    Sha256::digest(key.as_bytes()).into()
}

fn elapsed(since: SystemTime, now: SystemTime) -> Duration {
    now.duration_since(since).unwrap_or(Duration::ZERO)
}

fn is_expired(created_at: SystemTime, last_seen: SystemTime, now: SystemTime) -> bool {
    elapsed(last_seen, now) > SESSION_IDLE_TTL || elapsed(created_at, now) > SESSION_ABSOLUTE_TTL
}

fn to_unix(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn from_unix(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn secret(s: &str) -> SecretString {
        SecretString::from(s.to_string())
    }

    fn store() -> (TempDir, SessionStore) {
        let dir = TempDir::new().expect("tempdir");
        let store = SessionStore::new(dir.path().join(SESSIONS_DIRNAME));
        (dir, store)
    }

    fn id_of(cookie: &str) -> Uuid {
        Uuid::parse_str(cookie.split_once('.').expect("id.key").0).expect("uuid")
    }

    fn records(store: &SessionStore) -> Vec<PathBuf> {
        fs::read_dir(store.dir.as_path())
            .map(|entries| entries.flatten().map(|e| e.path()).collect())
            .unwrap_or_default()
    }

    /// Rewrite a record's timestamps, as if it had been written long ago.
    fn age_record(store: &SessionStore, cookie: &str, created_ago: Duration, seen_ago: Duration) {
        let path = store.record_path(&id_of(cookie));
        let mut record = read_record(&path).expect("record");
        let now = SystemTime::now();
        record.created_at = to_unix(now - created_ago);
        record.last_seen = to_unix(now - seen_ago);
        fs::write(&path, toml::to_string(&record).unwrap()).unwrap();
    }

    #[test]
    fn create_returns_unique_cookies_with_a_secret_key() {
        let (_dir, store) = store();
        let a = store.create(secret("one"), Uuid::new_v4());
        let b = store.create(secret("two"), Uuid::new_v4());
        assert_ne!(a, b);
        assert!(a.split_once('.').unwrap().1.starts_with("AGE-SECRET-KEY-1"));
    }

    #[test]
    fn resolve_returns_stored_session() {
        let (_dir, store) = store();
        let user = Uuid::new_v4();
        let cookie = store.create(secret("mine"), user);
        let session = store.resolve(&cookie).expect("present");
        assert_eq!(session.passphrase.expose_secret(), "mine");
        assert_eq!(session.user_uuid, user);
    }

    #[test]
    fn resolve_rejects_unknown_and_malformed_cookies() {
        let (_dir, store) = store();
        let cookie = store.create(secret("mine"), Uuid::new_v4());
        let (_, key) = cookie.split_once('.').unwrap();
        assert!(store
            .resolve(&format!("{}.{key}", Uuid::new_v4()))
            .is_none());
        assert!(store.resolve("not-a-cookie").is_none());
        assert!(
            store.resolve(&id_of(&cookie).to_string()).is_none(),
            "id alone is not enough"
        );
    }

    #[test]
    fn resolve_rejects_the_right_id_with_the_wrong_key() {
        let (_dir, store) = store();
        let cookie = store.create(secret("mine"), Uuid::new_v4());
        let other = x25519::Identity::generate().to_string();
        let forged = format!("{}.{}", id_of(&cookie), other.expose_secret());
        assert!(store.resolve(&forged).is_none(), "in memory");

        let restarted = SessionStore::new(store.dir.as_path());
        assert!(restarted.resolve(&forged).is_none(), "from disk");
        assert!(
            restarted.resolve(&cookie).is_some(),
            "a wrong key must not destroy the real session"
        );
    }

    #[test]
    fn a_session_survives_a_restart() {
        let (_dir, store) = store();
        let user = Uuid::new_v4();
        let cookie = store.create(secret("kept across deploys"), user);

        let restarted = SessionStore::new(store.dir.as_path());
        let session = restarted.resolve(&cookie).expect("restored from disk");
        assert_eq!(session.passphrase.expose_secret(), "kept across deploys");
        assert_eq!(session.user_uuid, user);
        assert!(
            restarted.inner.contains_key(&id_of(&cookie)),
            "cached again"
        );
    }

    #[test]
    fn the_record_holds_no_plaintext_and_is_owner_only() {
        let (_dir, store) = store();
        let cookie = store.create(secret("correct horse battery"), Uuid::new_v4());
        let files = records(&store);
        assert_eq!(files.len(), 1);
        let text = fs::read_to_string(&files[0]).unwrap();
        assert!(!text.contains("correct horse battery"));
        assert!(
            !text.contains(&id_of(&cookie).to_string()),
            "the id is hashed"
        );
        assert!(!text.contains(cookie.split_once('.').unwrap().1));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(store.dir.as_path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }

    #[test]
    fn drop_ends_the_session_in_memory_and_on_disk() {
        let (_dir, store) = store();
        let cookie = store.create(secret("one"), Uuid::new_v4());
        store.drop(&cookie);
        assert!(store.resolve(&cookie).is_none());
        assert!(records(&store).is_empty());
        let restarted = SessionStore::new(store.dir.as_path());
        assert!(
            restarted.resolve(&cookie).is_none(),
            "lock outlives a restart"
        );
    }

    #[test]
    fn drop_accepts_a_bare_id_and_ignores_garbage() {
        let (_dir, store) = store();
        let cookie = store.create(secret("one"), Uuid::new_v4());
        store.drop("garbage");
        store.drop(&id_of(&cookie).to_string());
        assert!(store.resolve(&cookie).is_none());
    }

    #[test]
    fn store_clones_share_state() {
        let (_dir, a) = store();
        let b = a.clone();
        let cookie = a.create(secret("shared"), Uuid::new_v4());
        assert!(b.resolve(&cookie).is_some());
    }

    #[test]
    fn idle_expired_session_is_evicted_on_resolve() {
        let (_dir, store) = store();
        let cookie = store.create(secret("stale"), Uuid::new_v4());
        store
            .inner
            .get_mut(&id_of(&cookie))
            .expect("present")
            .last_seen = SystemTime::now() - SESSION_IDLE_TTL - Duration::from_secs(1);
        assert!(store.resolve(&cookie).is_none());
        assert!(
            store.inner.get(&id_of(&cookie)).is_none(),
            "evicted, not hidden"
        );
        assert!(records(&store).is_empty(), "record deleted too");
    }

    #[test]
    fn absolutely_capped_session_is_evicted_even_when_recently_seen() {
        let (_dir, store) = store();
        let cookie = store.create(secret("old"), Uuid::new_v4());
        {
            let mut entry = store.inner.get_mut(&id_of(&cookie)).expect("present");
            entry.last_seen = SystemTime::now();
            entry.created_at = SystemTime::now() - SESSION_ABSOLUTE_TTL - Duration::from_secs(1);
        }
        assert!(store.resolve(&cookie).is_none());
        assert!(store.inner.get(&id_of(&cookie)).is_none());
    }

    #[test]
    fn an_expired_record_is_not_restored_and_is_deleted() {
        let (_dir, store) = store();
        let idle = store.create(secret("idle"), Uuid::new_v4());
        let capped = store.create(secret("capped"), Uuid::new_v4());
        age_record(
            &store,
            &idle,
            Duration::from_secs(60),
            SESSION_IDLE_TTL + Duration::from_secs(60),
        );
        age_record(
            &store,
            &capped,
            SESSION_ABSOLUTE_TTL + Duration::from_secs(60),
            Duration::ZERO,
        );

        let restarted = SessionStore::new(store.dir.as_path());
        assert!(restarted.resolve(&idle).is_none());
        assert!(restarted.resolve(&capped).is_none());
        assert!(records(&store).is_empty());
    }

    #[test]
    fn an_unreadable_record_is_deleted() {
        let (_dir, store) = store();
        let cookie = store.create(secret("one"), Uuid::new_v4());
        fs::write(store.record_path(&id_of(&cookie)), "not toml = [").unwrap();
        let restarted = SessionStore::new(store.dir.as_path());
        assert!(restarted.resolve(&cookie).is_none());
        assert!(records(&store).is_empty());
    }

    #[test]
    fn a_tampered_record_does_not_open() {
        let (_dir, store) = store();
        let cookie = store.create(secret("one"), Uuid::new_v4());
        let path = store.record_path(&id_of(&cookie));
        let mut record = read_record(&path).unwrap();
        let mut sealed = BASE64.decode(record.sealed.as_bytes()).unwrap();
        let last = sealed.len() - 1;
        sealed[last] ^= 0x01;
        record.sealed = BASE64.encode(sealed);
        fs::write(&path, toml::to_string(&record).unwrap()).unwrap();

        let restarted = SessionStore::new(store.dir.as_path());
        assert!(restarted.resolve(&cookie).is_none());
    }

    #[test]
    fn a_resolve_refreshes_a_stale_record() {
        let (_dir, store) = store();
        let cookie = store.create(secret("one"), Uuid::new_v4());
        age_record(
            &store,
            &cookie,
            Duration::from_secs(3 * 3600),
            Duration::from_secs(2 * 3600),
        );
        store.inner.get_mut(&id_of(&cookie)).unwrap().persisted_seen =
            SystemTime::now() - Duration::from_secs(2 * 3600);

        assert!(store.resolve(&cookie).is_some());
        let record = read_record(&store.record_path(&id_of(&cookie))).unwrap();
        assert!(
            to_unix(SystemTime::now()) - record.last_seen < 60,
            "last_seen rewritten"
        );
    }

    #[test]
    fn a_restore_slides_the_idle_window_on_disk() {
        let (_dir, store) = store();
        let cookie = store.create(secret("one"), Uuid::new_v4());
        age_record(
            &store,
            &cookie,
            Duration::from_secs(3 * 86400),
            Duration::from_secs(2 * 86400),
        );

        let restarted = SessionStore::new(store.dir.as_path());
        assert!(restarted.resolve(&cookie).is_some());
        let record = read_record(&restarted.record_path(&id_of(&cookie))).unwrap();
        assert!(to_unix(SystemTime::now()) - record.last_seen < 60);
    }

    #[test]
    fn an_unwritable_dir_still_gives_a_memory_only_session() {
        let dir = TempDir::new().unwrap();
        let blocker = dir.path().join("file");
        fs::write(&blocker, "not a dir").unwrap();
        let store = SessionStore::new(blocker.join(SESSIONS_DIRNAME));
        let cookie = store.create(secret("one"), Uuid::new_v4());
        assert!(store.resolve(&cookie).is_some());
    }

    #[test]
    fn sweep_evicts_expired_sessions_and_records() {
        let (_dir, store) = store();
        let fresh = store.create(secret("fresh"), Uuid::new_v4());
        let idle = store.create(secret("idle"), Uuid::new_v4());
        let capped = store.create(secret("capped"), Uuid::new_v4());
        store.inner.get_mut(&id_of(&idle)).unwrap().last_seen =
            SystemTime::now() - SESSION_IDLE_TTL - Duration::from_secs(1);
        {
            let mut entry = store.inner.get_mut(&id_of(&capped)).unwrap();
            entry.created_at = SystemTime::now() - SESSION_ABSOLUTE_TTL - Duration::from_secs(1);
        }
        age_record(
            &store,
            &idle,
            Duration::from_secs(60),
            SESSION_IDLE_TTL + Duration::from_secs(60),
        );
        age_record(
            &store,
            &capped,
            SESSION_ABSOLUTE_TTL + Duration::from_secs(60),
            Duration::ZERO,
        );
        fs::write(store.dir.join("junk.toml"), "nope").unwrap();
        fs::write(store.dir.join("notes.txt"), "left alone").unwrap();

        store.sweep_expired();
        assert!(store.inner.get(&id_of(&fresh)).is_some());
        assert!(store.inner.get(&id_of(&idle)).is_none());
        assert!(store.inner.get(&id_of(&capped)).is_none());
        let mut left: Vec<_> = records(&store)
            .into_iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left.len(), 2, "fresh record + the non-toml file: {left:?}");
        assert!(left.contains(&"notes.txt".to_string()));
    }

    #[test]
    fn sweep_without_a_dir_is_a_noop() {
        let (_dir, store) = store();
        store.sweep_expired();
    }
}
