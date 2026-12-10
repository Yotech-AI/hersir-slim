import { useEffect, useState } from 'react';
import { PanelLeft, Search as SearchIcon, X } from 'lucide-react';
import { focusBox, openDialog } from './bus';
import { dismissProblem, getSnapshot, stopChief, useStore } from './store';
import { AddProject } from './components/AddProject';
import { Chat } from './components/Chat';
import { ClearChat } from './components/ClearChat';
import { Composer } from './components/Composer';
import { Questions } from './components/Questions';
import { Search } from './components/Search';
import { Strip } from './components/Strip';
import { Usage } from './components/Usage';
import { Work } from './components/Work';

const STRIP_KEY = 'hersir-slim.strip';
const MAC = /Mac|iPhone|iPad/.test(navigator.platform);

type DialogName = 'add' | 'usage' | 'clear' | 'search';

function rememberedFold(): boolean {
  try {
    const kept = localStorage.getItem(STRIP_KEY);
    if (kept) return kept === 'folded';
  } catch {
    /* nothing remembered */
  }
  return window.innerWidth < 760;
}

export function App() {
  const auth = useStore((s) => s.auth);
  if (auth === 'missing') {
    return (
      <main className="no-key">
        <p>
          Open Hersir Slim with <code>hersir-slim open</code>.
        </p>
      </main>
    );
  }
  return <Shell />;
}

// Made once: the chat re-renders while an answer streams, and this must not re-render with it.
const dock = (
  <>
    <Questions />
    <Work />
    <Composer />
  </>
);

function Shell() {
  const [folded, setFolded] = useState(rememberedFold);
  const [dialog, setDialog] = useState<DialogName | null>(null);
  const online = useStore((s) => s.online);
  const problem = useStore((s) => s.problem);
  const needsYou = useStore((s) => s.app?.projects.some((p) => p.status === 'asks' || p.status === 'waiting') ?? false);

  useEffect(() => openDialog.on(setDialog), []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const dialogOpen = document.querySelector('dialog[open]') !== null;
      if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setDialog('search');
        return;
      }
      if (dialogOpen || event.defaultPrevented) return;
      if (event.key === 'Escape') {
        if (getSnapshot().app?.chief.busy) void stopChief();
        return;
      }
      // Typing with the keyboard nowhere in particular goes to the text box.
      const target = event.target as HTMLElement | null;
      const nowhere = !target || target === document.body || target.classList.contains('scroller');
      if (nowhere && event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) focusBox.emit();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const fold = () => {
    setFolded((was) => {
      try {
        localStorage.setItem(STRIP_KEY, was ? 'open' : 'folded');
      } catch {
        /* not remembered, still folded */
      }
      return !was;
    });
  };

  const close = () => setDialog(null);

  return (
    <div className={folded ? 'app folded' : 'app'}>
      {!folded && <Strip />}
      <main className="main">
        <div className="topbar">
          <button
            type="button"
            className="icon-btn"
            aria-label={folded ? 'Show the projects' : 'Hide the projects'}
            aria-expanded={!folded}
            title={folded ? 'Show the projects' : 'Hide the projects'}
            onClick={fold}
          >
            <PanelLeft size={18} />
            {folded && needsYou && <span className="icon-flag" aria-label="A project waits for you" />}
          </button>

          <div className="notices" aria-live="polite">
            {!online && <span className="notice">Reconnecting to hersir-slim…</span>}
            {online && problem && (
              <span className="notice problem" role="alert">
                {problem}
                <button type="button" aria-label="Dismiss" onClick={dismissProblem}>
                  <X size={13} />
                </button>
              </span>
            )}
          </div>

          <button type="button" className="search-btn" aria-label="Search the chat" title="Search the chat" onClick={() => setDialog('search')}>
            <SearchIcon size={16} />
            <kbd>{MAC ? '⌘K' : 'Ctrl K'}</kbd>
          </button>
        </div>

        <Chat dock={dock} />
      </main>

      <AddProject open={dialog === 'add'} onClose={close} />
      <Usage open={dialog === 'usage'} onClose={close} />
      <ClearChat open={dialog === 'clear'} onClose={close} />
      <Search open={dialog === 'search'} onClose={close} />
    </div>
  );
}
