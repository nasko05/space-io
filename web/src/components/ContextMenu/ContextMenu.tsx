import { ReactNode, useEffect, useLayoutEffect, useRef, useState } from 'react';
import styles from './ContextMenu.module.css';

export interface MenuItem {
  label: string;
  icon?: ReactNode;
  onClick: () => void;
  destructive?: boolean;
  disabled?: boolean;
  divider?: boolean;
}

interface Props {
  open: boolean;
  /** Viewport coords of the trigger (usually the mouse event). */
  x: number;
  y: number;
  items: MenuItem[];
  onClose: () => void;
  /** Accessible name, e.g. "Actions for Lisbon, day three". */
  label?: string;
}

/** Generic item menu (right-click or a ⋯ button). Positions itself at (x, y),
 * flips to fit the viewport, and closes on outside click / Escape / Tab /
 * item activation. Keyboard: focus starts on the first item, ↑/↓/Home/End
 * move, and focus returns to the opener on close. */
export function ContextMenu({ open, x, y, items, onClose, label }: Props) {
  const ref = useRef<HTMLDivElement | null>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const [coords, setCoords] = useState({ left: x, top: y });

  const menuItems = () =>
    Array.from(ref.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)') ?? []);

  // Move focus in when the menu opens; hand it back to the opener when it closes.
  useEffect(() => {
    if (!open) {
      return;
    }
    openerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    menuItems()[0]?.focus();
    return () => {
      const opener = openerRef.current;
      if (opener && opener.isConnected) {
        opener.focus();
      }
    };
  }, [open]);

  function onMenuKeyDown(event: React.KeyboardEvent<HTMLDivElement>) {
    const list = menuItems();
    if (list.length === 0) {
      return;
    }
    const index = list.indexOf(document.activeElement as HTMLButtonElement);
    let next: number | null = null;
    if (event.key === 'ArrowDown') {
      next = index < 0 || index === list.length - 1 ? 0 : index + 1;
    } else if (event.key === 'ArrowUp') {
      next = index <= 0 ? list.length - 1 : index - 1;
    } else if (event.key === 'Home') {
      next = 0;
    } else if (event.key === 'End') {
      next = list.length - 1;
    } else if (event.key === 'Tab') {
      event.preventDefault();
      onClose();
      return;
    }
    if (next !== null) {
      event.preventDefault();
      list[next].focus();
    }
  }

  useLayoutEffect(() => {
    if (!open) {
      return;
    }
    const element = ref.current;
    if (!element) {
      return;
    }
    const rect = element.getBoundingClientRect();
    const margin = 8;
    let left = x;
    let top = y;
    if (left + rect.width + margin > window.innerWidth) {
      left = Math.max(margin, window.innerWidth - rect.width - margin);
    }
    if (top + rect.height + margin > window.innerHeight) {
      top = Math.max(margin, window.innerHeight - rect.height - margin);
    }
    setCoords({ left, top });
  }, [open, x, y, items.length]);

  useEffect(() => {
    if (!open) {
      return;
    }
    function onDocMouseDown(event: MouseEvent) {
      if (!ref.current) {
        return;
      }
      if (!ref.current.contains(event.target as Node)) {
        onClose();
      }
    }
    function onKey(event: KeyboardEvent) {
      if (event.key === 'Escape') {
        event.preventDefault();
        onClose();
      }
    }
    document.addEventListener('mousedown', onDocMouseDown);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('mousedown', onDocMouseDown);
      document.removeEventListener('keydown', onKey);
    };
  }, [open, onClose]);

  if (!open) {
    return null;
  }

  return (
    <div
      ref={ref}
      className={styles.menu}
      style={{ left: coords.left, top: coords.top }}
      role="menu"
      aria-label={label}
      onKeyDown={onMenuKeyDown}
      onContextMenu={(event) => event.preventDefault()}
    >
      {items.map((item, i) =>
        item.divider ? (
          <div key={`d${i}`} className={styles.divider} role="separator" />
        ) : (
          <button
            key={item.label + i}
            type="button"
            role="menuitem"
            tabIndex={-1}
            disabled={item.disabled}
            className={`${styles.item} ${item.destructive ? styles.destructive : ''}`}
            onClick={() => {
              onClose();
              item.onClick();
            }}
          >
            {item.icon && <span className={styles.icon}>{item.icon}</span>}
            <span className={styles.label}>{item.label}</span>
          </button>
        ),
      )}
    </div>
  );
}
