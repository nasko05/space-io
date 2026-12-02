import { useEffect, useId, useState } from 'react';
import { api, HistoryEntry } from '../../api/client';
import { Branch, Close, Commit } from '../icons/Icon';
import { Dialog } from '../Dialog/Dialog';
import styles from './HistoryPanel.module.css';

interface Props {
  open: boolean;
  path: string | null;
  /** Bumped by the parent after a new checkpoint so the list reloads to show
   *  it without the user reopening the panel. */
  reloadToken?: number;
  onClose: () => void;
  /** Called after a successful rollback so the parent can reload the file
   *  and refresh the tree. Without this the rail / Today list would still
   *  show the pre-rollback excerpt until the next manual refresh. */
  onRollback?: (path: string, commit: string) => Promise<void>;
}

export function HistoryPanel({ open, path, reloadToken, onClose, onRollback }: Props) {
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [restoring, setRestoring] = useState<string | null>(null);
  /** The version whose inline "Restore?" confirmation is showing. */
  const [confirming, setConfirming] = useState<string | null>(null);
  const titleId = useId();

  async function restore(commit: string) {
    if (!path || !onRollback || restoring) { return; }
    setConfirming(null);
    setRestoring(commit);
    setError(null);
    try {
      await onRollback(path, commit);
      const { entries } = await api.history(path);
      setEntries(entries);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'rollback failed');
    } finally {
      setRestoring(null);
    }
  }

  useEffect(() => {
    if (!open || !path) { return; }
    let cancelled = false;
    setBusy(true);
    setError(null);
    api
      .history(path)
      .then(({ entries }) => {
        if (!cancelled) { setEntries(entries); }
      })
      .catch((err) => {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : 'failed to load history');
          setEntries([]);
        }
      })
      .finally(() => {
        if (!cancelled) { setBusy(false); }
      });
    return () => {
      cancelled = true;
    };
  }, [open, path, reloadToken]);

  if (!open) { return null; }

  return (
    <Dialog
      variant="sheet"
      onClose={onClose}
      labelledBy={titleId}
      scrimClassName={styles.scrim}
      panelClassName={styles.panel}
    >
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          <Branch size={16} aria-hidden /> Version history
        </h2>
        <button type="button" className={styles.close} onClick={onClose} aria-label="Close version history" title="Close (Esc)">
          <Close size={16} />
        </button>
      </div>
      <p className={styles.intro}>
        Every save is kept. Restoring adds a new version on top, so nothing is lost.
        {path && <span className={styles.path}>{path}</span>}
      </p>
      <div className={styles.body}>
        {busy && <div className={styles.empty}>Loading…</div>}
        {error && <div className={styles.error}>{error}</div>}
        {!busy && !error && entries.length === 0 && (
          <div className={styles.empty}>
            <em>No checkpoints yet.</em>
          </div>
        )}
        <ol className={styles.list}>
          {entries.map((entry, i) => (
            <li key={entry.commit} className={styles.entry}>
              <span className={styles.dot}>
                <Commit size={12} />
              </span>
              <div className={styles.entryBody}>
                <div className={styles.entryMessage}>{entry.message || '(no message)'}</div>
                <div className={styles.entryMeta}>
                  <span className={styles.entryAuthor}>{entry.author}</span>
                  <span>·</span>
                  <span>{formatWhen(entry.when)}</span>
                  <span>·</span>
                  <span className={styles.entryHash}>{entry.commit.slice(0, 7)}</span>
                  {i === 0 && <span className={styles.entryHead}>HEAD</span>}
                </div>
              </div>
              {i !== 0 && onRollback && confirming !== entry.commit && (
                <button
                  type="button"
                  className={styles.restoreBtn}
                  onClick={() => setConfirming(entry.commit)}
                  disabled={restoring !== null}
                  aria-label={`Restore version ${entry.commit.slice(0, 7)}`}
                >
                  {restoring === entry.commit ? 'Restoring…' : 'Restore'}
                </button>
              )}
              {confirming === entry.commit && (
                <div className={styles.confirm} role="group" aria-label={`Restore version ${entry.commit.slice(0, 7)}?`}>
                  <span>Restore this version?</span>
                  <button type="button" className={styles.confirmYes} onClick={() => void restore(entry.commit)} autoFocus>
                    Restore
                  </button>
                  <button type="button" className={styles.confirmNo} onClick={() => setConfirming(null)}>
                    Cancel
                  </button>
                </div>
              )}
            </li>
          ))}
        </ol>
      </div>
    </Dialog>
  );
}

function formatWhen(iso: string): string {
  if (!iso) { return ''; }
  const date = new Date(iso);
  if (isNaN(date.getTime())) { return iso; }
  const now = new Date();
  const diff = (now.getTime() - date.getTime()) / 1000;
  if (diff < 60) { return 'just now'; }
  if (diff < 3600) { return `${Math.round(diff / 60)} min ago`; }
  if (diff < 86400) { return `${Math.round(diff / 3600)}h ago`; }
  if (diff < 86400 * 7) { return `${Math.round(diff / 86400)}d ago`; }
  return date.toLocaleString(undefined, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
}
