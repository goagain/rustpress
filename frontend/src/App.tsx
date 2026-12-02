import { useEffect, useState } from 'react';
import { Link, Navigate, Route, Routes } from 'react-router-dom';
import { LoginForm } from './components/Auth/LoginForm';
import { CreatePostPage } from './components/Pages/CreatePostPage';
import { EditPostPage } from './components/Pages/EditPostPage';
import { WritePage } from './components/Pages/WritePage';
import { clearTokens, isAuthenticated } from './services/api';

/** The writing app. Reading pages are rendered on the server by the theme. */
export default function App() {
  const [authenticated, setAuthenticated] = useState(isAuthenticated());

  // Notice when the session expires or ends in another tab
  useEffect(() => {
    const interval = setInterval(() => setAuthenticated(isAuthenticated()), 1000);
    return () => clearInterval(interval);
  }, []);

  if (!authenticated) {
    return <LoginForm onSuccess={() => setAuthenticated(true)} />;
  }

  const handleLogout = () => {
    clearTokens();
    setAuthenticated(false);
  };

  return (
    <div className="min-h-screen">
      <header className="mx-auto flex max-w-5xl flex-wrap items-baseline gap-x-6 gap-y-2 px-5 py-6">
        <Link to="/write" className="text-lg font-bold">
          Your posts
        </Link>
        <nav className="ml-auto flex gap-6 text-soft">
          <a href="/" className="hover:text-accent hover:underline">
            View site
          </a>
          <a href="/admin/" className="hover:text-accent hover:underline">
            Admin
          </a>
          <button onClick={handleLogout} className="cursor-pointer hover:text-accent hover:underline">
            Sign out
          </button>
        </nav>
      </header>
      <main className="mx-auto max-w-5xl px-5 pt-6 pb-20">
        <Routes>
          <Route path="/write" element={<WritePage />} />
          <Route path="/posts/create" element={<CreatePostPage />} />
          <Route path="/posts/:id/edit" element={<EditPostPage />} />
          <Route path="*" element={<Navigate to="/write" replace />} />
        </Routes>
      </main>
    </div>
  );
}
