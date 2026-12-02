import { describe, expect, it } from 'vitest';
import { render } from '@testing-library/react';
import { MarkdownRenderer } from './MarkdownRenderer';

describe('MarkdownRenderer', () => {
  it('removes active content from raw HTML', () => {
    const { container } = render(
      <MarkdownRenderer content={'<iframe srcdoc="<script>1</script>"></iframe>\n\n<b onclick="x()">bold</b>'} />
    );
    expect(container.querySelector('iframe')).toBeNull();
    expect(container.querySelector('b')?.getAttribute('onclick')).toBeNull();
  });

  it('still highlights code', () => {
    const { container } = render(<MarkdownRenderer content={'```js\nconst a = 1;\n```'} />);
    expect(container.querySelector('.hljs-keyword')).not.toBeNull();
  });
});
