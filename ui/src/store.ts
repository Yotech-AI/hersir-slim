// Everything the page knows from the program, in one place outside React.
// Components read slices with `useStore`, so a streaming answer re-renders only what shows it.

import { useSyncExternalStore } from 'react';
import { api, ApiError, authHeader, errorText, readToken, setRefusedHandler } from './api';
import type { AppState, Attachment, Message, MessagePage, ServerEvent } from './types';

/** A message you sent that the program has not confirmed yet, or that failed. */
export interface Outgoing {
  key: string;
  at: number;
  text: string;
  attachments: Attachment[];
  failed: string | null;
}

export interface Snapshot {
  /** `missing`: there is no key, or the program refused it. */
  auth: 'ok' | 'missing';
  app: AppState | null;
  messages: Message[];
  outbox: Outgoing[];
  /** There are older messages to load. */
  more: boolean;
  /** The first page of messages has arrived. */
  loaded: boolean;
  loadingOlder: boolean;
  /** The event stream is connected. */
  online: boolean;
  /** Project names, longest first, joined: changes only when the set of names changes. */
  names: string;
  /** The last thing that went wrong, shown for a moment. */
  problem: string | null;
}

const PAGE = 50;

let snap: Snapshot = {
  auth: 'ok',
  app: null,
  messages: [],
  outbox: [],
  more: false,
  loaded: false,
  loadingOlder: false,
  online: true,
  names: '',
  problem: null,
};

const listeners = new Set<() => void>();

