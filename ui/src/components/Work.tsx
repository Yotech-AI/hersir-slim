import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { ChevronDown, GitBranch, Square } from 'lucide-react';
import { api } from '../api';
import { STATUS_LABEL, plural, since, timeOfDay, unmarked } from '../format';
import { stopProject, useStore } from '../store';
import type { ActivityLine, Project } from '../types';
import { StatusDot } from './bits';

const NONE: Project[] = [];

/** Counts time forward for the "4 min" in each line without asking the program. */
function useNow(everyMs: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), everyMs);
    return () => window.clearInterval(timer);
  }, [everyMs]);
  return now;
}

/** What the line says the project is doing: its status, or more exactly what its job waits for. */
function doing(project: Project): string {
  if (project.job?.status === 'queued') return 'waiting for a free place';
  if (project.job?.status === 'delivering') return 'pushing';
  return STATUS_LABEL[project.status] ?? project.status;
}

/** One line per project that is working or being checked, just above the text box. */
export function Work() {
  const projects = useStore((s) => s.app?.projects) ?? NONE;
  const active = projects.filter((p) => p.status === 'working' || p.status === 'checking');
  const [open, setOpen] = useState<number | null>(null);
  const now = useNow(15_000);

  if (!active.length) return null;

  return (
    <div className="tray" role="region" aria-label="Work in progress">
      {active.map((project) => (
        <WorkLine
          key={project.id}
          project={project}
          now={now}
          open={open === project.id}
          onToggle={() => setOpen(open === project.id ? null : project.id)}
        />
      ))}
    </div>
  );
}

function WorkLine({ project, now, open, onToggle }: { project: Project; now: number; open: boolean; onToggle: () => void }) {
  const from = project.progress?.since ?? project.job?.since ?? null;
  const agents = project.progress?.sub_agents ?? 0;
  const panelId = `work-${project.id}`;
  return (
    <div className={open ? 'work open' : 'work'}>
      <button type="button" className="work-line" aria-expanded={open} aria-controls={panelId} onClick={onToggle}>
        <StatusDot status={project.status} />
        <span className="work-summary">
          <span className="work-name">{project.name}</span>
          <span className="work-rest">
            <span className="sep"> · </span>
            {doing(project)}
            {agents > 0 && (
              <>
                <span className="sep"> · </span>
                {plural(agents, 'sub-agent')}
              </>
            )}
            {from !== null && (
              <>
                <span className="sep"> · </span>
                {since(from, now)}
              </>
            )}
          </span>
        </span>
        <span className="work-doing">{project.progress?.text}</span>
        <ChevronDown size={15} className="work-chevron" />
      </button>
      {open && <WorkPanel project={project} id={panelId} />}
    </div>
  );
}

/** "Bash: git status", "sub-agent · Read: /a/file", "tester · Bash: npm test": a tool being used. */
const TOOL_LINE = /^(?:[\w -]{1,24} · )?[A-Z][A-Za-z]{1,24}: /;
/** "— the coordinator starts —": the program marking a moment. */
const MARKER_LINE = /^[—–-]\s.*\s[—–-]$/;

function kindOf(text: string): 'tool' | 'marker' | 'words' {
  if (text.includes('\n')) return 'words';
  if (MARKER_LINE.test(text)) return 'marker';
  return TOOL_LINE.test(text) ? 'tool' : 'words';
}

/** What that coordinator did lately, to read only, and a stop. There is no way to write to it. */
function WorkPanel({ project, id }: { project: Project; id: string }) {
  const [lines, setLines] = useState<ActivityLine[] | null>(null);
  const [stopping, setStopping] = useState(false);
  const [unfolded, setUnfolded] = useState<string | null>(null);
  const log = useRef<HTMLOListElement>(null);
  const atEnd = useRef(true);

  useEffect(() => {
    let alive = true;
    const abort = new AbortController();
    const load = () =>
      api<{ lines: ActivityLine[] }>(`projects/${project.id}/activity`, { signal: abort.signal }).then(
        (answer) => alive && setLines(answer.lines),
        () => undefined,
      );
    void load();
    const timer = window.setInterval(load, 2000);
    return () => {
      alive = false;
      abort.abort();
      window.clearInterval(timer);
    };
  }, [project.id]);

  // Follow the newest line unless the reader scrolled back.
  useEffect(() => {
    const el = log.current;
    if (el && atEnd.current) el.scrollTop = el.scrollHeight;
  }, [lines]);

  // The log is one stop for Tab; the arrows walk its lines, Enter opens one in full.
  const onKeyDown = (event: KeyboardEvent<HTMLOListElement>) => {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    const entries = Array.from(log.current?.querySelectorAll<HTMLElement>('.work-entry') ?? []);
    if (!entries.length) return;
    event.preventDefault();
    const at = entries.indexOf(document.activeElement as HTMLElement);
    const next = at === -1 ? entries.length - 1 : Math.min(entries.length - 1, Math.max(0, at + (event.key === 'ArrowDown' ? 1 : -1)));
    entries[next].focus();
  };

  return (
    <div className="work-panel" id={id}>
      <div className="work-head">
        <div className="work-job">
          {project.job ? (
            <>
              <span className="work-title">{project.job.title}</span>
              {project.job.branch && (
                <span className="work-branch">
                  <GitBranch size={13} />
                  {project.job.branch}
                </span>
              )}
            </>
          ) : (
            <span className="work-title">No job</span>
          )}
        </div>
        <button
          type="button"
          className="btn small stopper"
          disabled={stopping}
          onClick={() => {
            setStopping(true);
            void stopProject(project.id).finally(() => setStopping(false));
          }}
        >
          <Square size={10} fill="currentColor" strokeWidth={0} />
          {stopping ? 'Stopping…' : 'Stop'}
        </button>
      </div>
      <ol
        className="work-log"
        ref={log}
        tabIndex={0}
        aria-label={`What ${project.name}'s coordinator did lately. Arrow keys move through it`}
        onKeyDown={onKeyDown}
        onScroll={(event) => {
          const el = event.currentTarget;
          atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
        }}
      >
        {lines === null && <li className="work-quiet">Loading…</li>}
        {lines?.length === 0 && <li className="work-quiet">Nothing yet.</li>}
        {lines?.map((line, i) => {
          const key = `${line.at}-${i}`;
          const kind = kindOf(line.text);
          const open = unfolded === key;
          // One line each: the whole text shows on a click, and when the pointer rests on it.
          const whole = kind === 'words' ? unmarked(line.text) : line.text;
          const flat = whole.replace(/\s+/g, ' ').trim();
          return (
            <li key={key} className={`${kind}${open ? ' open' : ''}`}>
              <time>{timeOfDay(line.at)}</time>
              <button
                type="button"
                className="work-entry"
                tabIndex={-1}
                aria-expanded={open}
                title={open ? undefined : line.text}
                onClick={() => setUnfolded(open ? null : key)}
              >
                {open ? whole : flat}
              </button>
            </li>
          );
        })}
      </ol>
    </div>
  );
}
