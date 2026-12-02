import { RefObject, useEffect, useRef } from 'react';

const FOCUSABLE = [
  'a[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  '[tabindex]:not([tabindex="-1"])',
].join(',');

/** Focusable descendants in tab order, skipping hidden subtrees. */
export function focusableWithin(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
    (el) => !el.closest('[hidden], [aria-hidden="true"], [inert]'),
  );
}

interface Options {
  /** Called on Escape (unless a descendant already handled it). */
  onEscape?: () => void;
  /** Element to focus first; defaults to the first focusable, then the container. */
  initialFocus?: RefObject<HTMLElement | null>;
  /** Keep focus inside the container with Tab / Shift+Tab. Default true. */
  trap?: boolean;
}

/**
 * Modal focus management for `container`: moves focus in on mount, keeps Tab
 * inside it, closes on Escape, and gives focus back to whatever opened it on
 * unmount.
 */
export function useFocusTrap(container: RefObject<HTMLElement | null>, { onEscape, initialFocus, trap = true }: Options = {}) {
  // Read the latest callback without re-running the mount effect.
  const onEscapeRef = useRef(onEscape);
  onEscapeRef.current = onEscape;

  useEffect(() => {
    const root = container.current;
    if (!root) return undefined;
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;

    // Respect a child that already took focus (e.g. an autoFocus input).
    if (!root.contains(document.activeElement)) {
      const target = initialFocus?.current ?? focusableWithin(root)[0] ?? root;
      target.focus();
    }

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        if (event.defaultPrevented || !onEscapeRef.current) return;
        event.preventDefault();
        event.stopPropagation();
        onEscapeRef.current();
        return;
      }
      if (event.key !== 'Tab' || !trap) return;
      const items = focusableWithin(root);
      if (items.length === 0) {
        event.preventDefault();
        root.focus();
        return;
      }
      const first = items[0];
      const last = items[items.length - 1];
      const active = document.activeElement;
      if (event.shiftKey && (active === first || !root.contains(active))) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (active === last || !root.contains(active))) {
        event.preventDefault();
        first.focus();
      }
    };

    root.addEventListener('keydown', onKeyDown);
    return () => {
      root.removeEventListener('keydown', onKeyDown);
      if (opener && opener.isConnected) opener.focus();
    };
    // Refs are stable objects, so this runs once per mount: the dialog's
    // lifetime is the trap's lifetime.
  }, [container, initialFocus, trap]);
}
