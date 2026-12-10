import { memo, useMemo, type MouseEvent } from 'react';
import type { Token } from 'marked';
import { copyText } from '../format';
import { useHighlightVersion } from '../highlight';
import { blockHtml, blocks, setMentionNames } from '../markdown';
import { splitNames } from '../mentions';

/** One top-level block. Its HTML is made again only when its own text changes. */
const Block = memo(
  function Block({ token }: { token: Token; stamp: string }) {
    return <div className="md-block" dangerouslySetInnerHTML={{ __html: blockHtml(token) }} />;
  },
  (a, b) => a.token.raw === b.token.raw && a.stamp === b.stamp,
);

function onClick(event: MouseEvent<HTMLDivElement>) {
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-copy]');
  if (!button) return;
  const code = button.closest('.code')?.querySelector('code')?.textContent ?? '';
  void copyText(code.replace(/\n$/, '')).then((ok) => {
    button.textContent = ok ? 'Copied' : 'Not copied';
    window.setTimeout(() => {
      button.textContent = 'Copy';
    }, 1400);
  });
}

export const Markdown = memo(function Markdown({ text, names }: { text: string; names: string }) {
  const colours = useHighlightVersion();
  const tokens = useMemo(() => {
    setMentionNames(splitNames(names));
    return blocks(text);
  }, [text, names]);
  const stamp = `${colours}|${names}`;
  return (
    <div className="md" onClick={onClick}>
      {tokens.map((token, i) => (
        <Block key={i} token={token} stamp={stamp} />
      ))}
    </div>
  );
});
