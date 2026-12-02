import { ReactNode } from 'react';
import { WindowChrome } from '../WindowChrome/WindowChrome';
import { Lock, Moon, Sun } from '../icons/Icon';
import styles from './SpaceShell.module.css';

interface Props {
  children: ReactNode;
  /** What the page is doing ("reading", "editing", a file kind) — shown as status. */
  mode?: string;
  theme?: 'light' | 'dark';
  onLock?: () => void;
  onToggleTheme?: () => void;
}

export function SpaceShell({
  children,
  mode = 'reading',
  theme = 'light',
  onLock,
  onToggleTheme,
}: Props) {
  const themeLabel = theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme';
  return (
    <div className={styles.root}>
      <WindowChrome
        title="SpaceIO"
        right={
          <>
            <span className={styles.mode}>{mode}</span>
            <button
              type="button"
              className={styles.iconBtn}
              onClick={onToggleTheme}
              aria-label={themeLabel}
              title={themeLabel}
            >
              {theme === 'dark' ? <Moon size={16} /> : <Sun size={16} />}
            </button>
            {onLock && (
              <button type="button" className={styles.lockBtn} onClick={onLock}>
                <Lock size={14} aria-hidden />
                Lock
              </button>
            )}
          </>
        }
      />
      {children}
    </div>
  );
}
