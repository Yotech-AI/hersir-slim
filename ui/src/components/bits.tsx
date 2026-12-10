// The small marks used all over: the Chief's diamond, a project's status dot, a provider's badge.

import type { Status } from '../types';
import { STATUS_LABEL } from '../format';

/** The Chief's mark. Hollow at rest; its centre beats while the Chief is working. */
export function Mark({ live = false, size = 14 }: { live?: boolean; size?: number }) {
  return (
    <svg className={live ? 'mark live' : 'mark'} width={size} height={size} viewBox="0 0 16 16" aria-hidden="true">
      <path d="M8 1.6 14.4 8 8 14.4 1.6 8Z" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinejoin="round" />
      {live && <path className="mark-core" d="M8 5.2 10.8 8 8 10.8 5.2 8Z" fill="currentColor" />}
    </svg>
  );
}

export function StatusDot({ status }: { status: Status }) {
  return <span className={`dot dot-${status}`} role="img" aria-label={STATUS_LABEL[status] ?? status} />;
}

const MONOGRAM: Record<string, string> = {
  claude: 'C',
  codex: 'Cx',
  grok: 'G',
  opencode: 'O',
  antigravity: 'A',
};

/** A provider's badge: a monogram drawn here, never a vendor's logo. */
export function ProviderBadge({ id, name, quiet = false }: { id: string; name?: string; quiet?: boolean }) {
  const letters = MONOGRAM[id] ?? (name ?? id).slice(0, 1).toUpperCase();
  return (
    <span className={`badge badge-${letters.length}${quiet ? ' quiet' : ''}`} title={name} aria-hidden={name ? undefined : true}>
      {letters}
    </span>
  );
}

/** Text with `code` between backticks, as the program's notes use for a command to run. */
export function InlineCode({ text }: { text: string }) {
  const parts = text.split('`');
  return (
    <>
      {parts.map((part, i) => (i % 2 ? <code key={i}>{part}</code> : part))}
    </>
  );
}

export function Spinner() {
  return <span className="spinner" aria-hidden="true" />;
}
