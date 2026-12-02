import { ChangeEvent, useEffect, useId, useMemo, useRef, useState } from 'react';
import { api, SearchHit } from '../../api/client';
import { Dialog } from '../Dialog/Dialog';
import { Close, Search } from '../icons/Icon';
import styles from './SearchOverlay.module.css';

/** Notes are Markdown files; everything else (PDFs, photos, …) is a file. */
function hitGroup(hit: SearchHit): 'Notes' | 'Files' {
  return /\.md$/i.test(hit.path) ? 'Notes' : 'Files';
}

interface Props {
  open: boolean;
  onClose: () => void;
  onSelect: (path: string) => void;
}

export function SearchOverlay({ open, onClose, onSelect }: Props) {
  const [query, setQuery] = useState('');
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [busy, setBusy] = useState(false);
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const listboxId = useId();
  const optionId = (i: number) => `${listboxId}-option-${i}`;

  useEffect(() => {
    if (open) {
      setQuery('');
      setHits([]);
      setActiveIndex(0);
    }
  }, [open]);

  useEffect(() => {
    if (!open) { return; }
    const trimmed = query.trim();
    if (!trimmed) {
      setHits([]);
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(async () => {
      setBusy(true);
      try {
        const { hits } = await api.search(trimmed);
        if (!cancelled) {
          setHits(hits);
          setActiveIndex(0);
        }
      } catch (err) {
        if (!cancelled) {
          console.error('search failed', err);
          setHits([]);
        }
      } finally {
        if (!cancelled) { setBusy(false); }
      }
    }, 180);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [query, open]);

  // Notes first, then other files; the active index walks this order.
  const ordered = useMemo(
    () => [...hits.filter((hit) => hitGroup(hit) === 'Notes'), ...hits.filter((hit) => hitGroup(hit) === 'Files')],
    [hits],
  );

  function onKey(event: React.KeyboardEvent) {
    if (ordered.length === 0) { return; }
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setActiveIndex((index) => Math.min(ordered.length - 1, index + 1));
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setActiveIndex((index) => Math.max(0, index - 1));
    } else if (event.key === 'Enter') {
      event.preventDefault();
      const hit = ordered[activeIndex];
      if (hit) {
        onSelect(hit.path);
      }
    }
  }

  const highlightPattern = useMemo(() => {
    const tokens = query
      .trim()
      .split(/\s+/)
      .filter((token) => token.length > 0);
    if (tokens.length === 0) { return null; }
    return new RegExp(`(${tokens.map(escapeRegex).join('|')})`, 'gi');
  }, [query]);

  if (!open) { return null; }

  const hasQuery = query.trim().length > 0;
  const groups = (['Notes', 'Files'] as const)
    .map((name) => ({ name, items: ordered.map((hit, index) => ({ hit, index })).filter(({ hit }) => hitGroup(hit) === name) }))
    .filter((group) => group.items.length > 0);
  const status = busy
    ? 'Searching…'
    : hasQuery
      ? `${hits.length} ${hits.length === 1 ? 'match' : 'matches'}`
      : '';

  return (
    <Dialog
      onClose={onClose}
      label="Search"
      initialFocus={inputRef}
      scrimClassName={styles.scrim}
      panelClassName={styles.panel}
    >
      <div className={styles.inputRow}>
        <Search size={18} aria-hidden />
        <input
          ref={inputRef}
          className={styles.input}
          value={query}
          onChange={(event: ChangeEvent<HTMLInputElement>) => setQuery(event.target.value)}
          onKeyDown={onKey}
          placeholder="Search notes, documents and photos…"
          aria-label="Search notes, documents and photos"
          role="combobox"
          aria-expanded={ordered.length > 0}
          aria-controls={listboxId}
          aria-autocomplete="list"
          aria-activedescendant={ordered.length > 0 ? optionId(activeIndex) : undefined}
          spellCheck={false}
          autoComplete="off"
        />
        <button type="button" className={styles.close} onClick={onClose} aria-label="Close search" title="Close (Esc)">
          <span className={styles.closeText} aria-hidden>Close</span>
          <Close size={18} className={styles.closeIcon} aria-hidden />
        </button>
      </div>

      <div className={styles.results}>
        {hasQuery && !busy && hits.length === 0 && (
          <div className={styles.empty}>
            <em>Nothing matches.</em> Try a different word, or write a new note.
          </div>
        )}
        {!hasQuery && (
          <div className={styles.empty}>
            <em>Search across titles, body, and tags.</em>
          </div>
        )}
        <div role="listbox" id={listboxId} aria-label="Results" hidden={ordered.length === 0}>
          {groups.map((group) => (
            <div role="group" key={group.name} aria-labelledby={`${listboxId}-${group.name}`}>
              <div id={`${listboxId}-${group.name}`} className={styles.groupLabel} role="presentation">
                {group.name}
              </div>
              {group.items.map(({ hit, index }) => {
                const title = hit.title ?? hit.path.split('/').pop() ?? hit.path;
                return (
                  <div
                    role="option"
                    id={optionId(index)}
                    aria-selected={index === activeIndex}
                    key={hit.path}
                    className={`${styles.hit} ${index === activeIndex ? styles.hitActive : ''}`}
                    onMouseEnter={() => setActiveIndex(index)}
                    onMouseDown={(event) => event.preventDefault()}
                    onClick={() => onSelect(hit.path)}
                  >
                    <div className={styles.hitTitle}>{highlight(title, highlightPattern)}</div>
                    <div className={styles.hitPath}>{hit.path}</div>
                    <div className={styles.hitSnippet}>{highlight(hit.snippet, highlightPattern)}</div>
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      </div>

      <div className={styles.footer}>
        <span role="status" aria-live="polite">{status}</span>
        <span className={styles.footerHint} aria-hidden>
          <kbd>↑</kbd><kbd>↓</kbd> move · <kbd>↵</kbd> open · <kbd>esc</kbd> close
        </span>
      </div>
    </Dialog>
  );
}

/** Split `text` around the capture group in `pattern`. A capturing group makes
 * `String.split` interleave matches and non-matches, so odd-indexed pieces are
 * the matches to wrap in `<mark>`. */
function highlight(text: string, pattern: RegExp | null): React.ReactNode {
  if (!pattern) { return text; }
  const pieces = text.split(pattern);
  return pieces.map((piece, i) =>
    i % 2 === 1 ? (
      <mark key={i} className={styles.mark}>
        {piece}
      </mark>
    ) : (
      <span key={i}>{piece}</span>
    ),
  );
}

function escapeRegex(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}
