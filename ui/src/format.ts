// Small formatters. Times follow the computer's own language and clock settings.

const clock = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit' });
const clockSeconds = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit' });
const dayAndClock = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
const longDay = new Intl.DateTimeFormat(undefined, { weekday: 'long', day: 'numeric', month: 'long' });
const longDayYear = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'long', year: 'numeric' });
const full = new Intl.DateTimeFormat(undefined, { dateStyle: 'full', timeStyle: 'short' });

export function dayKey(at: number): number {
  const d = new Date(at);
  return d.getFullYear() * 10000 + d.getMonth() * 100 + d.getDate();
}

/** "14:32" today, "9 Dec, 14:32" on other days. */
export function when(at: number, now = Date.now()): string {
  return dayKey(at) === dayKey(now) ? clock.format(at) : dayAndClock.format(at);
}

export const whenExact = (at: number) => full.format(at);
export const timeOfDay = (at: number) => clockSeconds.format(at);

/** "Today", "Yesterday", "Monday 7 December", "7 December 2025". */
export function dayLabel(at: number, now = Date.now()): string {
  const key = dayKey(at);
  if (key === dayKey(now)) return 'Today';
  if (key === dayKey(now - 86_400_000)) return 'Yesterday';
  return new Date(at).getFullYear() === new Date(now).getFullYear() ? longDay.format(at) : longDayYear.format(at);
}

/** "under a minute", "4 min", "1 h 5 min". */
export function since(from: number, now = Date.now()): string {
  return minutes(Math.floor(Math.max(0, now - from) / 60_000), 'under a minute');
}

export function minutes(total: number, zero = '0 min'): string {
  if (total < 1) return zero;
  if (total < 60) return `${total} min`;
  const h = Math.floor(total / 60);
  const m = total % 60;
  return m ? `${h} h ${m} min` : `${h} h`;
}

/** 1200000 → "1.2M", 84000 → "84k". */
export function tokens(n: number): string {
  if (n < 1000) return String(n);
  if (n < 999_500) return trim(n / 1000) + 'k';
  if (n < 999_500_000) return trim(n / 1_000_000) + 'M';
  return trim(n / 1_000_000_000) + 'B';
}

function trim(value: number): string {
  return value >= 100 ? String(Math.round(value)) : String(Math.round(value * 10) / 10);
}

const exact = new Intl.NumberFormat();
export const exactNumber = (n: number) => exact.format(n);

const money = new Intl.NumberFormat(undefined, { style: 'currency', currency: 'USD', minimumFractionDigits: 2 });
export const cost = (n: number) => money.format(n);

export function plural(n: number, one: string, many = one + 's'): string {
  return `${n} ${n === 1 ? one : many}`;
}

export const STATUS_LABEL: Record<string, string> = {
  working: 'working',
  checking: 'checking',
  asks: 'asks',
  waiting: 'waiting',
  review: 'in review',
  idle: 'idle',
};

export const ROLE_ORDER = ['chief', 'coordinator', 'sub-agents', 'tester', 'pentester'];

export const ROLE_LABEL: Record<string, string> = {
  chief: 'Chief',
  coordinator: 'Coordinator',
  'sub-agents': 'Sub-agents',
  tester: 'Tester',
  pentester: 'Pentester',
};

export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Older web views: the long way round.
    const area = document.createElement('textarea');
    area.value = text;
    area.style.cssText = 'position:fixed;opacity:0;pointer-events:none';
    document.body.append(area);
    area.select();
    let ok = false;
    try {
      ok = document.execCommand('copy');
    } catch {
      ok = false;
    }
    area.remove();
    return ok;
  }
}

/** Markdown's marks taken out, for a line of plain text. */
export function unmarked(text: string): string {
  return text
    .replace(/```[\w-]*/g, '')
    .replace(/[*`]+/g, '')
    .replace(/^\s*(#+|>|\|?[-:| ]{3,}\|?)\s*/gm, '')
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1');
}

const EFFORT_LABEL: Record<string, string> = { xhigh: 'X-high' };

export function effortLabel(effort: string): string {
  return EFFORT_LABEL[effort] ?? (effort ? effort[0].toUpperCase() + effort.slice(1) : effort);
}
