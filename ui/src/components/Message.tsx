import { memo, useState } from 'react';
import { Check, Copy, FileText, RotateCcw, X } from 'lucide-react';
import { withToken } from '../api';
import { copyText, when, whenExact } from '../format';
import { splitMentions, splitNames } from '../mentions';
import { dropMessage, retryMessage, type Outgoing } from '../store';
import type { Attachment, Message } from '../types';
import { InlineCode, Mark } from './bits';
import { Markdown } from './Markdown';

function CopyButton({ text }: { text: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      className="act"
      aria-label={done ? 'Copied' : 'Copy message'}
      title={done ? 'Copied' : 'Copy'}
      onClick={() => {
        void copyText(text).then((ok) => {
          if (!ok) return;
          setDone(true);
          window.setTimeout(() => setDone(false), 1400);
        });
      }}
    >
      {done ? <Check size={15} /> : <Copy size={15} />}
    </button>
  );
}

function Attachments({ list }: { list: Attachment[] }) {
  if (!list.length) return null;
  return (
    <div className="attached">
      {list.map((a) =>
        a.kind === 'image' ? (
          <a key={a.id} className="attached-image" href={withToken(a.url)} target="_blank" rel="noreferrer" title={a.name}>
            <img src={withToken(a.url)} alt={a.name} />
          </a>
        ) : (
          <a key={a.id} className="attached-file" href={withToken(a.url)} target="_blank" rel="noreferrer" title={a.name}>
            <FileText size={15} />
            <span>{a.name}</span>
          </a>
        ),
      )}
    </div>
  );
}

/** Your own words, as written, with `@project` shown as a chip where it names a project. */
function Plain({ text, names }: { text: string; names: string }) {
  const parts = splitMentions(text, splitNames(names));
  return (
    <>
      {parts.map((part, i) =>
        typeof part === 'string' ? (
          part
        ) : (
          <span key={i} className="at">
            @{part.mention}
          </span>
        ),
      )}
    </>
  );
}

interface RowProps {
  message: Message;
  names: string;
  /** The newest message keeps its actions in view. */
  last: boolean;
}

export const MessageRow = memo(function MessageRow({ message, names, last }: RowProps) {
  const { speaker, text, streaming } = message;

  if (speaker === 'note') {
    return (
      <div className="msg note" id={`m-${message.id}`} title={whenExact(message.at)}>
        <p>
          <InlineCode text={text} />
        </p>
      </div>
    );
  }

  if (speaker === 'user') {
    return (
      <div className={last ? 'msg user last' : 'msg user'} id={`m-${message.id}`}>
        <Attachments list={message.attachments} />
        {text && (
          <div className="bubble">
            <Plain text={text} names={names} />
          </div>
        )}
        <div className="acts">
          <time dateTime={new Date(message.at).toISOString()} title={whenExact(message.at)}>
            {when(message.at)}
          </time>
          {text && <CopyButton text={text} />}
        </div>
      </div>
    );
  }

  return (
    <div className={`msg chief${last ? ' last' : ''}${streaming ? ' streaming' : ''}`} id={`m-${message.id}`}>
      <span className="chief-mark">
        <Mark live={streaming} />
      </span>
      <span className="sr-only">Chief</span>
      {text ? <Markdown text={text} names={names} /> : <div className="md thinking">Thinking…</div>}
      <Attachments list={message.attachments} />
      <div className="acts" aria-hidden={streaming || undefined}>
        {!streaming && (
          <>
            <CopyButton text={text} />
            <time dateTime={new Date(message.at).toISOString()} title={whenExact(message.at)}>
              {when(message.at)}
            </time>
          </>
        )}
      </div>
    </div>
  );
});

/** A message of yours on its way, or one that did not arrive. */
export const OutgoingRow = memo(function OutgoingRow({ entry, names }: { entry: Outgoing; names: string }) {
  return (
    <div className={entry.failed ? 'msg user failed last' : 'msg user sending'}>
      <Attachments list={entry.attachments} />
      {entry.text && (
        <div className="bubble">
          <Plain text={entry.text} names={names} />
        </div>
      )}
      <div className="acts">
        {entry.failed && (
          <>
            <span className="failed-text" role="alert">
              Not sent. {entry.failed}
            </span>
            <button type="button" className="act wide" onClick={() => retryMessage(entry.key)}>
              <RotateCcw size={14} /> Try again
            </button>
            <button type="button" className="act" aria-label="Remove this message" title="Remove" onClick={() => dropMessage(entry.key)}>
              <X size={15} />
            </button>
          </>
        )}
      </div>
    </div>
  );
});

/**
 * The Chief has started a turn but has not written anything yet: its CLI takes some seconds to start.
 * It has the shape of an answer of one line, so nothing moves when the first words arrive.
 */
export function PendingRow() {
  return (
    <div className="msg chief streaming">
      <span className="chief-mark">
        <Mark live />
      </span>
      <div className="md thinking" role="status">
        Thinking…
      </div>
      <div className="acts" />
    </div>
  );
}
