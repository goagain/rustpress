import { useCallback, useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { api } from '../../services/api';
import type { InstallOutcome, MarketplaceListing } from '../../types';
import { formatSize } from './format';

const PERMISSIONS: Record<string, string> = {
  'post:write': 'Read and change new entries before they are published',
  'post:list_category': 'List your categories',
  'ai:chat': 'Send requests to your AI provider, which can cost money',
  'ai:list_models': 'List the models of your AI provider',
  'ai:usage': 'See which plugins use AI and how many tokens',
  'media:store': 'Decide where uploaded files are stored',
  'user:login': 'Decide which user someone signs in as',
  'http:settings': 'Connect to the servers in its settings',
};

const describePermission = (permission: string): string =>
  PERMISSIONS[permission] ??
  (permission.startsWith('http:') ? `Connect to ${permission.slice(5)}` : permission);

const OUTCOMES: Record<InstallOutcome, Record<MarketplaceListing['kind'], string>> = {
  installed: {
    plugin: 'was installed. It does nothing until you enable it.',
    theme: 'was installed. Activate it to use it.',
  },
  updated: { plugin: 'was updated.', theme: 'was updated.' },
  needs_review: {
    plugin: 'was updated, but needs new permissions. It is stopped until you approve them.',
    theme: '',
  },
};

const MANAGE = {
  plugin: { path: '/plugins', label: 'Go to Plugins' },
  theme: { path: '/themes', label: 'Go to Themes' },
};

interface PackagesProps {
  kind: MarketplaceListing['kind'];
  /** Leave out packages that are installed and up to date */
  onlyNew?: boolean;
  onInstalled?: () => void;
}

/** Plugins or themes from the marketplace */
export function MarketplacePackages({ kind, onlyNew, onInstalled }: PackagesProps) {
  const [packages, setPackages] = useState<MarketplaceListing[] | null>(null);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [done, setDone] = useState<{ item: MarketplaceListing; outcome: InstallOutcome } | null>(null);

  const load = useCallback(async () => {
    try {
      setPackages(await api.getMarketplace());
      setError('');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to load the marketplace');
    }
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  const install = async (item: MarketplaceListing) => {
    setBusy(`${item.kind}/${item.id}`);
    setError('');
    setDone(null);
    try {
      const outcome = await api.installFromMarketplace(item);
      setDone({ item, outcome });
      onInstalled?.();
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to install');
    } finally {
      setBusy('');
    }
  };

  const shown = packages?.filter((item) => item.kind === kind && !(onlyNew && item.installed && !item.action)) ?? [];

  return (
    <div>
      {error && (
        <div role="alert" className="mb-4 p-3 bg-red-50 border border-red-200 text-red-700 rounded">
          {error}
          {!packages && (
            <button onClick={load} className="ml-3 font-medium underline">
              Try again
            </button>
          )}
        </div>
      )}
      {done && (
        <div role="status" className="mb-4 p-3 bg-green-50 border border-green-200 text-green-800 rounded">
          {done.item.name} {OUTCOMES[done.outcome][done.item.kind]}{' '}
          {!onlyNew && (
            <Link to={MANAGE[done.item.kind].path} className="font-medium underline">
              {MANAGE[done.item.kind].label}
            </Link>
          )}
        </div>
      )}

      {!packages && !error && <p className="text-gray-500">Loading…</p>}
      {packages && shown.length === 0 && (
        <p className="text-gray-500">
          {onlyNew ? `There are no other ${kind}s in the marketplace.` : `There are no ${kind}s in the marketplace yet.`}
        </p>
      )}
      <ul className="grid gap-4 md:grid-cols-2">
        {shown.map((item) => (
          <Card
            key={item.id}
            item={item}
            busy={busy === `${item.kind}/${item.id}`}
            disabled={busy !== ''}
            onInstall={() => install(item)}
          />
        ))}
      </ul>
    </div>
  );
}

export function MarketplacePage() {
  const [kind, setKind] = useState<MarketplaceListing['kind']>('plugin');
  return (
    <div>
      <div className="mb-6 flex flex-wrap items-center justify-between gap-3">
        <div className="flex gap-2" role="group" aria-label="Show">
          {(['plugin', 'theme'] as const).map((value) => (
            <button
              key={value}
              onClick={() => setKind(value)}
              aria-pressed={kind === value}
              className={`px-4 py-2 rounded-md text-sm font-medium ${
                kind === value
                  ? 'bg-orange-600 text-white'
                  : 'bg-white text-gray-700 border border-gray-300 hover:bg-gray-50'
              }`}
            >
              {value === 'plugin' ? 'Plugins' : 'Themes'}
            </button>
          ))}
        </div>
        <a
          href="https://github.com/rustpress/marketplace"
          target="_blank"
          rel="noreferrer"
          className="text-sm text-orange-700 hover:underline"
        >
          Publish your own
        </a>
      </div>

      <MarketplacePackages key={kind} kind={kind} />
    </div>
  );
}

interface CardProps {
  item: MarketplaceListing;
  busy: boolean;
  disabled: boolean;
  onInstall: () => void;
}

function Card({ item, busy, disabled, onInstall }: CardProps) {
  const label = item.action === 'update' ? `Update to ${item.version}` : 'Install';
  return (
    <li className="flex flex-col bg-white rounded-lg shadow p-5">
      <h2 className="text-lg font-medium text-gray-900">
        <a href={item.homepage} target="_blank" rel="noreferrer" className="hover:underline">
          {item.name}
        </a>
      </h2>
      <p className="text-sm text-gray-500">
        {[item.author, item.version, formatSize(item.size)].filter(Boolean).join(', ')}
      </p>
      <p className="mt-3 text-gray-700">{item.description}</p>

      {item.kind === 'plugin' && (
        <div className="mt-3 text-sm text-gray-600">
          <p className="font-medium text-gray-900">
            {item.permissions.length ? 'This plugin can:' : 'This plugin needs no permissions.'}
          </p>
          <ul className="list-disc pl-5">
            {item.permissions.map((permission) => (
              <li key={permission}>{describePermission(permission)}</li>
            ))}
            {item.optional_permissions.map((permission) => (
              <li key={permission}>If you allow it: {describePermission(permission)}</li>
            ))}
          </ul>
        </div>
      )}
      {item.problem && (
        <p className="mt-3 p-2 rounded bg-yellow-50 text-sm text-yellow-900">{item.problem}</p>
      )}

      <div className="mt-auto pt-4 flex items-center gap-3">
        {item.action && (
          <button
            onClick={onInstall}
            disabled={disabled}
            className="px-4 py-2 rounded-md bg-orange-600 text-white text-sm font-medium hover:bg-orange-700 disabled:opacity-50"
          >
            {busy ? 'Installing…' : label}
          </button>
        )}
        {item.installed && (
          <span className="text-sm text-gray-600">Version {item.installed} is installed</span>
        )}
      </div>
    </li>
  );
}
