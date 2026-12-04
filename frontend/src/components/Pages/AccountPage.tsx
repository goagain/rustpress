import { useCallback, useEffect, useState } from 'react';
import { api, hasLoginResult } from '../../services/api';
import type { Identity } from '../../types';

/** Accounts on other sites that the user signs in with */
export function AccountPage() {
  const [identities, setIdentities] = useState<Identity[] | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => setIdentities(await api.getIdentities()), []);

  const run = useCallback(async (action: () => Promise<unknown>) => {
    setBusy(true);
    setError('');
    try {
      await action();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Something went wrong');
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    run(async () => {
      try {
        if (hasLoginResult()) await api.takeLoginResult();
      } finally {
        await load();
      }
    });
  }, [load, run]);

  const connect = (identity: Identity) =>
    run(async () => window.location.assign(await api.connectIdentity(identity.provider)));

  const disconnect = (identity: Identity) => {
    const question = `Disconnect ${identity.label}? You can then only sign in with your password. If you do not have one, ask an administrator first.`;
    if (confirm(question)) {
      run(async () => {
        await api.disconnectIdentity(identity.provider);
        await load();
      });
    }
  };

  return (
    <>
      <h1 className="mb-8 text-3xl font-bold tracking-tight">Account</h1>
      {error && (
        <p role="alert" className="notice-error mb-6">
          {error}
        </p>
      )}
      <h2 className="text-xl font-semibold">Ways to sign in</h2>
      {!identities && !error && <p className="mt-4 text-soft">Loading…</p>}
      {identities?.length === 0 && (
        <p className="mt-4 text-soft">
          You sign in with your password. An administrator can install plugins for other ways.
        </p>
      )}
      {identities && identities.length > 0 && (
        <ul className="mt-4 border-b border-rule">
          {identities.map((identity) => (
            <li
              key={identity.provider}
              className="flex flex-wrap items-center justify-between gap-4 border-t border-rule py-4"
            >
              <div>
                <p className="font-semibold">{identity.label}</p>
                <p className="text-soft">
                  {identity.connected_at ? identity.email || 'Connected' : 'Not connected'}
                  {!identity.available && ' (currently not available)'}
                </p>
              </div>
              {identity.connected_at ? (
                <button onClick={() => disconnect(identity)} disabled={busy} className="btn">
                  Disconnect
                </button>
              ) : (
                <button onClick={() => connect(identity)} disabled={busy} className="btn">
                  Connect
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
