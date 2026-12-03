import { useState, useRef, useEffect, useCallback } from 'react';
import { Save, Eye, EyeOff, X, Loader2, Image as ImageIcon, Cloud } from 'lucide-react';
import { api } from '../../services/api';
import { normalizeImageUrl } from '../../utils/url';
import { MarkdownRenderer } from '../Markdown/MarkdownRenderer';
import { FieldInput } from './FieldInput';
import { toForm, toValues, type FormFields } from './fields';
import type { ContentType, PostResponse } from '../../types';

interface CreatePostProps {
  contentType: ContentType;
  postId?: string;
  initialPost?: PostResponse;
  onSuccess?: () => void;
  onCancel?: () => void;
}

export function CreatePost({ contentType, postId, initialPost, onSuccess, onCancel }: CreatePostProps) {
  const isEditMode = !!postId;
  const [title, setTitle] = useState(initialPost?.title || '');
  const [category, setCategory] = useState(initialPost?.category || '');
  const [description, setDescription] = useState(initialPost?.description || '');
  const [content, setContent] = useState(initialPost?.content || '');
  const [fields, setFields] = useState<FormFields>(() => toForm(contentType, initialPost?.fields ?? {}));
  const [showPreview, setShowPreview] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [uploadingImage, setUploadingImage] = useState(false);
  const [savingDraft, setSavingDraft] = useState(false);
  const [draftSaved, setDraftSaved] = useState(false);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  // State of the form as it was last saved
  const savedRef = useRef<string | null>(null);
  const isPost = contentType.id === 'post';

  const snapshot = JSON.stringify([title, category, description, content, fields]);

  // Continue with the draft if it is newer than the published version
  useEffect(() => {
    let current = true;
    const loadDraft = async () => {
      const draft = await api.getDraft(contentType.id, postId).catch(() => null);
      if (!current) return;
      if (draft && (!initialPost || new Date(draft.updated_at) > new Date(initialPost.updated_at))) {
        const form = toForm(contentType, draft.fields);
        setTitle(draft.title);
        setCategory(draft.category);
        setDescription(draft.description || '');
        setContent(draft.content);
        setFields(form);
        savedRef.current = JSON.stringify([draft.title, draft.category, draft.description || '', draft.content, form]);
      } else {
        savedRef.current = JSON.stringify([
          initialPost?.title || '',
          initialPost?.category || '',
          initialPost?.description || '',
          initialPost?.content || '',
          toForm(contentType, initialPost?.fields ?? {}),
        ]);
      }
    };
    loadDraft();
    return () => {
      current = false;
    };
  }, [contentType, postId, initialPost]);

  const saveDraft = useCallback(async () => {
    try {
      setSavingDraft(true);
      await api.saveDraft({
        post_id: postId ? parseInt(postId, 10) : null,
        title: title.trim() || 'Untitled',
        category: category.trim(),
        description: description.trim() || null,
        content,
        content_type: contentType.id,
        fields: toValues(contentType, fields),
      });
      savedRef.current = snapshot;
      setDraftSaved(true);
      setTimeout(() => setDraftSaved(false), 2000);
    } catch (err) {
      console.error('Failed to save draft:', err);
    } finally {
      setSavingDraft(false);
    }
  }, [title, category, description, content, fields, snapshot, contentType, postId]);

  // Save a draft after a short pause in typing
  useEffect(() => {
    const changed = savedRef.current !== null && savedRef.current !== snapshot;
    if (!changed || loading || (!title.trim() && !content.trim())) return;
    const timeout = setTimeout(saveDraft, 3000);
    return () => clearTimeout(timeout);
  }, [snapshot, saveDraft, loading, title, content]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    
    if (!title.trim() || (isPost && !content.trim())) {
      setError(isPost ? 'Please fill in title and content' : 'Please fill in the title');
      return;
    }

    setLoading(true);
    setError('');

    try {
      const entry = {
        title: title.trim(),
        category: category.trim(),
        description: description.trim(),
        content: content.trim(),
        fields: toValues(contentType, fields),
      };
      if (postId) {
        await api.updatePost(postId, { ...entry, create_version: true });
      } else {
        await api.createPost({
          ...entry,
          category: entry.category || null,
          description: entry.description || null,
          content_type: contentType.id,
        });
      }
      // The entry is saved, so a remaining draft is harmless
      await api.deleteDraft(contentType.id, postId).catch(() => {});

      // Call success callback
      onSuccess?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : `Failed to ${isEditMode ? 'update' : 'create'} post`);
    } finally {
      setLoading(false);
    }
  };


  // Handle image upload
  const handleImageUpload = async (file: File) => {
    if (!file.type.startsWith('image/')) {
      setError('Please select an image file');
      return;
    }

    setUploadingImage(true);
    setError('');

    try {
      const result = await api.uploadImage(file);
      
      // Normalize URL to relative path if from same server
      const normalizedUrl = normalizeImageUrl(result.url);
      
      // Insert image markdown at cursor position
      const textarea = textareaRef.current;
      if (textarea) {
        const start = textarea.selectionStart;
        const end = textarea.selectionEnd;
        const imageMarkdown = `![${file.name}](${normalizedUrl})`;
        const newContent = 
          content.substring(0, start) + 
          imageMarkdown + 
          content.substring(end);
        setContent(newContent);
        
        // Set cursor position after inserted markdown
        setTimeout(() => {
          textarea.focus();
          const newPosition = start + imageMarkdown.length;
          textarea.setSelectionRange(newPosition, newPosition);
        }, 0);
      } else {
        // If no cursor position, append to end
        setContent(content + `\n![${file.name}](${normalizedUrl})\n`);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to upload image');
    } finally {
      setUploadingImage(false);
    }
  };

  // Handle file input change
  const handleFileInputChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (file) {
      handleImageUpload(file);
    }
    // Reset input
    if (fileInputRef.current) {
      fileInputRef.current.value = '';
    }
  };

  // Handle paste event
  const handlePaste = async (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const items = e.clipboardData.items;
    
    for (let i = 0; i < items.length; i++) {
      const item = items[i];
      
      // Check if pasted item is an image
      if (item.type.startsWith('image/')) {
        e.preventDefault();
        
        const file = item.getAsFile();
        if (file) {
          await handleImageUpload(file);
        }
        break;
      }
    }
  };

  // Handle drag and drop
  const handleDrop = async (e: React.DragEvent<HTMLTextAreaElement>) => {
    e.preventDefault();
    
    const files = e.dataTransfer.files;
    if (files.length > 0) {
      const file = files[0];
      if (file.type.startsWith('image/')) {
        await handleImageUpload(file);
      }
    }
  };

  const handleDragOver = (e: React.DragEvent<HTMLTextAreaElement>) => {
    e.preventDefault();
  };

  return (
    <div>
      <div className="flex items-center justify-between mb-6">
        <div className="flex items-center gap-3">
          <h2 className="text-3xl font-bold tracking-tight">
            {isEditMode ? 'Edit' : 'New'} {contentType.label.toLowerCase()}
          </h2>
          {savingDraft && (
            <span className="inline-flex items-center gap-1 text-sm text-soft">
              <Loader2 className="animate-spin" size={14} />
              Saving draft...
            </span>
          )}
          {draftSaved && !savingDraft && (
            <span className="inline-flex items-center gap-1 text-sm text-accent">
              <Cloud size={14} />
              Draft saved
            </span>
          )}
        </div>
        {onCancel && (
          <button
            onClick={onCancel}
            className="p-2 text-soft hover:text-ink transition-colors"
            aria-label="Cancel"
          >
            <X size={20} />
          </button>
        )}
      </div>

      <form onSubmit={handleSubmit} className="space-y-6">
        {error && (
          <div role="alert" className="notice-error">
            {error}
          </div>
        )}

        {/* Title */}
        <div>
          <label htmlFor="title" className="label">
            Title *
          </label>
          <input
            id="title"
            type="text"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            required
            className="field"
            placeholder="Title"
            disabled={loading}
          />
        </div>

        {/* Category */}
        <div>
          <label htmlFor="category" className="label">
            Category
          </label>
          <input
            id="category"
            type="text"
            value={category}
            onChange={(e) => setCategory(e.target.value)}
            className="field"
            placeholder="e.g., Announcement, Tutorial, News (optional)"
            disabled={loading}
          />
        </div>

        {/* Description */}
        <div>
          <label htmlFor="description" className="label">
            Description
          </label>
          <textarea
            id="description"
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            rows={3}
            className="field resize-y"
            placeholder="One or two sentences (optional)"
            disabled={loading}
          />
          <p className="mt-2 text-xs text-soft">
            Shown in lists, search results and link previews
          </p>
        </div>

        {contentType.fields.map((field) => (
          <FieldInput
            key={field.name}
            field={field}
            value={fields[field.name]}
            onChange={(value) => setFields((old) => ({ ...old, [field.name]: value }))}
            disabled={loading}
          />
        ))}

        {/* Content Editor and Preview */}
        <div>
          <div className="flex items-center justify-between mb-2">
            <label htmlFor="content" className="font-medium">
              Content (Markdown){isPost && ' *'}
            </label>
            <div className="flex items-center gap-2">
              {/* Image upload button */}
              <input
                ref={fileInputRef}
                type="file"
                accept="image/png,image/jpeg,image/gif,image/webp,image/avif"
                onChange={handleFileInputChange}
                className="hidden"
                disabled={uploadingImage || loading}
              />
              <button
                type="button"
                onClick={() => fileInputRef.current?.click()}
                disabled={uploadingImage || loading}
                className="flex items-center gap-2 px-3 py-1.5 text-sm text-soft hover:text-ink hover:bg-tint rounded-lg transition-colors disabled:opacity-50 disabled:cursor-not-allowed"
                title="Upload image"
              >
                {uploadingImage ? (
                  <>
                    <Loader2 className="animate-spin" size={16} />
                    Uploading...
                  </>
                ) : (
                  <>
                    <ImageIcon size={16} />
                    Upload Image
                  </>
                )}
              </button>
              <button
                type="button"
                onClick={() => setShowPreview(!showPreview)}
                className="flex items-center gap-2 px-3 py-1.5 text-sm text-soft hover:text-ink hover:bg-tint rounded-lg transition-colors"
              >
                {showPreview ? (
                  <>
                    <EyeOff size={16} />
                    Hide Preview
                  </>
                ) : (
                  <>
                    <Eye size={16} />
                    Show Preview
                  </>
                )}
              </button>
            </div>
          </div>

          <div className={showPreview ? 'grid grid-cols-1 lg:grid-cols-2 gap-4' : ''}>
            {/* Editor */}
            <div className={showPreview ? '' : 'w-full'}>
              <textarea
                ref={textareaRef}
                id="content"
                value={content}
                onChange={(e) => setContent(e.target.value)}
                onPaste={handlePaste}
                onDrop={handleDrop}
                onDragOver={handleDragOver}
                required={isPost}
                rows={showPreview ? 20 : 15}
                className="field resize-y font-mono text-sm leading-relaxed"
                placeholder="Write your post content in Markdown format... You can paste images directly here!"
                disabled={loading || uploadingImage}
              />
              <p className="mt-2 text-xs text-soft">
                Supports GitHub Flavored Markdown: lists, tables, code blocks, etc.
              </p>
            </div>

            {/* Preview */}
            {showPreview && (
              <div className="border border-rule rounded-md p-4 overflow-y-auto max-h-[600px]">
                <div className="markdown-content">
                  {content ? (
                    <MarkdownRenderer content={content} />
                  ) : (
                    <p className="text-soft italic">Preview will appear here...</p>
                  )}
                </div>
              </div>
            )}
          </div>
        </div>

        {/* Submit Button */}
        <div className="flex items-center gap-4 pt-4 border-t border-rule">
          <button
            type="submit"
            disabled={loading || !title.trim() || (isPost && !content.trim())}
            className="btn-primary"
          >
            {loading ? (
              <>
                <Loader2 className="animate-spin" size={18} />
                {isEditMode ? 'Saving…' : 'Publishing…'}
              </>
            ) : (
              <>
                <Save size={18} />
                {isEditMode ? 'Save changes' : 'Publish'}
              </>
            )}
          </button>
          {onCancel && (
            <button
              type="button"
              onClick={onCancel}
              disabled={loading}
              className="btn"
            >
              Cancel
            </button>
          )}
        </div>
      </form>
    </div>
  );
}

