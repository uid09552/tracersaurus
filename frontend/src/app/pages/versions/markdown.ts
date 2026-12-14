/**
 * Release notes are untrusted text. This reads a small subset of Markdown
 * (headings, paragraphs, lists, code, bold, italic, links) into a tree of
 * blocks and inline parts. The page draws the tree with Angular templates, so
 * the text is only ever interpolated as text: no HTML string is built or
 * parsed, nothing needs `innerHTML` and there is no `bypassSecurityTrust*`.
 * Links need http, https or mailto; Angular's URL sanitizer still checks the
 * `href` binding.
 */
export type Inline =
  | { t: 'text'; text: string }
  | { t: 'strong'; text: string }
  | { t: 'em'; text: string }
  | { t: 'code'; text: string }
  | { t: 'link'; text: string; href: string };

export type Block =
  | { t: 'heading'; level: number; inlines: Inline[] }
  | { t: 'p'; inlines: Inline[] }
  | { t: 'list'; ordered: boolean; items: Inline[][] }
  | { t: 'code'; text: string };

function safeUrl(url: string): boolean {
  return /^(https?:\/\/|mailto:)[^\s"'<>`]+$/i.test(url);
}

const INLINE = /`([^`]+)`|\*\*([^*]+)\*\*|\*([^*]+)\*|\[([^\]]+)\]\(([^)\s]+)\)/g;

function inlines(text: string): Inline[] {
  const parts: Inline[] = [];
  let last = 0;
  const push = (part: Inline) => {
    const before = parts.at(-1);
    if (part.t === 'text' && before?.t === 'text') before.text += part.text;
    else if (part.t !== 'text' || part.text !== '') parts.push(part);
  };
  for (const m of text.matchAll(INLINE)) {
    push({ t: 'text', text: text.slice(last, m.index) });
    if (m[1] !== undefined) push({ t: 'code', text: m[1] });
    else if (m[2] !== undefined) push({ t: 'strong', text: m[2] });
    else if (m[3] !== undefined) push({ t: 'em', text: m[3] });
    else if (safeUrl(m[5])) push({ t: 'link', text: m[4], href: m[5] });
    else push({ t: 'text', text: m[4] });
    last = m.index + m[0].length;
  }
  push({ t: 'text', text: text.slice(last) });
  return parts;
}

export function parseMarkdown(source: string): Block[] {
  const lines = source.replace(/\r\n?/g, '\n').split('\n');
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  let list: { ordered: boolean; items: Inline[][] } | null = null;
  let code: string[] | null = null;

  const flushParagraph = () => {
    if (paragraph.length) blocks.push({ t: 'p', inlines: inlines(paragraph.join(' ')) });
    paragraph = [];
  };
  const flushList = () => {
    if (list) blocks.push({ t: 'list', ...list });
    list = null;
  };

  for (const line of lines) {
    if (code !== null) {
      if (line.trimStart().startsWith('```')) {
        blocks.push({ t: 'code', text: code.join('\n') });
        code = null;
      } else {
        code.push(line);
      }
      continue;
    }
    if (line.trimStart().startsWith('```')) {
      flushParagraph();
      flushList();
      code = [];
      continue;
    }
    const heading = /^(#{1,6})\s+(.*)$/.exec(line);
    const bullet = /^\s*[-*]\s+(.*)$/.exec(line);
    const numbered = /^\s*\d+\.\s+(.*)$/.exec(line);
    const item = bullet ?? numbered;
    if (line.trim() === '') {
      flushParagraph();
      flushList();
    } else if (heading) {
      flushParagraph();
      flushList();
      blocks.push({ t: 'heading', level: heading[1].length, inlines: inlines(heading[2]) });
    } else if (item) {
      flushParagraph();
      const ordered = !bullet;
      if (list && list.ordered !== ordered) flushList();
      list ??= { ordered, items: [] };
      list.items.push(inlines(item[1]));
    } else {
      flushList();
      paragraph.push(line.trim());
    }
  }
  if (code !== null) blocks.push({ t: 'code', text: code.join('\n') });
  flushParagraph();
  flushList();
  return blocks;
}
