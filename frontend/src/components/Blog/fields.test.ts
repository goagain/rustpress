import { describe, expect, it } from 'vitest';
import { toForm, toValues } from './fields';
import type { ContentType, FieldType } from '../../types';

const field = (name: string, type: FieldType) => ({ name, label: name, type, required: false, options: [] });
const product: ContentType = {
  id: 'product',
  label: 'Product',
  plural_label: 'Products',
  slug: 'products',
  fields: [field('price', 'number'), field('sold', 'boolean'), field('tags', 'list'), field('link', 'url')],
};

describe('content type fields', () => {
  it('keeps values when they are edited and saved again', () => {
    const values = { price: 0, sold: true, tags: ['a, b', 'c'], link: 'https://a.example' };
    expect(toValues(product, toForm(product, values))).toEqual(values);
  });

  it('leaves out empty values and fields that no longer exist', () => {
    const form = toForm(product, { removed: 'x' });
    expect(form).toEqual({ price: '', sold: false, tags: '', link: '' });
    expect(toValues(product, { ...form, tags: ' \n ' })).toEqual({ sold: false });
  });
});
