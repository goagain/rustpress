import { useEffect, useState } from 'react';
import { Link, useLocation } from 'react-router-dom';
import { api } from '../../services/api';
import type { AuthorizationInfo } from '../../types';

/** Where the user decides whether an app gets access */
export function AuthorizePage() {
  const { search } = useLocation();
  const [info, setInfo] = useState<AuthorizationInfo | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setInfo(null);
    setError('');
    api
      .getAuthorization(search)
      .then(setInfo)
      .catch((err) => setError(err instanceof Error ? err.message : 'Failed to load the request'));
  }, [search]);

  const decide = async (approve: boolean) => {
    setBusy(true);
    setError('');
    try {
      window.location.assign(await api.decideAuthorization(search, approve));
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Something went wrong');
      setBusy(false);
    }
  };

  return (
    <main className="min-h-screen flex items-center justify-center bg-gray-50 p-4">
      <div className="w-full max-w-md bg-white rounded-lg shadow p-6">
        {error && (
          <div role="alert" className="p-3 bg-red-50 border border-red-200 text-red-700 rounded">
            {error}
          </div>
        )}
        {error && !info && (
          <p className="mt-4 text-sm">
            <Link to="/settings/access" className="text-orange-700 hover:underline">
              Manage apps
            </Link>
          </p>
        )}
        {!error && !info && <p className="text-gray-500">Loading...</p>}
        {info && (
          <>
            <h1 className="text-xl font-semibold text-gray-900 break-words">
              Give {info.app} access to this site?
            </h1>
            {info.publisher && (
              <p className="mt-2 text-sm text-gray-600 break-words">
                This app is described by <strong>{info.publisher}</strong>.
              </p>
            )}
            <p className="mt-4 text-sm text-gray-700">It will be able to:</p>
            <ul className="mt-2 list-disc pl-5 space-y-1 text-gray-900">
              {info.scopes.map((scope) => (
                <li key={scope.id}>{scope.description}</li>
              ))}
            </ul>
            <p className="mt-4 text-sm text-gray-600">
              It acts as {info.username} for {info.valid_days} days. You can revoke this at any time
              under Settings, API access.
            </p>
            <p className="mt-2 text-sm text-gray-600 break-words">
              You will continue at <strong>{info.destination}</strong>
              {info.local && ', a program on this computer'}.
            </p>
            {info.local && info.publisher && (
              <p className="mt-2 p-3 bg-yellow-50 border border-yellow-200 rounded text-sm text-yellow-900">
                Only continue if you just started this connection yourself. Another program on this
                computer could use the same name.
              </p>
            )}
            <div className="mt-6 flex gap-3">
              <button
                onClick={() => decide(true)}
                disabled={busy}
                className="px-4 py-2 rounded-md bg-orange-600 text-white text-sm font-medium hover:bg-orange-700 disabled:opacity-50"
              >
                Give access
              </button>
              <button
                onClick={() => decide(false)}
                disabled={busy}
                className="px-4 py-2 rounded-md bg-white border border-gray-300 text-gray-700 text-sm font-medium hover:bg-gray-50 disabled:opacity-50"
              >
                Cancel
              </button>
            </div>
          </>
        )}
      </div>
    </main>
  );
}
