import { useState } from 'react';
import { api } from '../../services/api';
import type { ContentField } from '../../types';

interface FieldInputProps {
  field: ContentField;
  value: string | boolean;
  onChange: (value: string | boolean) => void;
  disabled?: boolean;
}

const INPUT_TYPES: Partial<Record<ContentField['type'], string>> = {
  url: 'url',
  number: 'number',
  date: 'date',
};

export function FieldInput({ field, value, onChange, disabled }: FieldInputProps) {
  const [uploading, setUploading] = useState(false);
  const [error, setError] = useState('');
  const id = `field-${field.name}`;

  if (field.type === 'boolean') {
    return (
      <div>
        <label className="flex items-center gap-2.5 font-medium">
          <input
            type="checkbox"
            checked={value === true}
            onChange={(e) => onChange(e.target.checked)}
            disabled={disabled}
            className="size-4 accent-accent"
          />
          {field.label}
        </label>
        {field.description && <p className="mt-1.5 text-sm text-soft">{field.description}</p>}
      </div>
    );
  }

  const text = String(value ?? '');
  const common = { id, value: text, required: field.required, disabled, className: 'field' };

  const handleUpload = async (file: File | undefined) => {
    if (!file) return;
    setUploading(true);
    setError('');
    try {
      onChange((await api.uploadImage(file)).url);
    } catch {
      setError('The image could not be uploaded. Use a PNG, JPEG, GIF, WebP or AVIF file.');
    } finally {
      setUploading(false);
    }
  };

  return (
    <div>
      <label htmlFor={id} className="label">
        {field.label}
        {field.required && ' *'}
      </label>
      {field.type === 'textarea' || field.type === 'list' ? (
        <textarea {...common} rows={field.type === 'list' ? 3 : 5} onChange={(e) => onChange(e.target.value)} />
      ) : field.type === 'select' ? (
        <select {...common} onChange={(e) => onChange(e.target.value)}>
          <option value=""></option>
          {field.options.map((option) => (
            <option key={option}>{option}</option>
          ))}
        </select>
      ) : (
        <input
          {...common}
          type={INPUT_TYPES[field.type] ?? 'text'}
          step={field.type === 'number' ? 'any' : undefined}
          onChange={(e) => onChange(e.target.value)}
        />
      )}
      {field.type === 'image' && (
        <div className="mt-2 flex items-center gap-4">
          <label className="btn">
            {uploading ? 'Uploading…' : 'Upload image'}
            <input
              type="file"
              accept="image/png,image/jpeg,image/gif,image/webp,image/avif"
              onChange={(e) => handleUpload(e.target.files?.[0])}
              disabled={disabled || uploading}
              className="sr-only"
            />
          </label>
          {text && <img src={text} alt="" className="h-12 rounded" />}
        </div>
      )}
      {error && <p className="mt-1.5 text-sm text-danger">{error}</p>}
      {(field.description || field.type === 'list') && (
        <p className="mt-1.5 text-sm text-soft">{field.description || 'One per line'}</p>
      )}
    </div>
  );
}
