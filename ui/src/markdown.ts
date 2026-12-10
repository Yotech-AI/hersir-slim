// The Chief's answers: Markdown to safe HTML.
// An answer is cut into its top-level blocks (a paragraph, a list, a table, a code block), and each block
// becomes HTML on its own. While an answer streams only its last block changes, so only that one is redrawn.

import DOMPurify from 'dompurify';
import { Marked, Renderer, type Token, type TokenizerAndRendererExtension, type Tokens } from 'marked';
import { withToken } from './api';
import { highlight } from './highlight';
import { nameAt } from './mentions';

let names: string[] = [];

/** The project names that `@name` is checked against. Blocks made before a change must be made again. */
export function setMentionNames(list: string[]) {
  names = list;
}

export function escapeHtml(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

const mention: TokenizerAndRendererExtension = {
  name: 'mention',
  level: 'inline',
  start(src) {
    return src.indexOf('@');
  },
  tokenizer(src, tokens) {
    if (src[0] !== '@' || !names.length) return undefined;
    const last = tokens[tokens.length - 1];
    if (last?.type === 'text' && /[\p{L}\p{N}_-]$/u.test(last.raw)) return undefined; // an e-mail address, not a project
    const name = nameAt(src.slice(1), names);
    if (!name) return undefined;
    return { type: 'mention', raw: src.slice(0, name.length + 1), name };
  },
  renderer(token) {
    return `<span class="at">@${escapeHtml(String(token.name))}</span>`;
  },
};

const plain = Renderer.prototype;
const marked = new Marked({ gfm: true, breaks: false });

marked.use({
  extensions: [mention],
  renderer: {
    code({ text, lang }: Tokens.Code) {
      const language = (lang ?? '').trim().split(/\s+/)[0].toLowerCase();
      const body = highlight(text, language) ?? escapeHtml(text);
      return (
        `<div class="code"><div class="code-bar"><span class="code-lang">${escapeHtml(language)}</span>` +
        `<button type="button" class="code-copy" data-copy>Copy</button></div>` +
        `<pre><code>${body}\n</code></pre></div>`
      );
    },
    table(token: Tokens.Table) {
      return `<div class="table-wrap">${plain.table.call(this, token)}</div>`;
    },
    // HTML in an answer is shown as the text it is, never run as markup.
    html({ text }: Tokens.HTML | Tokens.Tag) {
      return escapeHtml(text);
    },
    // Nothing is fetched from the network: only the program's own uploads show as pictures.
    image({ href, text }: Tokens.Image) {
      if (href.startsWith('/api/uploads/')) return `<img src="${escapeHtml(withToken(href))}" alt="${escapeHtml(text)}">`;
      return `<a href="${escapeHtml(href)}">${escapeHtml(text || href)}</a>`;
    },
  },
});

DOMPurify.addHook('afterSanitizeAttributes', (node) => {
  if (node.tagName === 'A' && node.hasAttribute('href')) {
    node.setAttribute('target', '_blank');
    node.setAttribute('rel', 'noopener noreferrer');
  }
});

const CLEAN = {
  ALLOWED_TAGS: [
    'a', 'b', 'blockquote', 'br', 'button', 'code', 'del', 'div', 'em', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'hr', 'i',
    'img', 'input', 'li', 'ol', 'p', 'pre', 's', 'span', 'strong', 'table', 'tbody', 'td', 'th', 'thead', 'tr', 'ul',
  ],
  ALLOWED_ATTR: ['href', 'title', 'class', 'align', 'data-copy', 'type', 'checked', 'disabled', 'src', 'alt', 'start'],
};

/** The top-level blocks of a Markdown text. */
export function blocks(text: string): Token[] {
  return marked.lexer(text).filter((token) => token.type !== 'space' && token.type !== 'def');
}

export function blockHtml(token: Token): string {
  return DOMPurify.sanitize(marked.parser([token]), CLEAN);
}
