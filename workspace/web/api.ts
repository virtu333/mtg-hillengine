const TOKEN_KEY = 'cw.token';

export class ApiError extends Error {
  constructor(public status: number, message: string, public body?: unknown) { super(message); }
}

let onAuthNeeded: () => void = () => {};
export const setAuthHandler = (fn: () => void) => { onAuthNeeded = fn; };
export const setToken = (t: string) => localStorage.setItem(TOKEN_KEY, t);

export async function api<T = any>(path: string, opts: { method?: string; body?: unknown; text?: boolean } = {}): Promise<T> {
  const token = localStorage.getItem(TOKEN_KEY);
  const res = await fetch(`/api${path}`, {
    method: opts.method ?? (opts.body === undefined ? 'GET' : 'POST'),
    headers: { 'content-type': 'application/json', ...(token ? { authorization: `Bearer ${token}` } : {}) },
    body: opts.body === undefined ? undefined : JSON.stringify(opts.body),
  });
  // Sign-in calls report their own 401s (wrong password, signed out).
  if (res.status === 401 && !path.startsWith('/auth/')) { onAuthNeeded(); throw new ApiError(401, 'Sign in required.'); }
  if (opts.text && res.ok) return (await res.text()) as T;
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new ApiError(res.status, data.error ?? `Request failed (${res.status}).`, data);
  return data as T;
}

/** Send or fetch raw bytes (audio) with the team password. */
export async function apiBytes(path: string, opts: { body?: Blob; type?: string } = {}): Promise<Response> {
  const token = localStorage.getItem(TOKEN_KEY);
  const res = await fetch(`/api${path}`, {
    method: opts.body ? 'POST' : 'GET',
    headers: { ...(opts.type ? { 'content-type': opts.type } : {}), ...(token ? { authorization: `Bearer ${token}` } : {}) },
    body: opts.body,
  });
  if (res.status === 401) { onAuthNeeded(); throw new ApiError(401, 'Sign in required.'); }
  if (!res.ok) { const data = await res.json().catch(() => ({})); throw new ApiError(res.status, data.error ?? `Request failed (${res.status}).`, data); }
  return res;
}
