import { useNavigate } from 'react-router-dom';
import { CreatePost } from '../Blog/CreatePost';

export function CreatePostPage() {
  const navigate = useNavigate();
  const close = () => navigate('/write');
  return <CreatePost onSuccess={close} onCancel={close} />;
}
