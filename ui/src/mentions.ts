// `@project` in text: finding the names, for the chips in messages and for the list while typing.

/** Names come from the store's `names` string: longest first, one per line. */
export function splitNames(names: string): string[] {
  return names ? names.split('\n') : [];
}

const NAME_CHAR = /[\p{L}\p{N}_-]/u;

/**
 * The project named at the start of `rest` (the text after an `@`), or null.
 * The longest name wins, and a name must end where the word ends: `@shop-webby` is not `@shop-web`.
 */
export function nameAt(rest: string, names: string[]): string | null {
  const lower = rest.toLowerCase();
  for (const name of names) {
    if (!lower.startsWith(name.toLowerCase())) continue;
    const next = rest[name.length];
    if (next === undefined || !NAME_CHAR.test(next)) return name;
  }
  return null;
}

export type Part = string | { mention: string };

/** Cuts plain text into text and `@name` pieces. */
export function splitMentions(text: string, names: string[]): Part[] {
  if (!names.length || !text.includes('@')) return [text];
  const parts: Part[] = [];
  let from = 0;
  let at = text.indexOf('@');
  while (at !== -1) {
    const before = at === 0 ? '' : text[at - 1];
    const name = before === '' || !NAME_CHAR.test(before) ? nameAt(text.slice(at + 1), names) : null;
    if (name) {
      if (at > from) parts.push(text.slice(from, at));
      parts.push({ mention: name });
      from = at + 1 + name.length;
      at = text.indexOf('@', from);
    } else {
      at = text.indexOf('@', at + 1);
    }
  }
  if (from < text.length) parts.push(text.slice(from));
  return parts;
}

/** The `@word` being typed just before the caret, if any. */
export function typedMention(value: string, caret: number): { start: number; query: string } | null {
  const match = /(?:^|[\s(])@([^\s@]*)$/.exec(value.slice(0, caret));
  if (!match) return null;
  return { start: caret - match[1].length - 1, query: match[1] };
}
