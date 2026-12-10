import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ClipboardEvent, type KeyboardEvent } from 'react';
import { ArrowUp, FileText, Plus, Square, X } from 'lucide-react';
import { api, errorText } from '../api';
import { focusBox, mention, page, toLatest } from '../bus';
import { STATUS_LABEL, plural } from '../format';
import { typedMention } from '../mentions';
import { sendMessage, stopChief, useStore } from '../store';
import type { Attachment, Project } from '../types';
import { Spinner, StatusDot } from './bits';
import { Picker } from './Picker';

/** A file picked, pasted or dropped, on its way to the program or already there. */
interface Draft {
  key: string;
  name: string;
  image: boolean;
  preview: string | null;
  status: 'uploading' | 'done' | 'error';
  uploaded: Attachment | null;
  error: string | null;
}

const NO_PROJECTS: Project[] = [];
const MAX_HEIGHT = 240;
let drafts = 0;

function matching(projects: Project[], query: string): Project[] {
  const q = query.toLowerCase();
  const starts: Project[] = [];
  const contains: Project[] = [];
  for (const project of projects) {
    const name = project.name.toLowerCase();
    if (name.startsWith(q)) starts.push(project);
    else if (name.includes(q)) contains.push(project);
  }
  return [...starts, ...contains];
}

