import { ReactNode } from 'react';
import styles from './WindowChrome.module.css';

interface Props {
  title: string;
  right?: ReactNode;
}

/** The thin top bar: app dot, a title, and slot for controls on the right. */
export function WindowChrome({ title, right }: Props) {
  return (
    <header className={styles.chrome}>
      <span className={styles.brandDot} aria-hidden />
      <div className={styles.title}>{title}</div>
      <div className={styles.right}>{right}</div>
    </header>
  );
}
