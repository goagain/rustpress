import { useState, useEffect } from 'react';
import { Calendar, Tag, ArrowLeft, Clock, Archive } from 'lucide-react';
import { api } from '../../services/api';
import { MarkdownRenderer } from '../Markdown/MarkdownRenderer';
import type { PostVersionResponse } from '../../types';

interface PostVersionDetailProps {
  postId: string;
  versionId: string;
  onBack: () => void;
}

export function PostVersionDetail({ postId, versionId, onBack }: PostVersionDetailProps) {
  const [version, setVersion] = useState<PostVersionResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  useEffect(() => {
    loadVersion();
  }, [postId, versionId]);

  const loadVersion = async () => {
    try {
      setLoading(true);
      const data = await api.getPostVersion(postId, versionId);
      setVersion(data);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to load version');
    } finally {
      setLoading(false);
    }
  };

  if (loading) {
    return (
      <div className="flex items-center justify-center py-12">
        <div className="text-soft">Loading...</div>
      </div>
    );
  }

  if (error) {
    return (
      <div className="notice-error">
        {error}
      </div>
    );
  }

  if (!version) {
    return (
      <div className="text-center py-12 text-soft">
        <p>Version not found</p>
      </div>
    );
  }

  return (
    <article className="bg-paper rounded-md border border-rule p-8">
      {/* Historical version banner */}
      <div className="mb-6 p-4 bg-tint border border-rule rounded-lg">
        <div className="flex items-center gap-2 text-ink">
          <Archive size={20} />
          <span className="font-semibold">Historical Version</span>
        </div>
        <p className="text-sm text-soft mt-1">
          You are viewing a historical version of this post. This is not the current version.
        </p>
      </div>

      <div className="flex items-center justify-between mb-6">
        {onBack && (
          <button
            onClick={onBack}
            className="inline-flex items-center gap-2 text-soft hover:text-accent transition-colors"
          >
            <ArrowLeft size={20} />
            Back to Versions
          </button>
        )}
      </div>

      <header className="mb-8">
        <div className="flex items-center gap-3 mb-4 flex-wrap">
          <span className="inline-flex items-center gap-1 px-3 py-1 bg-tint text-sm font-medium rounded-full">
            <Tag size={14} />
            {version.category}
          </span>
          <span className="inline-flex items-center gap-1 px-3 py-1 bg-tint text-ink text-sm font-medium rounded-full">
            <span className="font-semibold">Version {version.version_number}</span>
          </span>
          <span className="inline-flex items-center gap-1 text-sm text-soft">
            <Calendar size={14} />
            {new Date(version.created_at).toLocaleDateString('en-US', {
              year: 'numeric',
              month: 'long',
              day: 'numeric',
            })}
          </span>
          <span className="inline-flex items-center gap-1 text-sm text-soft">
            <Clock size={14} />
            {new Date(version.created_at).toLocaleTimeString('en-US', {
              hour: '2-digit',
              minute: '2-digit',
            })}
          </span>
        </div>
        {version.change_note && (
          <div className="mb-4 p-3 bg-tint border border-rule rounded-lg">
            <p className="text-sm text-soft">
              <span className="font-semibold">Change Note:</span> {version.change_note}
            </p>
          </div>
        )}
        <h1 className="text-4xl font-extrabold text-ink leading-tight mb-4">
          {version.title}
        </h1>
      </header>

      <div className="markdown-content">
        <MarkdownRenderer content={version.content} />
      </div>
    </article>
  );
}
