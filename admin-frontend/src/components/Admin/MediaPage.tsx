import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { api } from '../../services/api';
import { pluginTitle } from '../../types';
import type { MediaBatch, MediaFailure, MediaOverview } from '../../types';
import { formatSize } from './format';
import { MediaFiles } from './MediaFiles';

const primaryClass =
  'px-4 py-2 rounded-md bg-orange-600 text-white text-sm font-medium hover:bg-orange-700 disabled:opacity-50';
const secondaryClass =
  'px-4 py-2 rounded-md bg-white border border-gray-300 text-gray-700 text-sm font-medium hover:bg-gray-50 disabled:opacity-50';

const files = (count: number) => (count === 1 ? '1 file' : `${count} files`);

export function MediaPage() {
  const [media, setMedia] = useState<MediaOverview | null>(null);
  const [pluginName, setPluginName] = useState('');
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState('');
  const [error, setError] = useState('');
  const [failed, setFailed] = useState<MediaFailure[]>([]);
  // Increased to load the list of files again
  const [filesVersion, setFilesVersion] = useState(0);
  const left = useRef(false);

  const load = useCallback(async () => {
    const [overview, plugins] = await Promise.all([api.getMedia(), api.getAdminPlugins()]);
    const id = overview.store?.plugin_id;
    setMedia(overview);
    const plugin = plugins.find((p) => p.plugin_id === id);
    setPluginName(plugin ? pluginTitle(plugin) : '');
  }, []);

  useEffect(() => {
    left.current = false;
    load().catch((err) => setError(err instanceof Error ? err.message : 'Failed to load'));
    return () => {
      left.current = true;
    };
  }, [load]);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setStatus('');
    setError('');
    setFailed([]);
    try {
      await action();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Something went wrong');
    } finally {
      await load().catch(() => {});
      setFilesVersion((version) => version + 1);
      setBusy(false);
    }
  };

  const test = () =>
    run(async () => {
      setStatus('Testing…');
      try {
        const url = await api.testMediaStore();
        setStatus(`It works. A test image was stored and read from ${url}`);
      } catch (err) {
        setStatus('');
        throw err;
      }
    });

  // The server works on a part of the files in each request
  const runBatches = (request: (after?: string) => Promise<MediaBatch>, verb: string) =>
    run(async () => {
      let done = 0;
      let next: string | undefined;
      const problems: MediaFailure[] = [];
      do {
        setStatus(`${verb} ${files(done)} so far. Keep this page open…`);
        const batch = await request(next);
        done += batch.done;
        problems.push(...batch.failed);
        setFailed([...problems]);
        next = batch.next ?? undefined;
      } while (next && !left.current);
      setStatus(done > 0 || problems.length === 0 ? `${verb} ${files(done)}.` : '');
    });

  if (!media) {
    return error ? (
      <div role="alert" className="p-3 bg-red-50 border border-red-200 text-red-700 rounded">
        {error}
      </div>
    ) : (
      <p className="text-gray-500">Loading…</p>
    );
  }

  const { store, local, external } = media;
  const ready = store !== null && store.missing.length === 0;
  const settingsPath = store ? `/plugins/${encodeURIComponent(store.plugin_id)}/settings` : '';

  return (
    <div className="space-y-6">
      {error && (
        <div role="alert" className="p-3 bg-red-50 border border-red-200 text-red-700 rounded break-words">
          {error}
        </div>
      )}
      {status && (
        <div role="status" className="p-3 bg-green-50 border border-green-200 text-green-800 rounded break-words">
          {status}
        </div>
      )}

      <section className="bg-white rounded-lg shadow p-6">
        <h2 className="text-lg font-medium text-gray-900">Storage for new files</h2>
        {!store && (
          <p className="mt-1 text-sm text-gray-600">
            Uploaded files are stored on this server. To use S3 or a compatible service, enable a
            plugin that stores files, such as S3 Storage from the{' '}
            <Link to="/marketplace" className="text-orange-700 underline">
              marketplace
            </Link>
            .
          </p>
        )}
        {store && !ready && (
          <p className="mt-1 text-sm text-gray-600">
            {pluginName} is enabled, but these settings are missing: {store.missing.join(', ')}. Until
            then, files are stored on this server.
          </p>
        )}
        {ready && (
          <p className="mt-1 text-sm text-gray-600">{pluginName} decides where files are stored.</p>
        )}
        {store && (
          <div className="mt-4 flex flex-wrap gap-3">
            {ready && (
              <button onClick={test} disabled={busy} className={primaryClass}>
                Test the connection
              </button>
            )}
            <Link to={settingsPath} className={ready ? secondaryClass : primaryClass}>
              Change settings
            </Link>
          </div>
        )}
      </section>

      <section className="bg-white rounded-lg shadow p-6">
        <h2 className="text-lg font-medium text-gray-900">Where files are</h2>
        <p className="mt-1 text-sm text-gray-600">
          {files(local.count)} ({formatSize(local.bytes)}) only on this server, {files(external)} in the
          external storage. The addresses in your entries stay the same when files are moved.
        </p>
        {ready && (
          <div className="mt-4 space-y-4">
            <div>
              <button
                onClick={() => runBatches(api.moveMedia, 'Moved')}
                disabled={busy || local.count === 0}
                className={secondaryClass}
              >
                Move files to the external storage
              </button>
              <p className="mt-1 text-sm text-gray-500">Copies stay on this server as a backup.</p>
            </div>
            <div>
              <button
                onClick={() => runBatches(api.updateMediaAddresses, 'Checked')}
                disabled={busy || external === 0}
                className={secondaryClass}
              >
                Use the new public address
              </button>
              <p className="mt-1 text-sm text-gray-500">
                After you changed the CDN or public address. Files that cannot be read from there keep
                the old one.
              </p>
            </div>
          </div>
        )}
        {failed.length > 0 && (
          <div className="mt-6">
            <h3 className="font-medium text-gray-900">{files(failed.length)} could not be used</h3>
            <ul className="mt-2 max-h-80 overflow-y-auto divide-y divide-gray-200 text-sm">
              {failed.map((file) => (
                <li key={file.name} className="py-2 break-words">
                  <span className="font-medium text-gray-900">{file.name}</span>
                  <p className="text-gray-600">{file.reason}</p>
                </li>
              ))}
            </ul>
          </div>
        )}
      </section>

      <MediaFiles key={filesVersion} onChange={() => load().catch(() => {})} />
    </div>
  );
}
