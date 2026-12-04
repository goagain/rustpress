import { useEffect, useState } from 'react';
import { api, externalLoginUrl, hasLoginResult, saveTokens } from '../../services/api';
import type { LoginProvider } from '../../types';

interface LoginFormProps {
  onSuccess?: () => void;
}

export function LoginForm({ onSuccess }: LoginFormProps) {
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(hasLoginResult);
  const [providers, setProviders] = useState<LoginProvider[]>([]);

  useEffect(() => {
    // The password still works without them
    api.getLoginProviders().then(setProviders, () => {});
    if (!hasLoginResult()) return;
    api
      .takeLoginResult()
      .then((tokens) => {
        if (tokens) {
          saveTokens(tokens);
          onSuccess?.();
        }
      })
      .catch((err) => setError(err instanceof Error ? err.message : 'Could not sign in'))
      .finally(() => setLoading(false));
    // Only once, because the result can only be taken once
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    setLoading(true);
    try {
      saveTokens(await api.login({ username, password }));
      onSuccess?.();
    } catch {
      setError('Could not sign in. Check your username and password.');
    } finally {
      setLoading(false);
    }
  };

  return (
    <main className="mx-auto flex min-h-screen max-w-sm flex-col justify-center px-5 pb-24">
      <h1 className="mb-8 text-3xl font-bold tracking-tight">Sign in to write</h1>
      <form onSubmit={handleSubmit} className="space-y-5">
        {error && (
          <p role="alert" className="notice-error">
            {error}
          </p>
        )}
        <div>
          <label htmlFor="username" className="label">
            Username
          </label>
          <input
            id="username"
            autoComplete="username"
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            required
            autoFocus
            disabled={loading}
            className="field"
          />
        </div>
        <div>
          <label htmlFor="password" className="label">
            Password
          </label>
          <input
            id="password"
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            required
            disabled={loading}
            className="field"
          />
        </div>
        <button type="submit" disabled={loading} className="btn-primary w-full justify-center">
          {loading ? 'Signing in…' : 'Sign in'}
        </button>
      </form>
      {providers.length > 0 && (
        <div className="mt-5 space-y-3 border-t border-rule pt-5">
          {providers.map((provider) => (
            <a
              key={provider.id}
              href={externalLoginUrl(provider.id)}
              className="btn w-full justify-center"
            >
              Sign in with {provider.label}
            </a>
          ))}
        </div>
      )}
      <a href="/" className="mt-8 text-soft hover:text-accent hover:underline">
        Back to the site
      </a>
    </main>
  );
}
