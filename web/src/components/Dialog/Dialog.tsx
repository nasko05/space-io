import { FormEvent, MouseEvent, ReactNode, RefObject, useRef } from 'react';
import { useBackToClose } from '../../lib/useBackToClose';
import { useFocusTrap } from '../../lib/useFocusTrap';
import styles from './Dialog.module.css';

interface Props {
  onClose: () => void;
  children: ReactNode;
  /** id of the element that names the dialog (its title). */
  labelledBy?: string;
  /** Accessible name when there is no visible title. */
  label?: string;
  describedBy?: string;
  /** 'center' (default) or 'sheet' — a full-height panel on the right. */
  variant?: 'center' | 'sheet';
  /** Override the scrim / panel styling (each modal keeps its own look). */
  scrimClassName?: string;
  panelClassName?: string;
  /** Render the panel as a form submitting through this handler. */
  onSubmit?: (event: FormEvent) => void;
  initialFocus?: RefObject<HTMLElement | null>;
  /** Clicking the scrim closes the dialog. Default true. */
  closeOnScrim?: boolean;
}

/**
 * Accessible modal: role="dialog" + aria-modal, focus moved in and trapped,
 * Escape, scrim click and the browser's Back close it, and focus returns to the
 * opener.
 */
export function Dialog({
  onClose,
  children,
  labelledBy,
  label,
  describedBy,
  variant = 'center',
  scrimClassName,
  panelClassName,
  onSubmit,
  initialFocus,
  closeOnScrim = true,
}: Props) {
  const panelRef = useRef<HTMLElement | null>(null);
  useFocusTrap(panelRef, { onEscape: onClose, initialFocus });
  useBackToClose(onClose);

  const onScrimMouseDown = (event: MouseEvent<HTMLDivElement>) => {
    if (closeOnScrim && event.target === event.currentTarget) onClose();
  };

  const panelProps = {
    ref: (node: HTMLElement | null) => {
      panelRef.current = node;
    },
    role: 'dialog',
    'aria-modal': true,
    'aria-labelledby': labelledBy,
    'aria-label': labelledBy ? undefined : label,
    'aria-describedby': describedBy,
    tabIndex: -1,
    className: panelClassName ?? (variant === 'sheet' ? styles.sheet : styles.panel),
  } as const;

  return (
    <div
      className={scrimClassName ?? (variant === 'sheet' ? styles.sheetScrim : styles.scrim)}
      onMouseDown={onScrimMouseDown}
    >
      {onSubmit ? (
        <form {...panelProps} onSubmit={onSubmit}>
          {children}
        </form>
      ) : (
        <div {...panelProps}>{children}</div>
      )}
    </div>
  );
}
