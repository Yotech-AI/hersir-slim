// The shapes of docs/api.md.

export type Status = 'idle' | 'working' | 'checking' | 'asks' | 'waiting' | 'review';
export type Speaker = 'user' | 'chief' | 'note';

export interface Model {
  value: string;
  name: string;
  description?: string | null;
  efforts?: string[] | null;
}

export interface Provider {
  id: string;
  name: string;
  found: boolean;
  usable: boolean;
  note: string | null;
  models: Model[];
}

export interface Job {
  id: number;
  title: string;
  /** queued | working | checking | delivering | question | in_review | failed | no_result | waiting_user */
  status: string;
  branch: string | null;
  commit: string | null;
  round: number;
  since: number;
  /** What the coordinator asks, when `status` is `question`. */
  question?: string | null;
  /** The pull request's address, when there is one. */
  pr?: string | null;
}

export interface Progress {
  text: string;
  sub_agents: number;
  since: number;
}

export interface Project {
  id: number;
  name: string;
  folder: string;
  repo: string | null;
  provider: string;
  model: string | null;
  effort: string | null;
  status: Status;
  job: Job | null;
  progress: Progress | null;
  switches: Record<string, boolean>;
  warnings: string[];
}

export interface Question {
  id: number;
  who: string;
  tool: string;
  description: string;
  can_always: boolean;
}

export interface Chief {
  busy: boolean;
  provider: string;
  model: string | null;
  effort: string | null;
  waiting: number;
}

export interface AppState {
  chief: Chief;
  providers: Provider[];
  projects: Project[];
  questions: Question[];
  settings: { check_every: number | null; working_at_once: number; projects_in: string[] };
}

export interface Attachment {
  id: string;
  name: string;
  kind: string;
  url: string;
}

export interface Message {
  id: number;
  at: number;
  speaker: Speaker;
  text: string;
  attachments: Attachment[];
  streaming: boolean;
}

export interface MessagePage {
  messages: Message[];
  more: boolean;
}

export interface ActivityLine {
  at: number;
  text: string;
}

export interface UsageRow {
  project: string;
  role: string;
  runs: number;
  /** null for sub-agents: their time is inside the role that started them. */
  minutes: number | null;
  /** Every token the model read; `cached` is the part of it that came from the cache. */
  input: number;
  output: number;
  cached: number;
  cost: number | null;
  measured: boolean;
}

export interface Usage {
  rows: UsageRow[];
  totals: Omit<UsageRow, 'project' | 'role' | 'measured'>;
}

export type ServerEvent =
  | { type: 'message'; message: Message }
  | { type: 'delta'; id: number; add: string }
  | { type: 'state' }
  | { type: 'ping' };
