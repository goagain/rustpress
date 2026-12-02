import { useCallback, useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { PostVersions } from '../Blog/PostVersions';
import { api } from '../../services/api';
import type { PostResponse } from '../../types';

export function WritePage() {
  const [posts, setPosts] = useState<PostResponse[] | null>(null);
  const [error, setError] = useState('');
  const [historyId, setHistoryId] = useState<string | null>(null);

  const loadPosts = useCallback(async () => {
    try {
      const [user, all] = await Promise.all([api.getCurrentUser(), api.getPosts()]);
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

  return (
    <>
      <div className="mb-8 flex flex-wrap items-center justify-between gap-4">
        <h1 className="text-3xl font-bold tracking-tight">Posts</h1>
        <Link to="/posts/create" className="btn-primary">
          New post
        </Link>
      </div>

      {error && <p className="notice-error">{error}</p>}
      {!error && !posts && <p className="text-soft">Loading posts…</p>}
      {posts?.length === 0 && <p className="text-soft">You have not published anything yet.</p>}

      {posts && posts.length > 0 && (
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
                <Link to={`/posts/${post.id}/edit`} className="text-lg font-semibold hover:text-accent hover:underline">
                  {post.title}
                </Link>
                {post.category && <span className="ml-3 text-soft">{post.category}</span>}
              </div>
              <div className="flex gap-5 text-soft">
                <a href={`/posts/${post.id}`} className="hover:text-accent hover:underline">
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
