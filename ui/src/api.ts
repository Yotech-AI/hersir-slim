// Talking to the program: the key from the address, and one fetch wrapper.

const KEY = 'hersir-slim.token';

let token: string | null = null;
let onRefused: () => void = () => {};

/** Takes `#t=<token>` from the address (and removes it from the address bar), else the remembered one. */
export function readToken(): string | null {
  const match = /(?:^#|&)t=([^&]*)/.exec(location.hash);
  if (match && match[1]) {
    let given = match[1];
    try {
      given = decodeURIComponent(given);
    } catch {
      /* keep it as written */
    }
    token = given;
    try {
      localStorage.setItem(KEY, given);
    } catch {
      /* private mode: it lives for this page only */
    }
    history.replaceState(null, '', location.pathname + location.search);
    return token;
  }
  try {
    token = localStorage.getItem(KEY);
  } catch {
    token = null;
  }
  return token;
}

export function setRefusedHandler(handler: () => void) {
  onRefused = handler;
}

export function authHeader(): Record<string, string> {
  return { Authorization: `Bearer ${token ?? ''}` };
}

/** An upload's address with the key in it, for `<img>` and links, which cannot send a header. */
export function withToken(url: string): string {
  if (!token) return url;
  return url + (url.includes('?') ? '&' : '?') + 't=' + encodeURIComponent(token);
}

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

interface Options {
  method?: 'GET' | 'POST';
  body?: unknown;
  form?: FormData;
  signal?: AbortSignal;
}

export async function api<T>(path: string, options: Options = {}): Promise<T> {
  const headers = authHeader();
  let body: BodyInit | undefined;
  if (options.form) {
    body = options.form;
  } else if (options.body !== undefined) {
    headers['Content-Type'] = 'application/json';
    body = JSON.stringify(options.body);
  }
  let response: Response;
  try {
    response = await fetch('api/' + path, {
      method: options.method ?? (body ? 'POST' : 'GET'),
      headers,
      body,
      signal: options.signal,
      cache: 'no-store',
    });
  } catch (error) {
    if ((error as Error).name === 'AbortError') throw error;
    throw new ApiError(0, 'The program did not answer. Is hersir-slim still running?');
  }
  if (response.status === 401) {
    onRefused();
    throw new ApiError(401, 'The key is missing or wrong.');
  }
  let data: unknown = null;
  try {
    data = await response.json();
  } catch {
    /* an empty answer */
  }
  if (!response.ok) {
    const said = (data as { error?: unknown } | null)?.error;
    throw new ApiError(response.status, typeof said === 'string' ? said : `The program answered ${response.status}.`);
  }
  return data as T;
}

export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : 'Something went wrong.';
}
