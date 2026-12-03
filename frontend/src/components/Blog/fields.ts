import type { ContentType, FieldValues } from '../../types';

/** What the inputs hold: text for everything except checkboxes */
export type FormFields = Record<string, string | boolean>;

export function toForm(type: ContentType, values: FieldValues): FormFields {
  const form: FormFields = {};
  for (const field of type.fields) {
    const value = values[field.name];
    if (field.type === 'boolean') {
      form[field.name] = value === true;
    } else if (Array.isArray(value)) {
      form[field.name] = value.join('\n');
    } else {
      form[field.name] = value === undefined || value === null ? '' : String(value);
    }
  }
  return form;
}

export function toValues(type: ContentType, form: FormFields): FieldValues {
  const values: FieldValues = {};
  for (const field of type.fields) {
    const value = form[field.name];
    if (typeof value === 'boolean') {
      values[field.name] = value;
    } else if (value?.trim()) {
      const text = value.trim();
      if (field.type === 'number') {
        values[field.name] = Number(text);
      } else if (field.type === 'list') {
        values[field.name] = text
          .split('\n')
          .map((item) => item.trim())
          .filter(Boolean);
      } else {
        values[field.name] = text;
      }
    }
  }
  return values;
}
