import { useCallback, useEffect, useState } from 'react';
import { api } from '../../services/api';
import type { ContentField, ContentType, FieldType } from '../../types';

const FIELD_TYPES: Record<FieldType, string> = {
  text: 'Text',
  textarea: 'Long text',
  url: 'Link',
  image: 'Image',
  number: 'Number',
  boolean: 'Yes or no',
  date: 'Date',
  select: 'Choice',
  list: 'List of texts',
};

const EMPTY: ContentType = { id: '', label: '', plural_label: '', slug: '', fields: [] };

const input =
  'w-full px-3 py-2 border border-gray-300 rounded-md focus:outline-none focus:ring-2 focus:ring-orange-500 disabled:bg-gray-100';

const toName = (label: string, separator: string) =>
  label
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, separator)
    .replace(new RegExp(`^[^a-z]+|${separator}+$`, 'g'), '');

export function ContentTypesPage() {
  const [types, setTypes] = useState<ContentType[]>([]);
  const [editing, setEditing] = useState<ContentType | null>(null);
  const [isNew, setIsNew] = useState(false);
  const [error, setError] = useState('');

  const load = useCallback(async () => {
    try {
      setTypes(await api.getContentTypes());
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to load content types');
    }
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  const open = (type: ContentType, create: boolean) => {
    setError('');
    setIsNew(create);
    setEditing(type);
  };

  const save = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editing) return;
    if (isNew && types.some((type) => type.id === editing.id)) {
      setError(`The ID "${editing.id}" is already used`);
      return;
    }
    try {
      await api.saveContentType(editing);
      setEditing(null);
      setError('');
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to save the content type');
    }
  };

  const remove = async (type: ContentType) => {
    if (!confirm(`Delete the content type "${type.label}"?`)) return;
    try {
      await api.deleteContentType(type.id);
      setError('');
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to delete the content type');
    }
  };

  const errorBox = error && (
    <div role="alert" className="mb-4 p-3 bg-red-50 border border-red-200 text-red-700 rounded">
      {error}
    </div>
  );

  if (editing) {
    const set = (changes: Partial<ContentType>) => setEditing({ ...editing, ...changes });
    const setField = (index: number, changes: Partial<ContentField>) =>
      set({ fields: editing.fields.map((field, i) => (i === index ? { ...field, ...changes } : field)) });
    const moveUp = (index: number) => {
      const fields = [...editing.fields];
      [fields[index - 1], fields[index]] = [fields[index], fields[index - 1]];
      set({ fields });
    };

    return (
      <form onSubmit={save} className="bg-white rounded-lg shadow p-6 space-y-6">
        <h2 className="text-lg font-medium text-gray-900">{isNew ? 'New content type' : editing.label}</h2>
        {errorBox}
        <div className="grid gap-4 sm:grid-cols-2">
          <label className="text-sm font-medium text-gray-700">
            Name
            <input
              className={input}
              required
              value={editing.label}
              onChange={(e) =>
                set({ label: e.target.value, ...(isNew && { id: toName(e.target.value, '-') }) })
              }
            />
          </label>
          <label className="text-sm font-medium text-gray-700">
            Plural name
            <input
              className={input}
              required
              value={editing.plural_label}
              onChange={(e) =>
                set({ plural_label: e.target.value, ...(isNew && { slug: toName(e.target.value, '-') }) })
              }
            />
          </label>
          <label className="text-sm font-medium text-gray-700">
            ID for themes and plugins
            <input
              className={input}
              required
              disabled={!isNew}
              value={editing.id}
              onChange={(e) => set({ id: e.target.value })}
            />
          </label>
          <label className="text-sm font-medium text-gray-700">
            Address, for example "projects" for /projects
            <input
              className={input}
              required
              value={editing.slug}
              onChange={(e) => set({ slug: e.target.value })}
            />
          </label>
        </div>

        <fieldset>
          <legend className="mb-2 font-medium text-gray-900">Fields</legend>
          <p className="mb-3 text-sm text-gray-500">
            Every entry also has a title, description, category and content.
          </p>
          <ul className="space-y-3">
            {editing.fields.map((field, index) => (
              <li key={index} className="grid gap-3 rounded-md border border-gray-200 p-3 sm:grid-cols-[1fr_1fr_10rem_auto]">
                <input
                  aria-label="Field label"
                  placeholder="Label"
                  className={input}
                  required
                  value={field.label}
                  onChange={(e) => setField(index, { label: e.target.value })}
                  onBlur={() => !field.name && setField(index, { name: toName(field.label, '_') })}
                />
                <input
                  aria-label="Field name"
                  placeholder="name"
                  className={`${input} font-mono text-sm`}
                  required
                  value={field.name}
                  onChange={(e) => setField(index, { name: e.target.value })}
                />
                <select
                  aria-label="Field type"
                  className={input}
                  value={field.type}
                  onChange={(e) => setField(index, { type: e.target.value as FieldType })}
                >
                  {Object.entries(FIELD_TYPES).map(([value, label]) => (
                    <option key={value} value={value}>
                      {label}
                    </option>
                  ))}
                </select>
                <div className="flex items-center gap-3 text-sm">
                  <label className="flex items-center gap-1.5">
                    <input
                      type="checkbox"
                      checked={field.required}
                      onChange={(e) => setField(index, { required: e.target.checked })}
                    />
                    Required
                  </label>
                  <button
                    type="button"
                    disabled={index === 0}
                    onClick={() => moveUp(index)}
                    className="text-gray-600 hover:underline disabled:text-gray-300"
                  >
                    Move up
                  </button>
                  <button
                    type="button"
                    onClick={() => set({ fields: editing.fields.filter((_, i) => i !== index) })}
                    className="text-red-700 hover:underline"
                  >
                    Remove
                  </button>
                </div>
                {field.type === 'select' && (
                  <label className="text-sm text-gray-700 sm:col-span-4">
                    Choices, one per line
                    <textarea
                      className={input}
                      rows={3}
                      required
                      value={field.options.join('\n')}
                      onChange={(e) => setField(index, { options: e.target.value.split('\n') })}
                    />
                  </label>
                )}
              </li>
            ))}
          </ul>
          <button
            type="button"
            onClick={() =>
              set({
                fields: [...editing.fields, { name: '', label: '', type: 'text', required: false, options: [] }],
              })
            }
            className="mt-3 px-3 py-1.5 border border-gray-300 rounded hover:bg-gray-50"
          >
            Add field
          </button>
        </fieldset>

        <div className="flex gap-3">
          <button type="submit" className="px-4 py-2 bg-orange-600 text-white rounded hover:bg-orange-700">
            Save
          </button>
          <button
            type="button"
            onClick={() => setEditing(null)}
            className="px-4 py-2 border border-gray-300 rounded hover:bg-gray-50"
          >
            Cancel
          </button>
        </div>
      </form>
    );
  }

  return (
    <div className="bg-white shadow-sm rounded-lg">
      <div className="flex items-center justify-between px-6 py-4 border-b border-gray-200">
        <h2 className="text-lg font-medium text-gray-900">Content types</h2>
        <button
          onClick={() => open(EMPTY, true)}
          className="px-4 py-2 bg-orange-600 text-white rounded hover:bg-orange-700"
        >
          New content type
        </button>
      </div>
      {error && <div className="px-6 pt-4">{errorBox}</div>}
      <ul className="divide-y divide-gray-200">
        {types.map((type) => (
          <li key={type.id} className="flex flex-wrap items-center gap-x-6 gap-y-1 px-6 py-4">
            <div className="flex-1 min-w-60">
              <div className="font-medium text-gray-900">{type.plural_label}</div>
              <div className="text-sm text-gray-500">
                /{type.slug}
                {type.fields.length > 0 && `, ${type.fields.map((field) => field.label).join(', ')}`}
              </div>
            </div>
            {type.id === 'post' ? (
              <span className="text-sm text-gray-500">Built in</span>
            ) : type.plugin ? (
              <span className="text-sm text-gray-500">From {type.plugin}</span>
            ) : (
              <div className="flex gap-2">
                <button
                  onClick={() => open(type, false)}
                  className="px-3 py-1 bg-gray-100 text-gray-800 rounded text-sm hover:bg-gray-200"
                >
                  Edit
                </button>
                <button
                  onClick={() => remove(type)}
                  className="px-3 py-1 bg-red-100 text-red-800 rounded text-sm hover:bg-red-200"
                >
                  Delete
                </button>
              </div>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
