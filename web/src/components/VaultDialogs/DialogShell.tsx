import { FormEvent, ReactElement, ReactNode, useId } from 'react';
import { Close } from '../icons/Icon';
import { Dialog } from '../Dialog/Dialog';
import styles from './dialog.module.css';

interface Props {
  title: ReactNode;
  subtitle: ReactNode;
  onClose: () => void;
  /** When provided, the panel renders as a `<form>` and submits through this
   *  handler (e.g. RenameDialog's Enter-to-submit). Otherwise it is a plain div. */
  onSubmit?: (event: FormEvent) => void;
  children: ReactNode;
}

/** Shared chrome for the vault dialogs: an accessible modal (Esc, focus trap,
 *  scrim click), the centred panel, and the title/subtitle/close header. Each
 *  dialog supplies its own body and actions as children. */
export function DialogShell({ title, subtitle, onClose, onSubmit, children }: Props): ReactElement {
  const titleId = useId();
  const subtitleId = useId();
  return (
    <Dialog
      onClose={onClose}
      onSubmit={onSubmit}
      labelledBy={titleId}
      describedBy={subtitleId}
      scrimClassName={styles.scrim}
      panelClassName={styles.panel}
    >
      <div className={styles.header}>
        <div>
          <h2 id={titleId} className={styles.title}>
            {title}
          </h2>
          <div id={subtitleId} className={styles.subtitle}>
            {subtitle}
          </div>
        </div>
        <button type="button" className={styles.close} onClick={onClose} aria-label="Close" title="Close (Esc)">
          <Close size={16} />
        </button>
      </div>
      {children}
    </Dialog>
  );
}
