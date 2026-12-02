import { useEffect, useRef } from 'react';

/** History-state key marking an entry pushed for an open overlay. */
const KEY = 'spaceioOverlay';

interface Entry {
  /** History depth of this overlay's entry; 0 until it has been pushed. */
  depth: number;
  /** Its entry was already popped by Back, so closing must not pop again. */
  popped: boolean;
  /** Unmounted before its entry was pushed. */
  cancelled: boolean;
  close: () => void;
}

/** Overlays holding a history entry, outermost first. */
const open: Entry[] = [];
/** `history.back()` calls of ours whose popstate hasn't arrived yet. */
let pendingPops = 0;
/** Pushes held until those pops land, so a new entry isn't the one popped. */
const waiting: Entry[] = [];
let listening = false;

function depthOf(state: unknown): number {
  if (typeof state !== 'object' || state === null) return 0;
  const depth = (state as Record<string, unknown>)[KEY];
  return typeof depth === 'number' ? depth : 0;
}

function push(entry: Entry): void {
  if (entry.cancelled) return;
  if (pendingPops > 0) {
    waiting.push(entry);
    return;
  }
  entry.depth = depthOf(window.history.state) + 1;
  window.history.pushState({ [KEY]: entry.depth }, '');
  open.push(entry);
}

function onPopState(event: PopStateEvent): void {
  if (pendingPops > 0) {
    // The pop an overlay's own close asked for. Its entry already left `open`.
    pendingPops -= 1;
    if (pendingPops === 0) waiting.splice(0).forEach(push);
    return;
  }
  // Back (or Forward) moved history: close every overlay deeper than where it
  // now stands, innermost first.
  const depth = depthOf(event.state);
  for (const entry of [...open].reverse()) {
    if (entry.depth > depth) {
      entry.popped = true;
      open.splice(open.indexOf(entry), 1);
      entry.close();
    }
  }
}

/**
 * While the calling overlay is mounted, the browser's Back button (or a phone's
 * back gesture) closes it instead of leaving the app.
 *
 * On mount it pushes a history entry; Back pops it and calls `onClose`. When
 * the overlay closes any other way (a button, Escape, picking a result) it
 * pops its entry again, so history doesn't fill with dead steps; an overlay
 * opened meanwhile waits for that pop before pushing its own. The push also
 * waits a tick so React StrictMode's mount → unmount → mount leaves no extra
 * entry behind.
 */
export function useBackToClose(onClose: () => void): void {
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    if (!listening) {
      window.addEventListener('popstate', onPopState);
      listening = true;
    }
    const entry: Entry = { depth: 0, popped: false, cancelled: false, close: () => onCloseRef.current() };
    const timer = window.setTimeout(() => push(entry), 0);

    return () => {
      window.clearTimeout(timer);
      entry.cancelled = true;
      const index = open.indexOf(entry);
      if (index < 0) return;
      open.splice(index, 1);
      if (!entry.popped && depthOf(window.history.state) === entry.depth) {
        pendingPops += 1;
        window.history.back();
      }
    };
  }, []);
}
