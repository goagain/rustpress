import { useEffect, useState } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import { CreatePost } from '../Blog/CreatePost';
import { api } from '../../services/api';
import type { PostResponse } from '../../types';

export function EditPostPage() {
  const { id = '' } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const [post, setPost] = useState<PostResponse | null>(null);
  const [error, setError] = useState('');

  useEffect(() => {
    let current = true;
    api.getPost(id).then(
      (loaded) => current && setPost(loaded),
      () => current && setError('This post could not be loaded. It may have been deleted.')
    );
    return () => {
      current = false;
    };
  }, [id]);

  if (error) return <p className="notice-error">{error}</p>;
  if (!post) return <p className="text-soft">Loading post…</p>;

  const close = () => navigate('/write');
  return <CreatePost key={post.id} postId={post.id} initialPost={post} onSuccess={close} onCancel={close} />;
}
