import { useCallback, useState } from 'react';
import { api } from '../../api/client';
import { ssoProvision, unlockWithPasskey } from '../../lib/passkey';
import styles from './Screens.module.css';

/** Full URL of the co-hosted cloud drive (empty when the editor runs alone). */
const DRIVE_URL = (import.meta.env.VITE_DRIVE_URL as string | undefined) ?? '';

export function LoadingScreen() {
  return (
    <div className={styles.screen} role="status" aria-live="polite">
      <p className={styles.loading}>Opening the door…</p>
    </div>
  );
}

/** Plug-in entry screen for a visitor who isn't signed into the drive yet. The
 *  drive owns login and it's passkey-only, so there's no email/passphrase form
 *  here — just a route to the drive's passkey sign-in, after which the SSO
 *  cookie brings them straight to the one-tap unlock. */
export function DriveSignInScreen() {
  return (
    <main className={styles.screen}>
      <div className={styles.card}>
        <p className={styles.eyebrow}>My Space</p>
        <h1 className={styles.title}>Sign in to open your space.</h1>
        <p className={styles.lede}>Use your passkey — no email, no password.</p>
        <a className={styles.primary} href={DRIVE_URL}>
          Sign in with your passkey
        </a>
      </div>
    </main>
  );
}

/** Plug-in entry screen: the visitor is signed into the drive but the editor
 *  session is locked. One tap provisions (first time) or unlocks the encrypted
 *  space via the passkey's PRF secret — the user never types a passphrase. */
export function SsoScreen({ email, onUnlocked }: { email: string | null; onUnlocked: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const open = useCallback(async () => {
    if (busy) { return; }
    setBusy(true);
    setError(null);
    try {
      const space = await api.ssoSpace();
      if (space.exists && space.passkey) {
        const passphrase = await unlockWithPasskey({
          credentialIdB64: space.passkey.credential_id_b64,
          prfSaltB64: space.passkey.prf_salt_b64,
          wrappedPassphraseB64: space.passkey.wrapped_passphrase_b64,
        });
        await api.ssoUnlock(passphrase);
      } else {
        const provisioned = await ssoProvision();
        await api.ssoProvision({
          passphrase: provisioned.passphrase,
          credential_id_b64: provisioned.credentialIdB64,
          prf_salt_b64: provisioned.prfSaltB64,
          wrapped_passphrase_b64: provisioned.wrappedPassphraseB64,
        });
      }
      onUnlocked();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not open your space.');
      setBusy(false);
    }
  }, [busy, onUnlocked]);

  return (
    <main className={styles.screen}>
      <div className={styles.card}>
        <p className={styles.eyebrow}>My Space</p>
        <h1 className={styles.title}>{email ? `Welcome, ${email}.` : 'Welcome back.'}</h1>
        <p className={styles.lede}>Unlock your encrypted space with your passkey.</p>
        <button type="button" className={styles.primary} onClick={open} disabled={busy}>
          {busy ? 'Waiting for your passkey…' : 'Open My Space'}
        </button>
        {error && (
          <p className={styles.error} role="alert">
            {error}
          </p>
        )}
        {DRIVE_URL && (
          <a className={styles.back} href={DRIVE_URL}>
            ← Back to the cloud drive
          </a>
        )}
      </div>
    </main>
  );
}

export function FatalScreen({ message }: { message: string }) {
  return (
    <main className={styles.screen}>
      <div className={styles.card}>
        <p className={styles.eyebrow}>A small problem</p>
        <h1 className={styles.title} role="alert">
          {message}
        </h1>
      </div>
    </main>
  );
}
