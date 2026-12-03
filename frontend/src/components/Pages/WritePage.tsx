import { useCallback, useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { PostVersions } from '../Blog/PostVersions';
import { api } from '../../services/api';
import type { ContentType, PostResponse } from '../../types';

export function WritePage() {
  const [params] = useSearchParams();
  const [types, setTypes] = useState<ContentType[]>([]);
  const [allPosts, setPosts] = useState<PostResponse[] | null>(null);
  const [error, setError] = useState('');
  const [historyId, setHistoryId] = useState<string | null>(null);

  const loadPosts = useCallback(async () => {
    try {
      const [user, all, loadedTypes] = await Promise.all([
        api.getCurrentUser(),
        api.getPosts(),
        api.getContentTypes(),
      ]);
      setTypes(loadedTypes);
      const canEditAll = user.role === 'Admin' || user.role === 'Root';
      setPosts(all.filter((post) => canEditAll || Number(post.author_id) === user.id));
      setError('');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not load your posts');
    }
  }, []);

  useEffect(() => {
    loadPosts();
  }, [loadPosts]);

  const active = types.find((type) => type.id === params.get('type')) ?? types[0];
  const posts = active && allPosts?.filter((post) => post.content_type === active.id);

  return (
    <>
      <div className="mb-8 flex flex-wrap items-center justify-between gap-4">
        <h1 className="text-3xl font-bold tracking-tight">{active?.plural_label ?? 'Posts'}</h1>
        {active && (
          <Link to={`/write/new/${active.id}`} className="btn-primary">
            New {active.label.toLowerCase()}
          </Link>
        )}
      </div>

      {types.length > 1 && (
        <nav aria-label="Content types" className="mb-6 flex flex-wrap gap-x-6 gap-y-2">
          {types.map((type) => (
            <Link
              key={type.id}
              to={`/write?type=${type.id}`}
              aria-current={type === active ? 'page' : undefined}
              className={
                type === active
                  ? 'font-semibold underline decoration-accent decoration-2 underline-offset-8'
                  : 'text-soft hover:text-accent'
              }
            >
              {type.plural_label}
            </Link>
          ))}
        </nav>
      )}

      {error && <p className="notice-error">{error}</p>}
      {!error && !posts && <p className="text-soft">Loading…</p>}
      {posts?.length === 0 && <p className="text-soft">You have not published anything yet.</p>}

      {active && posts && posts.length > 0 && (
        <ul className="border-b border-rule">
          {posts.map((post) => (
            <li
              key={post.id}
              className="flex flex-wrap items-baseline gap-x-6 gap-y-1 border-t border-rule py-4"
            >
              <time className="w-28 text-soft tabular-nums" dateTime={post.created_at}>
                {post.created_at.slice(0, 10)}
              </time>
              <div className="min-w-60 flex-1">
                <Link to={`/write/${post.id}`} className="text-lg font-semibold hover:text-accent hover:underline">
                  {post.title}
                </Link>
                {post.category && <span className="ml-3 text-soft">{post.category}</span>}
              </div>
              <div className="flex gap-5 text-soft">
                <a href={`/${active.slug}/${post.id}`} className="hover:text-accent hover:underline">
                  View
                </a>
                <button
                  onClick={() => setHistoryId(post.id)}
                  className="cursor-pointer hover:text-accent hover:underline"
                >
                  History
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}

      {historyId && (
        <PostVersions postId={historyId} onClose={() => setHistoryId(null)} onRestore={loadPosts} />
      )}
    </>
  );
}