function set(patch: Partial<Snapshot>) {
  snap = { ...snap, ...patch };
  listeners.forEach((l) => l());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useStore<T>(select: (s: Snapshot) => T): T {
  return useSyncExternalStore(subscribe, () => select(snap));
}

export const getSnapshot = () => snap;

// ------------------------------------------------------------------ problems

let problemTimer = 0;

export function report(error: unknown) {
  if (error instanceof ApiError && error.status === 401) return;
  if ((error as Error | null)?.name === 'AbortError') return;
  window.clearTimeout(problemTimer);
  set({ problem: errorText(error) });
  problemTimer = window.setTimeout(() => set({ problem: null }), 6000);
}

export function dismissProblem() {
  window.clearTimeout(problemTimer);
  set({ problem: null });
}

// ------------------------------------------------------------------ state

let stateBusy = false;
let stateAgain = false;

function namesOf(app: AppState): string {
  return app.projects
    .map((p) => p.name)
    .sort((a, b) => b.length - a.length || a.localeCompare(b))
    .join('\n');
}

export async function refreshState() {
  if (stateBusy) {
    stateAgain = true;
    return;
  }
  stateBusy = true;
  try {
    do {
      stateAgain = false;
      const app = await api<AppState>('state');
      set({ app, names: namesOf(app) });
    } while (stateAgain);
  } catch {
    /* the stream's reconnect fetches it again */
  } finally {
    stateBusy = false;
  }
}

/** Change the state on screen at once; the program's own answer follows on the event stream. */
function patchApp(change: (app: AppState) => AppState) {
  if (snap.app) set({ app: change(snap.app) });
}

// ------------------------------------------------------------------ messages

function upsert(list: Message[], message: Message): Message[] {
  for (let i = list.length - 1; i >= 0; i--) {
    const id = list[i].id;
    if (id === message.id) {
      const next = list.slice();
      next[i] = message;
      return next;
    }
    if (id < message.id) {
      const next = list.slice();
      next.splice(i + 1, 0, message);
      return next;
    }
  }
  return [message, ...list];
}

// Counts `message` events, so a page fetched while messages were arriving can be told apart.
let arrived = 0;

async function loadLatest(): Promise<void> {
  try {
    const seen = arrived;
    const page = await api<MessagePage>(`messages?limit=${PAGE}`);
    const have = new Map(snap.messages.map((m) => [m.id, m]));
    if (!snap.loaded || !have.size) {
      let list = page.messages;
      for (const mine of snap.messages) list = upsert(list, mine); // what the stream brought meanwhile
      set({ messages: list, more: page.more, loaded: true });
      return;
    }
    if (!page.messages.some((m) => have.has(m.id))) {
      // Nothing joins up. Either messages arrived while this page was on its way (ask again),
      // or so much happened while away that the old page is no longer the newest: start over.
      if (arrived !== seen) return loadLatest();
      set({ messages: page.messages, more: page.more });
      return;
    }
    let list = snap.messages;
    for (const message of page.messages) {
      const mine = have.get(message.id);
      // What came over the stream meanwhile is newer than this page.
      if (mine && (!mine.streaming || (message.streaming && mine.text.length >= message.text.length))) continue;
      list = upsert(list, message);
    }
    if (list !== snap.messages) set({ messages: list });
  } catch {
    /* tried again on the next reconnect */
  }
}

/**
 * Loads the page before the oldest message on screen. `beforeShown` runs just before the
 * messages are put on screen, so the chat can note where it was scrolled to.
 */
export async function loadOlder(beforeShown?: () => void) {
  if (snap.loadingOlder || !snap.more || !snap.messages.length) return;
  set({ loadingOlder: true });
  try {
    const page = await api<MessagePage>(`messages?before=${snap.messages[0].id}&limit=${PAGE}`);
    const oldest = snap.messages[0]?.id ?? Infinity;
    const older = page.messages.filter((m) => m.id < oldest);
    beforeShown?.();
    set({ messages: [...older, ...snap.messages], more: page.more && older.length > 0, loadingOlder: false });
  } catch (error) {
    set({ loadingOlder: false });
    report(error);
  }
}

// Text that arrives while streaming is put on screen once per frame, however fast it comes.
const waiting = new Map<number, string>();
let frame = 0;

function flush() {
  frame = 0;
  if (!waiting.size) return;
  let list = snap.messages;
  for (const [id, add] of waiting) {
    for (let i = list.length - 1; i >= 0; i--) {
      if (list[i].id === id) {
        if (list === snap.messages) list = list.slice();
        list[i] = { ...list[i], text: list[i].text + add };
        break;
      }
    }
  }
  waiting.clear();
  if (list !== snap.messages) set({ messages: list });
}

function onEvent(event: ServerEvent) {
  switch (event.type) {
    case 'delta':
      waiting.set(event.id, (waiting.get(event.id) ?? '') + event.add);
      if (!frame) frame = document.hidden ? window.setTimeout(flush, 120) : requestAnimationFrame(flush);
      break;
    case 'message': {
      const message = event.message;
      arrived++;
      waiting.delete(message.id); // the message as sent is complete up to here
      let outbox = snap.outbox;
      if (message.speaker === 'user') {
        // The same message may arrive here before the answer to our own POST does.
        const i = outbox.findIndex((o) => !o.failed && o.text === message.text);
        if (i !== -1) outbox = outbox.filter((_, at) => at !== i);
      }
      set({ messages: upsert(snap.messages, message), outbox });
      break;
    }
    case 'state':
      void refreshState();
      break;
    case 'ping':
      break;
  }
}

// ------------------------------------------------------------------ the event stream

const sleep = (ms: number) => new Promise((done) => window.setTimeout(done, ms));
let running = false;

/** EventSource cannot send the key in a header, so the stream is read with fetch. */
async function listen() {
  if (running) return;
  running = true;
  let wait = 400;
  let lostAt = 0;
  while (snap.auth === 'ok') {
    const abort = new AbortController();
    let watchdog = 0;
    const alive = () => {
      window.clearTimeout(watchdog);
      // The program pings every 20 seconds; silence for much longer means the line is dead.
      watchdog = window.setTimeout(() => abort.abort(), 50_000);
    };
    try {
      const response = await fetch('api/events', {
        headers: { ...authHeader(), Accept: 'text/event-stream' },
        signal: abort.signal,
        cache: 'no-store',
      });
      if (response.status === 401) {
        refused();
        break;
      }
      if (!response.ok || !response.body) throw new Error('no stream');
      wait = 400;
      lostAt = 0;
      set({ online: true });
      // Whatever happened before the stream opened is fetched now, so nothing is missed.
      void refreshState();
      void loadLatest();
      alive();
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = '';
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        alive();
        buffer += decoder.decode(value, { stream: true });
        let end: number;
        while ((end = buffer.indexOf('\n')) !== -1) {
          const line = buffer.slice(0, end).replace(/\r$/, '');
          buffer = buffer.slice(end + 1);
          if (!line.startsWith('data:')) continue;
          try {
            onEvent(JSON.parse(line.slice(5)) as ServerEvent);
          } catch {
            /* a line that is not JSON is skipped */
          }
        }
      }
    } catch {
      /* fall through to the retry */
    }
    window.clearTimeout(watchdog);
    if (snap.auth !== 'ok') break;
    // A short gap is not worth a notice.
    if (!lostAt) lostAt = Date.now();
    else if (Date.now() - lostAt > 1500 && snap.online) set({ online: false });
    await sleep(wait + Math.random() * 200);
    wait = Math.min(wait * 2, 15_000);
  }
  running = false;
}

