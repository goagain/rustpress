import { useCallback, useEffect, useState } from 'react';
import { api } from '../../services/api';
import type { MediaFile, MediaFilePage } from '../../types';
import { formatSize } from './format';

const FILES_PER_PAGE = 24;

interface MediaFilesProps {
  /** Called after a file was deleted */
  onChange: () => void;
}

/** All uploaded files, with where they are used */
export function MediaFiles({ onChange }: MediaFilesProps) {
  const [page, setPage] = useState(1);
  const [unused, setUnused] = useState(false);
  const [data, setData] = useState<MediaFilePage | null>(null);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');

  const load = useCallback(async () => {
    const result = await api.getMediaFiles(page, unused);
    // The last file of the last page was deleted
    if (result.files.length === 0 && page > 1) setPage(page - 1);
    else setData(result);
  }, [page, unused]);

  useEffect(() => {
    load().catch((err) => setError(err instanceof Error ? err.message : 'Failed to load the files'));
  }, [load]);

  const remove = async (file: MediaFile) => {
    const places = file.used_in.map((use) => `• ${use.title}`).join('\n');
    const warning = places ? `This file is still used, and will be missing in:\n\n${places}\n\n` : '';
    if (!confirm(`${warning}Delete ${file.name}? This cannot be undone.`)) return;
    setBusy(file.name);
    setError('');
    try {
      await api.deleteMediaFile(file.name);
      await load();
      onChange();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to delete the file');
    } finally {
      setBusy('');
    }
  };

  const pages = Math.max(1, Math.ceil((data?.total ?? 0) / FILES_PER_PAGE));

  return (
    <section className="bg-white rounded-lg shadow p-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="text-lg font-medium text-gray-900">Files</h2>
        <label className="flex items-center gap-2 text-sm text-gray-700">
          <input
            type="checkbox"
            checked={unused}
            onChange={(e) => {
              setUnused(e.target.checked);
              setPage(1);
            }}
          />
          Only unused files
        </label>
      </div>
      <p className="mt-1 text-sm text-gray-600">
        Deleting a file also removes its copy on this server. Browsers and a CDN can keep showing it for
        a while. Old versions of entries are not checked for used files.
      </p>
      {error && (
        <div role="alert" className="mt-4 p-3 bg-red-50 border border-red-200 text-red-700 rounded break-words">
          {error}
        </div>
      )}
      {!data && !error && <p className="mt-4 text-gray-500">Loading…</p>}
      {data?.total === 0 && (
        <p className="mt-4 text-gray-500">{unused ? 'There are no unused files.' : 'No files yet.'}</p>
      )}
      <ul className="mt-4 grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
        {data?.files.map((file) => (
          <li key={file.name} className="flex flex-col border border-gray-200 rounded-lg overflow-hidden">
            <a
              href={file.url}
              target="_blank"
              rel="noreferrer"
              className="flex h-40 items-center justify-center bg-gray-100 text-sm font-medium uppercase text-gray-500"
            >
              {file.is_image ? (
                <img src={file.url} alt={file.name} loading="lazy" className="h-full w-full object-contain" />
              ) : (
                file.name.split('.').pop()
              )}
            </a>
            <div className="flex flex-1 flex-col p-3 text-sm">
              <p className="truncate font-medium text-gray-900" title={file.name}>
                {file.name}
              </p>
              <p className="text-gray-500">
                {new Date(file.created_at).toLocaleDateString()}, {formatSize(file.size)},{' '}
                {file.external ? 'external storage' : 'this server'}
              </p>
              <p className="mt-1 text-gray-700 break-words">
                {file.used_in.length === 0
                  ? 'Not used'
                  : file.used_in.map((use, i) => (
                      <span key={i}>
                        {i === 0 ? 'Used in ' : ', '}
                        {use.post_id ? (
                          <a href={`/write/${use.post_id}`} className="text-orange-700 hover:underline">
                            {use.title}
                          </a>
                        ) : (
                          use.title
                        )}
                      </span>
                    ))}
              </p>
              <div className="mt-auto pt-3">
                <button
                  onClick={() => remove(file)}
                  disabled={busy !== ''}
                  aria-label={`Delete ${file.name}`}
                  className="px-3 py-1.5 rounded text-red-700 bg-red-50 hover:bg-red-100 disabled:opacity-50"
                >
                  {busy === file.name ? 'Deleting…' : 'Delete'}
                </button>
              </div>
            </div>
          </li>
        ))}
      </ul>
      {pages > 1 && (
        <div className="mt-4 flex items-center gap-3 text-sm text-gray-700">
          <button
            onClick={() => setPage(page - 1)}
            disabled={page === 1}
            className="px-3 py-1.5 rounded border border-gray-300 disabled:opacity-50"
          >
            Previous
          </button>
          Page {page} of {pages}
          <button
            onClick={() => setPage(page + 1)}
            disabled={page >= pages}
            className="px-3 py-1.5 rounded border border-gray-300 disabled:opacity-50"
          >
            Next
          </button>
        </div>
      )}
    </section>
  );
}
