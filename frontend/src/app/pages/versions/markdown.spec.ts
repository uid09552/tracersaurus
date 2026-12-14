import { describe, expect, it } from 'vitest';
import { parseMarkdown } from './markdown';

describe('parseMarkdown', () => {
  it('parses headings, paragraphs and lists', () => {
    const blocks = parseMarkdown(
      '## 2.4.0\n\nAdds payouts.\n\n* one\n* two\n\n1. first\n2. second',
    );
    expect(blocks).toEqual([
      { t: 'heading', level: 2, inlines: [{ t: 'text', text: '2.4.0' }] },
      { t: 'p', inlines: [{ t: 'text', text: 'Adds payouts.' }] },
      {
        t: 'list',
        ordered: false,
        items: [[{ t: 'text', text: 'one' }], [{ t: 'text', text: 'two' }]],
      },
      {
        t: 'list',
        ordered: true,
        items: [[{ t: 'text', text: 'first' }], [{ t: 'text', text: 'second' }]],
      },
    ]);
  });

  it('parses emphasis, inline code and code blocks', () => {
    expect(parseMarkdown('a **b** and *c* and `d`')).toEqual([
      {
        t: 'p',
        inlines: [
          { t: 'text', text: 'a ' },
          { t: 'strong', text: 'b' },
          { t: 'text', text: ' and ' },
          { t: 'em', text: 'c' },
          { t: 'text', text: ' and ' },
          { t: 'code', text: 'd' },
        ],
      },
    ]);
    expect(parseMarkdown('```\n<b>x</b>\n```')).toEqual([{ t: 'code', text: '<b>x</b>' }]);
  });

  it('keeps raw HTML as plain text', () => {
    const blocks = parseMarkdown('<script>alert(1)</script>\n\n# <img src=x onerror=alert(1)>');
    expect(blocks).toEqual([
      { t: 'p', inlines: [{ t: 'text', text: '<script>alert(1)</script>' }] },
      { t: 'heading', level: 1, inlines: [{ t: 'text', text: '<img src=x onerror=alert(1)>' }] },
    ]);
  });

  it('links only http, https and mailto', () => {
    expect(parseMarkdown('[ok](https://example.com/a?b=1&c=2)')).toEqual([
      {
        t: 'p',
        inlines: [{ t: 'link', text: 'ok', href: 'https://example.com/a?b=1&c=2' }],
      },
    ]);
    for (const bad of ['javascript:alert(1)', 'data:text/html,x', 'JaVaScRiPt:alert(1)', '//x']) {
      const [block] = parseMarkdown(`[x](${bad})`);
      expect(JSON.stringify(block)).not.toContain('"link"');
      expect(JSON.stringify(block)).not.toContain('href');
    }
  });

  it('returns nothing for empty text', () => {
    expect(parseMarkdown('')).toEqual([]);
    expect(parseMarkdown('  \n\n ')).toEqual([]);
  });
});