function refused() {
  if (snap.auth !== 'missing') set({ auth: 'missing' });
}

/** Called once when the page starts, and again when a new key arrives in the address. */
export function start() {
  setRefusedHandler(refused);
  const token = readToken();
  if (!token) {
    set({ auth: 'missing' });
    return;
  }
  set({ auth: 'ok', online: true });
  // Fetch at once so the first paint fills quickly; the stream syncs again when it opens.
  void refreshState();
  void loadLatest();
  void listen();
}

// ------------------------------------------------------------------ actions

let outgoing = 0;

async function post(entry: Outgoing) {
  try {
    const { message } = await api<{ message: Message }>('messages', {
      body: { text: entry.text, attachments: entry.attachments.map((a) => a.id) },
    });
    set({ outbox: snap.outbox.filter((o) => o.key !== entry.key), messages: upsert(snap.messages, message) });
  } catch (error) {
    set({ outbox: snap.outbox.map((o) => (o.key === entry.key ? { ...o, failed: errorText(error) } : o)) });
  }
}

export function sendMessage(text: string, attachments: Attachment[]) {
  const entry: Outgoing = { key: `out-${++outgoing}`, at: Date.now(), text, attachments, failed: null };
  set({ outbox: [...snap.outbox, entry] });
  void post(entry);
}

export function retryMessage(key: string) {
  const entry = snap.outbox.find((o) => o.key === key);
  if (!entry) return;
  const again = { ...entry, failed: null, at: Date.now() };
  set({ outbox: snap.outbox.map((o) => (o.key === key ? again : o)) });
  void post(again);
}

export function dropMessage(key: string) {
  set({ outbox: snap.outbox.filter((o) => o.key !== key) });
}

let warmedAt = 0;

/** The user starts typing: ask the program to have the Chief's CLI process ready, so the answer starts sooner.
 *  It costs nothing when the process is already there, and nothing is sent to the model. */
export function warmChief() {
  const now = Date.now();
  if (now - warmedAt < 5 * 60_000) return;
  warmedAt = now;
  void api('chief/warm', { method: 'POST' }).catch(() => {});
}

export async function stopChief() {
  try {
    await api('chief/stop', { method: 'POST' });
  } catch (error) {
    report(error);
  }
}

export async function pickChief(provider: string, model: string | null, effort: string | null) {
  const before = snap.app?.chief;
  patchApp((app) => ({ ...app, chief: { ...app.chief, provider, model, effort } }));
  try {
    await api('chief/pick', { body: { provider, model, effort } });
  } catch (error) {
    if (before) patchApp((app) => ({ ...app, chief: { ...app.chief, provider: before.provider, model: before.model, effort: before.effort } }));
    report(error);
  }
  void refreshState();
}

export async function answerQuestion(id: number, allow: boolean, always: boolean) {
  const before = snap.app?.questions;
  patchApp((app) => ({ ...app, questions: app.questions.filter((q) => q.id !== id) }));
  try {
    await api(`questions/${id}`, { body: { allow, always } });
  } catch (error) {
    if (before) patchApp((app) => ({ ...app, questions: before }));
    report(error);
  }
  void refreshState();
}

export async function stopProject(id: number) {
  try {
    await api(`projects/${id}/stop`, { method: 'POST' });
  } catch (error) {
    report(error);
  }
  void refreshState();
}

export async function addProject(folder: string, repo: string, create: boolean) {
  const body: { folder: string; repo?: string; create?: boolean } = { folder };
  if (repo) body.repo = repo;
  if (create) body.create = true;
  await api('projects', { body });
  void refreshState();
}

export async function clearChat() {
  await api('chat/clear', { method: 'POST' });
  waiting.clear();
  set({ messages: [], outbox: [], more: false, loaded: true });
  void refreshState();
  void loadLatest();
}
