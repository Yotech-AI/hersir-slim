import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { CornerDownLeft, Search as SearchIcon } from 'lucide-react';
import { api, errorText } from '../api';
import { toMessage } from '../bus';
import { when } from '../format';
import { getSnapshot } from '../store';
import type { Message, MessagePage } from '../types';
import { Dialog } from './Dialog';

const LIMIT = 30;
const SPEAKER: Record<string, string> = { user: 'You', chief: 'Chief', note: 'Note' };

export function Search({ open, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <Dialog open={open} onClose={onClose} title="Search the chat" bare className="search">
      <SearchBody onClose={onClose} />
    </Dialog>
  );
}

/** `text` with every place `query` occurs marked. */
function marked(text: string, query: string): ReactNode[] {
  const out: ReactNode[] = [];
  const lower = text.toLowerCase();
  const q = query.toLowerCase();
  let from = 0;
  let at = q ? lower.indexOf(q) : -1;
  while (at !== -1) {
    if (at > from) out.push(text.slice(from, at));
    out.push(<mark key={at}>{text.slice(at, at + q.length)}</mark>);
    from = at + q.length;
    at = lower.indexOf(q, from);
  }
  if (from < text.length) out.push(text.slice(from));
  return out;
}

/** Markdown's marks taken out, for a line of plain text. */
function unmarked(text: string): string {
  return text
    .replace(/```[\w-]*/g, '')
    .replace(/[*`]+/g, '')
    .replace(/^\s*(#+|>|\|?[-:| ]{3,}\|?)\s*/gm, '')
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1');
}

/** A line or two around the first place the text was found. */
function snippet(text: string, query: string): string {
  const flat = unmarked(text).replace(/\s+/g, ' ').trim();
  const at = flat.toLowerCase().indexOf(query.toLowerCase());
  if (at <= 70) return flat.slice(0, 220) + (flat.length > 220 ? '…' : '');
  const start = flat.lastIndexOf(' ', at - 50);
  const cut = flat.slice(start === -1 ? at - 50 : start + 1, at + 170);
  return '…' + cut + (at + 170 < flat.length ? '…' : '');
}

function SearchBody({ onClose }: { onClose: () => void }) {
  const [query, setQuery] = useState('');
  const [found, setFound] = useState<{ query: string; messages: Message[]; more: boolean } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [active, setActive] = useState(0);
  const [unfolded, setUnfolded] = useState<number | null>(null);
  const list = useRef<HTMLUListElement>(null);

  const wanted = query.trim();

  useEffect(() => {
    if (!wanted) {
      setFound(null);
      setProblem(null);
      return;
    }
    const abort = new AbortController();
    const timer = window.setTimeout(() => {
      api<MessagePage>(`messages?q=${encodeURIComponent(wanted)}&limit=${LIMIT}`, { signal: abort.signal }).then(
        (answer) => {
          setFound({ query: wanted, messages: answer.messages.slice().reverse(), more: answer.more });
          setProblem(null);
          setActive(0);
          setUnfolded(null);
        },
        (error) => {
          if ((error as Error).name !== 'AbortError') setProblem(errorText(error));
        },
      );
    }, 110);
    return () => {
      window.clearTimeout(timer);
      abort.abort();
    };
  }, [wanted]);

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [active]);

  const results = found?.messages ?? [];
  const onScreen = (id: number) => getSnapshot().messages.some((m) => m.id === id);

  const pick = (message: Message) => {
    if (onScreen(message.id)) {
      onClose();
      // Wait for the dialog to be gone, so the chat can scroll.
      requestAnimationFrame(() => toMessage.emit(message.id));
    } else {
      setUnfolded((was) => (was === message.id ? null : message.id));
    }
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (!results.length) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      setActive((at) => (at + (event.key === 'ArrowDown' ? 1 : -1) + results.length) % results.length);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      pick(results[Math.min(active, results.length - 1)]);
    }
  };

  return (
    <div className="search-body" onKeyDown={onKeyDown}>
      <div className="search-field">
        <SearchIcon size={18} />
        <input
          data-autofocus
          type="text"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder="Search the whole chat"
          aria-label="Search the whole chat"
          aria-controls="search-results"
          aria-activedescendant={results.length ? `found-${results[Math.min(active, results.length - 1)].id}` : undefined}
          autoComplete="off"
          spellCheck={false}
        />
        <kbd>Esc</kbd>
      </div>

      {problem && (
        <p className="search-note" role="alert">
          {problem}
        </p>
      )}
      {!problem && found && !results.length && <p className="search-note">Nothing in the chat contains “{found.query}”.</p>}

      {results.length > 0 && found && (
        <>
          <ul className="search-results" id="search-results" role="listbox" aria-label="Messages found" ref={list}>
            {results.map((message, i) => {
              const here = onScreen(message.id);
              const open = unfolded === message.id;
              return (
                <li
                  key={message.id}
                  id={`found-${message.id}`}
                  role="option"
                  aria-selected={i === active}
                  className={open ? 'found-row open' : 'found-row'}
                  onMouseMove={() => i !== active && setActive(i)}
                  onClick={() => pick(message)}
                >
                  <div className="found-meta">
                    <span className="found-who">{SPEAKER[message.speaker] ?? message.speaker}</span>
                    <span>{when(message.at)}</span>
                    {here ? (
                      <span className="found-go">
                        Go to message <CornerDownLeft size={12} />
                      </span>
                    ) : (
                      <span className="found-far">{open ? 'Not on screen' : 'Not on screen: open here'}</span>
                    )}
                  </div>
                  <div className="found-text">{marked(open ? message.text : snippet(message.text, found.query), found.query)}</div>
                </li>
              );
            })}
          </ul>
          {found.more && <p className="search-note">These are the newest {LIMIT} matches. Type more to narrow it down.</p>}
        </>
      )}
    </div>
  );
}
