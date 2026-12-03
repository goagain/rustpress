import { useEffect, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { api } from '../../services/api';
import { pluginTitle } from '../../types';
import type { PluginSetting } from '../../types';

const inputClass =
  'mt-1 block w-full rounded-md border border-gray-300 px-3 py-2 text-sm focus:outline-none focus:border-orange-500 focus:ring-1 focus:ring-orange-500';

const toValues = (settings: PluginSetting[]) =>
  Object.fromEntries(settings.map((setting) => [setting.name, setting.value ?? '']));

export function PluginSettingsPage() {
  const { id = '' } = useParams();
  const [settings, setSettings] = useState<PluginSetting[] | null>(null);
  const [values, setValues] = useState<Record<string, string>>({});
  const [title, setTitle] = useState('');
  const [storesMedia, setStoresMedia] = useState(false);
  const [error, setError] = useState('');
  const [saved, setSaved] = useState(false);
  const [busy, setBusy] = useState(false);

  const show = (loaded: PluginSetting[]) => {
    setSettings(loaded);
    setValues(toValues(loaded));
  };

  useEffect(() => {
    Promise.all([api.getPluginSettings(id), api.getMedia(), api.getAdminPlugins()])
      .then(([loaded, media, plugins]) => {
        const plugin = plugins.find((p) => p.plugin_id === id);
        setTitle(plugin ? pluginTitle(plugin) : id);
        show(loaded);
        setStoresMedia(media.store?.plugin_id === id);
      })
      .catch((err) => setError(err instanceof Error ? err.message : 'Failed to load the settings'));
  }, [id]);

  const change = (name: string, value: string) => {
    setValues((old) => ({ ...old, [name]: value }));
    setSaved(false);
  };

  const save = async (changes: Record<string, string>) => {
    setBusy(true);
    setError('');
    setSaved(false);
    try {
      show(await api.updatePluginSettings(id, changes));
      setSaved(true);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to save the settings');
    } finally {
      setBusy(false);
    }
  };

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    // The server never sends secrets, so an empty field means that it did not change
    const changed = (settings ?? []).filter((setting) => {
      const value = values[setting.name];
      return setting.type === 'secret' ? value !== '' : value !== (setting.value ?? '');
    });
    save(Object.fromEntries(changed.map((setting) => [setting.name, values[setting.name]])));
  };

  const input = (setting: PluginSetting) => {
    const common = {
      id: setting.name,
      value: values[setting.name],
      className: inputClass,
      required: setting.required && !(setting.type === 'secret' && setting.is_set),
    };
    if (setting.type === 'select') {
      return (
        <select {...common} onChange={(e) => change(setting.name, e.target.value)}>
          {!setting.default && <option value=""></option>}
          {setting.options.map((option) => (
            <option key={option}>{option}</option>
          ))}
        </select>
      );
    }
    return (
      <input
        {...common}
        type={setting.type === 'secret' ? 'password' : setting.type === 'url' ? 'url' : 'text'}
        autoComplete={setting.type === 'secret' ? 'new-password' : 'off'}
        placeholder={setting.type === 'secret' && setting.is_set ? 'Saved. Enter a new value to replace it' : ''}
        onChange={(e) => change(setting.name, e.target.value)}
      />
    );
  };

  return (
    <div className="max-w-2xl">
      <Link to="/plugins" className="text-sm text-orange-700 hover:underline">
        Back to plugins
      </Link>
      <h2 className="mt-2 mb-6 text-lg font-medium text-gray-900 break-words">{title && `${title} settings`}</h2>
      {error && (
        <div role="alert" className="mb-4 p-3 bg-red-50 border border-red-200 text-red-700 rounded">
          {error}
        </div>
      )}
      {saved && (
        <div role="status" className="mb-4 p-3 bg-green-50 border border-green-200 text-green-800 rounded">
          The settings were saved.{' '}
          {storesMedia && (
            <Link to="/media" className="font-medium underline">
              Test the connection
            </Link>
          )}
        </div>
      )}
      {!settings && !error && <p className="text-gray-500">Loading…</p>}
      {settings?.length === 0 && <p className="text-gray-500">This plugin has no settings.</p>}
      {settings && settings.length > 0 && (
        <form onSubmit={submit} className="bg-white rounded-lg shadow p-6 space-y-5">
          {settings.map((setting) => (
            <div key={setting.name}>
              {setting.type === 'checkbox' ? (
                <label className="flex items-center gap-2 text-sm font-medium text-gray-900">
                  <input
                    type="checkbox"
                    checked={values[setting.name] === 'true'}
                    onChange={(e) => change(setting.name, String(e.target.checked))}
                  />
                  {setting.label}
                </label>
              ) : (
                <>
                  <label htmlFor={setting.name} className="text-sm font-medium text-gray-900">
                    {setting.label}
                    {setting.required && ' *'}
                  </label>
                  {input(setting)}
                </>
              )}
              {setting.description && <p className="mt-1 text-sm text-gray-500">{setting.description}</p>}
              {setting.type === 'secret' && setting.is_set && (
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    if (confirm(`Remove the saved value of "${setting.label}"?`)) {
                      save({ [setting.name]: '' });
                    }
                  }}
                  className="mt-1 text-sm text-red-700 hover:underline disabled:opacity-50"
                >
                  Remove the saved value
                </button>
              )}
            </div>
          ))}
          <button
            disabled={busy}
            className="px-4 py-2 rounded-md bg-orange-600 text-white text-sm font-medium hover:bg-orange-700 disabled:opacity-50"
          >
            {busy ? 'Saving…' : 'Save'}
          </button>
        </form>
      )}
    </div>
  );
}
