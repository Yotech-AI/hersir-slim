// Colours code once the colouring has loaded. Until then code shows plain, in the same
// place and at the same size, so nothing moves when the colours arrive.

import { useSyncExternalStore } from 'react';
import type { HLJSApi } from 'highlight.js';

let engine: HLJSApi | null = null;
let asked = false;
let version = 0;
const listeners = new Set<() => void>();

function load() {
  if (asked) return;
  asked = true;
  import('./hljs')
    .then((module) => {
      engine = module.default;
      version++;
      listeners.forEach((l) => l());
    })
    .catch(() => {
      asked = false; // code stays plain; the next block tries again
    });
}

/** Coloured HTML for `code`, or null when the language is unknown or the colouring is not loaded yet. */
export function highlight(code: string, language: string): string | null {
  if (!language) return null;
  if (!engine) {
    load();
    return null;
  }
  if (!engine.getLanguage(language)) return null;
  try {
    return engine.highlight(code, { language, ignoreIllegals: true }).value;
  } catch {
    return null;
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Changes when the colouring arrives, so code already on screen is drawn once more. */
export function useHighlightVersion(): number {
  return useSyncExternalStore(subscribe, () => version);
}
