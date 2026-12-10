import { Fragment, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ArrowDown } from 'lucide-react';
import { openDialog, page, toLatest, toMessage } from '../bus';
import { dayKey, dayLabel } from '../format';
import { loadOlder, useStore } from '../store';
import { Mark, Spinner } from './bits';
import { MessageRow, OutgoingRow, PendingRow } from './Message';

/** How close to the bottom still counts as "at the newest message". */
const NEAR = 48;

export function Chat({ dock }: { dock: React.ReactNode }) {
  const messages = useStore((s) => s.messages);
  const outbox = useStore((s) => s.outbox);
  const loaded = useStore((s) => s.loaded);
  const more = useStore((s) => s.more);
  const loadingOlder = useStore((s) => s.loadingOlder);
  const names = useStore((s) => s.names);
  const busy = useStore((s) => s.app?.chief.busy ?? false);
  const hasProjects = useStore((s) => (s.app ? s.app.projects.length > 0 : null));

  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  // Where the chat was scrolled to, and how far it could scroll, when we last looked.
  const seen = useRef({ top: 0, max: 0 });
  const held = useRef<{ height: number; top: number } | null>(null);
  const [away, setAway] = useState(false);

  const last = messages[messages.length - 1];
  const pending = busy && !(last?.speaker === 'chief' && last.streaming);
  const empty = loaded && messages.length === 0 && outbox.length === 0 && !pending;

  const older = useCallback(() => {
    void loadOlder(() => {
      const el = scroller.current;
      if (el) held.current = { height: el.scrollHeight, top: el.scrollTop };
    });
  }, []);

  const look = useCallback((el: HTMLElement) => {
    seen.current = { top: el.scrollTop, max: el.scrollHeight - el.clientHeight };
  }, []);

  // After every change to what is shown: stay where the reader is.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    if (held.current) {
      // Older messages were put above: keep the same message under the reader's eyes.
      el.scrollTop = held.current.top + (el.scrollHeight - held.current.height);
      held.current = null;
    } else if (stick.current) {
      el.scrollTop = el.scrollHeight;
    }
    look(el);
  }, [messages, outbox, pending, look]);

  // The same when sizes change without a new message: a picture loads, the text box grows, the window resizes.
  useEffect(() => {
    const el = scroller.current;
    const inner = content.current;
    if (!el || !inner) return;
    const pin = () => {
      if (stick.current) el.scrollTop = el.scrollHeight;
      look(el);
      // The dock below lines up with the column above, whatever the scroll bar takes.
      el.parentElement?.style.setProperty('--bar', `${el.offsetWidth - el.clientWidth}px`);
    };
    const observer = new ResizeObserver(pin);
    observer.observe(el);
    observer.observe(inner);
    return () => observer.disconnect();
  }, [look]);

  const onScroll = useCallback(() => {
    const el = scroller.current;
    if (!el) return;
    const top = el.scrollTop;
    const max = el.scrollHeight - el.clientHeight;
    const toEnd = max - top;
    const movedUp = top < seen.current.top - 1;
    const resized = Math.abs(max - seen.current.max) > 1;
    // Only the reader moving up lets go of the newest message, however little: otherwise a slow
    // scroll could never get away from a streaming answer. When the sizes changed since we last
    // looked, a move up is the browser fitting the chat to its new height, not the reader, and
    // a scroll event that echoes our own pinning does not move up at all: neither lets go.
    if (movedUp && toEnd > 2 && !resized) stick.current = false;
    else if (!movedUp && toEnd < NEAR) stick.current = true;
    seen.current = { top, max };
    setAway(!stick.current);
    if (top < 400) older();
  }, [older]);

  // A chat shorter than the window cannot be scrolled to its top, so older messages are fetched here.
  useEffect(() => {
    const el = scroller.current;
    if (el && more && !loadingOlder && el.scrollHeight <= el.clientHeight + 400) older();
  }, [messages, more, loadingOlder, older]);

  const jump = useCallback(() => {
    const el = scroller.current;
    if (!el) return;
    stick.current = true;
    setAway(false);
    el.scrollTop = el.scrollHeight;
    look(el);
  }, [look]);

  useEffect(() => toLatest.on(jump), [jump]);

  useEffect(
    () =>
      page.on((direction) => {
        const el = scroller.current;
        if (!el) return;
        // Going back is the reader's own choice: let go at once, whatever else changes size in this moment.
        if (direction < 0 && el.scrollTop > 0) {
          stick.current = false;
          setAway(true);
        }
        el.scrollBy({ top: direction * el.clientHeight * 0.85 });
      }),
    [],
  );

  useEffect(
    () =>
      toMessage.on((id) => {
        const row = document.getElementById(`m-${id}`);
        if (!row) return;
        stick.current = false;
        setAway(true);
        row.scrollIntoView({ block: 'center' });
        row.classList.remove('found');
        void row.offsetWidth; // start the mark again when the same message is found twice
        row.classList.add('found');
        window.setTimeout(() => row.classList.remove('found'), 2200);
      }),
    [],
  );

  const now = Date.now();
  let day = 0;

  return (
    <>
      <div className="scroller" ref={scroller} onScroll={onScroll} tabIndex={-1}>
        <div className="column" ref={content}>
          {empty ? (
            <div className="welcome">
              <Mark size={28} />
              <h1>{hasProjects === false ? 'Add a project, then tell the Chief what you want built.' : 'Tell the Chief what you want built.'}</h1>
              <p>
                {hasProjects === false
                  ? 'A project is a Git repository and a folder on this computer. The Chief hands your request to that project’s coordinator and reports back here.'
                  : 'Type @ to name the project you mean. The Chief hands your request to its coordinator and reports back here.'}
              </p>
              {hasProjects === false && (
                <button type="button" className="btn primary" onClick={() => openDialog.emit('add')}>
                  Add project
                </button>
              )}
            </div>
          ) : (
            <div className="msgs" role="log" aria-label="Chat with the Chief">
              <div className="older" aria-live="polite">
                {loadingOlder && <Spinner />}
              </div>
              {messages.map((message, i) => {
                const key = dayKey(message.at);
                const divider = key !== day;
                day = key;
                return (
                  <Fragment key={message.id}>
                    {divider && (i > 0 || !more) && (
                      <div className="day">
                        <span>{dayLabel(message.at, now)}</span>
                      </div>
                    )}
                    <MessageRow message={message} names={names} last={i === messages.length - 1 && !outbox.length && !pending} />
                  </Fragment>
                );
              })}
              {outbox.map((entry) => (
                <OutgoingRow key={entry.key} entry={entry} names={names} />
              ))}
              {pending && <PendingRow />}
            </div>
          )}
        </div>
      </div>
      <div className="dock">
        <div className="column">
          {away && (
            <button type="button" className="jump" onClick={jump}>
              <ArrowDown size={15} /> Jump to latest
            </button>
          )}
          {dock}
        </div>
      </div>
    </>
  );
}
