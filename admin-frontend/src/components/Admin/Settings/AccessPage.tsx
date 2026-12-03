import { useCallback, useEffect, useState } from 'react';
import { api } from '../../../services/api';
import type { AccessOverview, ApiTokenInfo } from '../../../types';

const inputClass =
  'mt-1 block w-full rounded-md border border-gray-300 px-3 py-2 text-sm focus:outline-none focus:border-orange-500 focus:ring-1 focus:ring-orange-500';
const primaryClass =
  'px-4 py-2 rounded-md bg-orange-600 text-white text-sm font-medium hover:bg-orange-700 disabled:opacity-50';
const removeClass = 'px-3 py-1.5 rounded-md text-sm text-red-700 hover:bg-red-50 disabled:opacity-50';

const day = (value: string) => new Date(value).toLocaleDateString();

function describeUse(token: ApiTokenInfo): string {
  return [
    `Acts for ${token.username}`,
    token.last_used_at ? `last used ${day(token.last_used_at)}` : 'never used',
    token.expires_at ? `expires ${day(token.expires_at)}` : 'does not expire',
  ].join(', ');
}

export function AccessPage() {
  const [access, setAccess] = useState<AccessOverview | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [newToken, setNewToken] = useState('');
  const [copied, setCopied] = useState(false);

  const [tokenName, setTokenName] = useState('');
  const [scopes, setScopes] = useState<string[]>(['posts:write', 'media:write']);
  const [days, setDays] = useState('90');
  const [appName, setAppName] = useState('');
  const [redirects, setRedirects] = useState('');

  const load = useCallback(async () => {
    try {
      setAccess(await api.getAccess());
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to load API access');
    }
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  const run = async (action: () => Promise<unknown>) => {
    setBusy(true);
    setError('');
    try {
      await action();
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Something went wrong');
    } finally {
      setBusy(false);
    }
  };

  const createToken = (e: React.FormEvent) => {
    e.preventDefault();
    run(async () => {
      setNewToken(await api.createApiToken(tokenName, scopes, days ? Number(days) : null));
      setCopied(false);
      setTokenName('');
    });
  };

  const createApp = (e: React.FormEvent) => {
    e.preventDefault();
    run(async () => {
      await api.createApiApp(appName, redirects.split('\n'));
      setAppName('');
      setRedirects('');
    });
  };

  const revoke = (token: ApiTokenInfo) => {
    if (confirm(`Revoke the access of "${token.name}"? It stops working immediately.`)) {
      run(() => api.deleteApiToken(token.id));
    }
  };

  const tokenRow = (token: ApiTokenInfo) => (
    <li key={token.id} className="py-3 flex items-start justify-between gap-4">
      <div className="min-w-0">
        <p className="font-medium text-gray-900 break-words">{token.name}</p>
        <p className="text-sm text-gray-600">{token.scopes.join(', ')}</p>
        <p className="text-sm text-gray-500">{describeUse(token)}</p>
      </div>
      <button onClick={() => revoke(token)} disabled={busy} className={removeClass}>
        Revoke
      </button>
    </li>
  );

  const personal = access?.tokens.filter((t) => !t.app_id) ?? [];

  return (
    <div className="space-y-8">
      {error && (
        <div role="alert" className="p-3 bg-red-50 border border-red-200 text-red-700 rounded">
          {error}
        </div>
      )}

      <section className="bg-white rounded-lg shadow p-6">
        <h2 className="text-lg font-medium text-gray-900">AI assistants</h2>
        <p className="mt-1 text-sm text-gray-600">
          Assistants that support MCP, such as Claude, can read and publish entries on this site.
          Add this address as a custom connector or MCP server. You then sign in here and approve
          the access.
        </p>
        <p className="mt-3">
          <code className="px-2 py-1 bg-gray-50 border border-gray-200 rounded text-sm break-all">
            {window.location.origin}/mcp
          </code>
        </p>
      </section>

      <section className="bg-white rounded-lg shadow p-6">
        <h2 className="text-lg font-medium text-gray-900">Access tokens</h2>
        <p className="mt-1 text-sm text-gray-600">
          For your own scripts. A script that has a token can publish on this site without your
          password.
        </p>

        {newToken && (
          <div role="status" className="mt-4 p-4 bg-green-50 border border-green-200 rounded">
            <p className="text-sm text-green-900">
              Copy the token now. It is not shown again.
            </p>
            <div className="mt-2 flex flex-wrap items-center gap-3">
              <code className="px-2 py-1 bg-white border border-green-200 rounded text-sm break-all">
                {newToken}
              </code>
              <button
                onClick={async () => {
                  await navigator.clipboard.writeText(newToken);
                  setCopied(true);
                }}
                className="text-sm font-medium text-green-900 underline"
              >
                {copied ? 'Copied' : 'Copy'}
              </button>
              <button onClick={() => setNewToken('')} className="text-sm text-green-900 underline">
                Done
              </button>
            </div>
          </div>
        )}

        {personal.length > 0 && (
          <ul className="mt-4 divide-y divide-gray-200">{personal.map(tokenRow)}</ul>
        )}

        <form onSubmit={createToken} className="mt-6 max-w-xl space-y-4">
          <label className="block text-sm font-medium text-gray-700">
            Token name
            <input
              required
              maxLength={80}
              value={tokenName}
              onChange={(e) => setTokenName(e.target.value)}
              placeholder="Publishing script"
              className={inputClass}
            />
          </label>
          <fieldset>
            <legend className="text-sm font-medium text-gray-700">Permissions</legend>
            {access?.scopes.map((scope) => (
              <label key={scope.id} className="mt-2 flex items-start gap-2 text-sm text-gray-700">
                <input
                  type="checkbox"
                  className="mt-0.5"
                  checked={scopes.includes(scope.id)}
                  onChange={(e) =>
                    setScopes((old) =>
                      e.target.checked ? [...old, scope.id] : old.filter((id) => id !== scope.id)
                    )
                  }
                />
                {scope.description}
              </label>
            ))}
          </fieldset>
          <label className="block text-sm font-medium text-gray-700">
            Valid for
            <select value={days} onChange={(e) => setDays(e.target.value)} className={inputClass}>
              <option value="7">7 days</option>
              <option value="30">30 days</option>
              <option value="90">90 days</option>
              <option value="365">1 year</option>
              <option value="">Until you revoke it</option>
            </select>
          </label>
          <button type="submit" disabled={busy || scopes.length === 0} className={primaryClass}>
            Create token
          </button>
        </form>
      </section>

      <section className="bg-white rounded-lg shadow p-6">
        <h2 className="text-lg font-medium text-gray-900">Apps</h2>
        <p className="mt-1 text-sm text-gray-600">
          Registered apps can ask for access with OAuth. You see what an app wants and approve it
          before it can do anything.
        </p>

        {access && access.apps.length > 0 && (
          <ul className="mt-4 space-y-4">
            {access.apps.map((app) => {
              const tokens = access.tokens.filter((t) => t.app_id === app.id);
              return (
                <li key={app.id} className="border border-gray-200 rounded-md p-4">
                  <div className="flex items-start justify-between gap-4">
                    <div className="min-w-0 text-sm text-gray-600">
                      <p className="text-base font-medium text-gray-900 break-words">{app.name}</p>
                      <p>
                        Client ID: <code className="break-all">{app.id}</code>
                      </p>
                      <p className="break-all">Redirects to: {app.redirect_uris.join(', ')}</p>
                    </div>
                    <button
                      onClick={() => {
                        if (confirm(`Remove "${app.name}" and revoke all of its access?`)) {
                          run(() => api.deleteApiApp(app.id));
                        }
                      }}
                      disabled={busy}
                      className={removeClass}
                    >
                      Remove
                    </button>
                  </div>
                  {tokens.length > 0 ? (
                    <ul className="mt-3 border-t border-gray-200 divide-y divide-gray-200">
                      {tokens.map(tokenRow)}
                    </ul>
                  ) : (
                    <p className="mt-3 text-sm text-gray-500">Not connected</p>
                  )}
                </li>
              );
            })}
          </ul>
        )}

        <form onSubmit={createApp} className="mt-6 max-w-xl space-y-4">
          <label className="block text-sm font-medium text-gray-700">
            App name
            <input
              required
              maxLength={80}
              value={appName}
              onChange={(e) => setAppName(e.target.value)}
              className={inputClass}
            />
          </label>
          <label className="block text-sm font-medium text-gray-700">
            Redirect addresses, one per line
            <textarea
              required
              rows={2}
              value={redirects}
              onChange={(e) => setRedirects(e.target.value)}
              placeholder="https://app.example.com/callback"
              className={inputClass}
            />
            <span className="mt-1 block font-normal text-gray-500">
              The app's documentation tells you which to use. For programs on your computer, use
              http://127.0.0.1 with the right path. Any port works.
            </span>
          </label>
          <button type="submit" disabled={busy} className={primaryClass}>
            Register app
          </button>
        </form>
      </section>
    </div>
  );
}