export function Composer() {
  const busy = useStore((s) => s.app?.chief.busy ?? false);
  const queued = useStore((s) => s.app?.chief.waiting ?? 0);
  const projects = useStore((s) => s.app?.projects) ?? NO_PROJECTS;

  const [text, setText] = useState('');
  const [caret, setCaret] = useState(0);
  const [focused, setFocused] = useState(false);
  const [choice, setChoice] = useState(0);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [files, setFiles] = useState<Draft[]>([]);
  const [dropping, setDropping] = useState(false);

  const area = useRef<HTMLTextAreaElement>(null);
  const chooser = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const nextCaret = useRef<number | null>(null);

  // ---------------------------------------------------------------- the @ list

  const typed = useMemo(() => (focused ? typedMention(text, caret) : null), [focused, text, caret]);
  const matches = useMemo(() => (typed ? matching(projects, typed.query) : []), [typed, projects]);
  const typedKey = typed ? `${typed.start}:${typed.query}` : null;
  const listOpen = matches.length > 0 && typedKey !== dismissed;
  const active = Math.min(choice, matches.length - 1);

  const choose = (project: Project) => {
    if (!typed) return;
    const after = text.slice(caret);
    const insert = `@${project.name}${after.startsWith(' ') ? '' : ' '}`;
    const next = text.slice(0, typed.start) + insert + after;
    nextCaret.current = typed.start + project.name.length + 2;
    setText(next);
    setChoice(0);
  };

  useEffect(() => {
    if (listOpen) list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [listOpen, active]);

  // ---------------------------------------------------------------- the text box

  // Grows with what is typed, up to a limit, then scrolls.
  useLayoutEffect(() => {
    const el = area.current;
    if (!el) return;
    el.style.height = 'auto';
    const height = Math.min(el.scrollHeight, MAX_HEIGHT);
    el.style.height = `${height}px`;
    el.style.overflowY = el.scrollHeight > MAX_HEIGHT ? 'auto' : 'hidden';
    if (nextCaret.current !== null) {
      el.focus();
      el.setSelectionRange(nextCaret.current, nextCaret.current);
      setCaret(nextCaret.current);
      nextCaret.current = null;
    }
  }, [text]);

  useEffect(() => {
    area.current?.focus();
    return focusBox.on(() => area.current?.focus());
  }, []);

  // A click on a project in the side strip.
  useEffect(
    () =>
      mention.on((name) => {
        const el = area.current;
        if (!el) return;
        const value = el.value;
        const start = el.selectionStart ?? value.length;
        const end = el.selectionEnd ?? start;
        const before = value.slice(0, start);
        const after = value.slice(end);
        const insert = `${before && !/\s$/.test(before) ? ' ' : ''}@${name}${after.startsWith(' ') ? '' : ' '}`;
        nextCaret.current = before.length + insert.length + (after.startsWith(' ') ? 1 : 0);
        setText(before + insert + after);
        el.focus();
      }),
    [],
  );

  // ---------------------------------------------------------------- files

  const attach = useCallback((picked: File[]) => {
    if (!picked.length) return;
    const fresh = picked.map((file) => {
      const image = file.type.startsWith('image/');
      const draft: Draft = {
        key: `f${++drafts}`,
        name: file.name || (image ? 'Pasted image' : 'Pasted file'),
        image,
        preview: image ? URL.createObjectURL(file) : null,
        status: 'uploading',
        uploaded: null,
        error: null,
      };
      const form = new FormData();
      form.append('file', file, draft.name);
      api<Attachment>('upload', { form }).then(
        (uploaded) => setFiles((all) => all.map((f) => (f.key === draft.key ? { ...f, status: 'done', uploaded } : f))),
        (error) => setFiles((all) => all.map((f) => (f.key === draft.key ? { ...f, status: 'error', error: errorText(error) } : f))),
      );
      return draft;
    });
    setFiles((all) => [...all, ...fresh]);
    area.current?.focus();
  }, []);

  const remove = (key: string) => {
    setFiles((all) => {
      const gone = all.find((f) => f.key === key);
      if (gone?.preview) URL.revokeObjectURL(gone.preview);
      return all.filter((f) => f.key !== key);
    });
    area.current?.focus();
  };

  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const pasted = Array.from(event.clipboardData.files);
    if (!pasted.length) return;
    event.preventDefault();
    attach(pasted);
  };

  // Files dropped anywhere on the page land in the text box.
  useEffect(() => {
    let depth = 0;
    const carriesFiles = (event: DragEvent) => Array.from(event.dataTransfer?.types ?? []).includes('Files');
    const enter = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      depth++;
      setDropping(true);
    };
    const over = (event: DragEvent) => {
      if (carriesFiles(event)) event.preventDefault();
    };
    const leave = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      depth = Math.max(0, depth - 1);
      if (!depth) setDropping(false);
    };
    const drop = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      depth = 0;
      setDropping(false);
      if (document.querySelector('dialog[open]')) return;
      attach(Array.from(event.dataTransfer?.files ?? []));
    };
    window.addEventListener('dragenter', enter);
    window.addEventListener('dragover', over);
    window.addEventListener('dragleave', leave);
    window.addEventListener('drop', drop);
    return () => {
      window.removeEventListener('dragenter', enter);
      window.removeEventListener('dragover', over);
      window.removeEventListener('dragleave', leave);
      window.removeEventListener('drop', drop);
    };
  }, [attach]);

  // ---------------------------------------------------------------- sending

  const uploading = files.some((f) => f.status === 'uploading');
  const broken = files.some((f) => f.status === 'error');
  const hasContent = text.trim() !== '' || files.length > 0;
  const canSend = hasContent && !uploading && !broken;

  const send = () => {
    if (!canSend) return;
    sendMessage(
      text.replace(/\s+$/, ''),
      files.flatMap((f) => (f.uploaded ? [f.uploaded] : [])),
    );
    for (const f of files) if (f.preview) URL.revokeObjectURL(f.preview);
    setText('');
    setFiles([]);
    setCaret(0);
    setDismissed(null);
    toLatest.emit();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return; // still choosing characters
    if (listOpen) {
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        const step = event.key === 'ArrowDown' ? 1 : -1;
        setChoice((active + step + matches.length) % matches.length);
        return;
      }
      if (event.key === 'Enter' || event.key === 'Tab') {
        event.preventDefault();
        choose(matches[active]);
        return;
      }
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        setDismissed(typedKey);
        return;
      }
    }
    if (event.key === 'Enter' && !event.shiftKey && !event.altKey) {
      event.preventDefault();
      send();
      return;
    }
    if (event.key === 'PageUp' || event.key === 'PageDown') {
      event.preventDefault();
      page.emit(event.key === 'PageUp' ? -1 : 1);
    }
  };

  const sendTitle = uploading ? 'Wait for the files to finish uploading' : broken ? 'Remove the file that failed first' : 'Send';

  return (
    <div className="composer-wrap">
      {listOpen && (
        <div className="pop mention-pop" id="mention-list" role="listbox" aria-label="Projects" ref={list}>
          {matches.map((project, i) => (
            <div
              key={project.id}
              id={`mention-${project.id}`}
              role="option"
              aria-selected={i === active}
              className="mention-option"
              onMouseDown={(event) => event.preventDefault()}
              onMouseMove={() => i !== active && setChoice(i)}
              onClick={() => choose(project)}
            >
              <StatusDot status={project.status} />
              <span className="mention-name">{project.name}</span>
              <span className="mention-status">{STATUS_LABEL[project.status] ?? project.status}</span>
            </div>
          ))}
        </div>
      )}

      <form
        className="composer"
        onSubmit={(event) => {
          event.preventDefault();
          send();
        }}
        onClick={(event) => {
          if (event.target === event.currentTarget) area.current?.focus();
        }}
      >
        {files.length > 0 && (
          <ul className="drafts" aria-label="Files to send">
            {files.map((f) => (
              <li key={f.key} className={`draft ${f.image ? 'image' : 'file'} ${f.status}`} title={f.error ?? f.name}>
                {f.image && f.preview ? <img src={f.preview} alt={f.name} /> : <FileText size={16} />}
                {!f.image && (
                  <span className="draft-text">
                    <span className="draft-name">{f.name}</span>
                    {f.status === 'error' && <span className="draft-error">{f.error}</span>}
                  </span>
                )}
                {f.status === 'uploading' && (
                  <span className="draft-busy">
                    <Spinner />
                    <span className="sr-only">Uploading {f.name}</span>
                  </span>
                )}
                {f.image && f.status === 'error' && <span className="draft-failed">Failed</span>}
                <button type="button" className="draft-remove" aria-label={`Remove ${f.name}`} onClick={() => remove(f.key)}>
                  <X size={12} strokeWidth={2.5} />
                </button>
              </li>
            ))}
          </ul>
        )}

        <textarea
          ref={area}
          rows={1}
          value={text}
          placeholder="Message the Chief. Type @ to name a project."
          aria-label="Message the Chief"
          aria-autocomplete="list"
          aria-expanded={listOpen}
          aria-controls={listOpen ? 'mention-list' : undefined}
          aria-activedescendant={listOpen ? `mention-${matches[active].id}` : undefined}
          role="combobox"
          spellCheck
          onChange={(event) => {
            setText(event.target.value);
            setCaret(event.target.selectionStart);
            setChoice(0);
          }}
          onSelect={(event) => setCaret(event.currentTarget.selectionStart)}
          onFocus={() => setFocused(true)}
          onBlur={() => setFocused(false)}
          onKeyDown={onKeyDown}
          onPaste={onPaste}
        />

        <div className="composer-row">
          <input
            ref={chooser}
            type="file"
            multiple
            hidden
            tabIndex={-1}
            onChange={(event) => {
              attach(Array.from(event.target.files ?? []));
              event.target.value = '';
            }}
          />
          <button type="button" className="icon-btn" aria-label="Attach files" title="Attach files" onClick={() => chooser.current?.click()}>
            <Plus size={19} />
          </button>
          <Picker />
          <span className="composer-space" />
          {queued > 0 && (
            <span className="queued" title="Sent while the Chief was busy. It reads them when this turn ends.">
              {plural(queued, 'message')} waiting
            </span>
          )}
          {busy ? (
            <button type="button" className="send stop" aria-label="Stop the Chief" title="Stop (Esc)" onClick={() => void stopChief()}>
              <Square size={13} fill="currentColor" strokeWidth={0} />
            </button>
          ) : (
            <button type="submit" className="send" aria-label="Send" title={sendTitle} disabled={!canSend}>
              <ArrowUp size={18} strokeWidth={2.4} />
            </button>
          )}
        </div>
      </form>

      {dropping && (
        <div className="drop-veil" aria-hidden="true">
          <div className="drop-card">Drop files to attach them</div>
        </div>
      )}
    </div>
  );
}
