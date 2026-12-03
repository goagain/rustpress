import { useEffect, useState } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import { CreatePost } from '../Blog/CreatePost';
import { api } from '../../services/api';
import type { ContentType, PostResponse } from '../../types';

/** Creates an entry of type `:type`, or edits the entry `:id` */
export function EditorPage() {
  const { type, id } = useParams<{ type?: string; id?: string }>();
  const navigate = useNavigate();
  const [entry, setEntry] = useState<{ contentType: ContentType; post?: PostResponse } | null>(null);
  const [error, setError] = useState('');

  useEffect(() => {
    let current = true;
    const load = async () => {
      const [types, post] = await Promise.all([
        api.getContentTypes(),
        id ? api.getPost(id) : Promise.resolve(undefined),
      ]);
      const contentType = types.find((t) => t.id === (post?.content_type ?? type));
      if (!contentType) throw new Error('This content type is not available');
      return { contentType, post };
    };
    load().then(
      (loaded) => current && setEntry(loaded),
      (err) => current && setError(err instanceof Error ? err.message : 'This page could not be loaded')
    );
    return () => {
      current = false;
    };
  }, [type, id]);

  if (error) return <p className="notice-error">{error}</p>;
  if (!entry) return <p className="text-soft">Loading…</p>;

  const close = () => navigate(`/write?type=${entry.contentType.id}`);
  return (
    <CreatePost
      key={entry.post?.id ?? entry.contentType.id}
      contentType={entry.contentType}
      postId={entry.post?.id}
      initialPost={entry.post}
      onSuccess={close}
      onCancel={close}
    />
  );
}
