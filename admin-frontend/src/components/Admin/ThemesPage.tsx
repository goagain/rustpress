import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { api } from '../../services/api';
import type { ThemeInfo } from '../../types';

export function ThemesPage() {
  const [themes, setThemes] = useState<ThemeInfo[]>([]);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const file = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    try {
      setThemes(await api.getThemes());
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to load themes');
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

  return (
    <div>
      <div className="mb-6 flex flex-wrap gap-3">
        <Link
          to="/marketplace"
          className="px-4 py-2 rounded-md bg-orange-600 text-white text-sm font-medium hover:bg-orange-700"
        >
          Browse marketplace
        </Link>
        <button
          onClick={() => file.current?.click()}
          disabled={busy}
          className="px-4 py-2 rounded-md bg-white border border-gray-300 text-gray-700 text-sm font-medium hover:bg-gray-50 disabled:opacity-50"
        >
          Upload theme
        </button>
        <input
          ref={file}
          type="file"
          accept=".zip"
          hidden
          aria-label="Theme file"
          onChange={(e) => {
            const selected = e.target.files?.[0];
            e.target.value = '';
            if (selected) run(() => api.uploadTheme(selected));
          }}
        />
      </div>
      {error && (
        <div role="alert" className="mb-4 p-3 bg-red-50 border border-red-200 text-red-700 rounded">
          {error}
        </div>
      )}
      <ul className="grid gap-4 md:grid-cols-2">
        {themes.map((theme) => (
          <li key={theme.id} className="flex flex-col bg-white rounded-lg shadow p-5">
            <h2 className="text-lg font-medium text-gray-900">{theme.name}</h2>
            <p className="text-sm text-gray-500">
              {[theme.author, theme.version].filter(Boolean).join(', ')}
            </p>
            <p className="mt-3 text-gray-700">{theme.description}</p>
            <div className="mt-auto pt-4 flex items-center gap-3 text-sm">
              {theme.active ? (
                <>
                  <span className="px-2 py-1 rounded bg-green-100 text-green-800 font-medium">Active</span>
                  <Link to="/settings/appearance" className="text-orange-700 hover:underline">
                    Change its settings
                  </Link>
                </>
              ) : (
                <button
                  onClick={() => run(() => api.updateAdminSettings({ settings: { active_theme: theme.id } }))}
                  disabled={busy}
                  className="px-3 py-1.5 rounded-md bg-orange-600 text-white font-medium hover:bg-orange-700 disabled:opacity-50"
                >
                  Activate
                </button>
              )}
              {theme.removable && !theme.active && (
                <button
                  onClick={() => {
                    if (confirm(`Remove the theme "${theme.name}"?`)) run(() => api.removeTheme(theme.id));
                  }}
                  disabled={busy}
                  className="px-3 py-1.5 rounded-md text-red-700 hover:bg-red-50 disabled:opacity-50"
                >
                  Remove
                </button>
              )}
            </div>
          </li>
        ))}
      </ul>
    </div>
  );
}
