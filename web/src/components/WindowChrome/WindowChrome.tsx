import { ReactNode } from 'react';
import styles from './WindowChrome.module.css';

interface Props {
  title: string;
  right?: ReactNode;
  tone?: 'light' | 'dark';
}

export function WindowChrome({ title, right, tone = 'light' }: Props) {
  return (
    <div className={tone === 'dark' ? styles.chromeDark : styles.chrome}>
      <span className={styles.brandDot} aria-hidden />
      <div className={styles.title}>{title}</div>
      <div className={styles.right}>{right}</div>
    </div>
  );
}
