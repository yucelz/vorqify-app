/** Talks to vorqify-server. */
import { createHash, randomBytes } from 'node:crypto';

export interface Member {
  id: string;
  email: string;
  must_accept_terms: boolean;
}

/** The message can be shown to people. */
export class ServerError extends Error {
  readonly code: string;
  constructor(code: string, message: string) {
    super(message);
    this.code = code;
  }
}

/** What this VS Code remembers while the member logs in on the website. */
export interface LoginAttempt {
  /** Only this VS Code knows it. The server gives a key only to whoever has it. */
  verifier: string;
  /** Comes back from the website, so that an answer to someone else's question is not accepted. */
  state: string;
  /** In milliseconds. */
  startedAt: number;
}

const HOUR = 60 * 60 * 1000;

export const newAttempt = (): LoginAttempt => ({
  verifier: randomBytes(32).toString('base64url'),
  state: randomBytes(24).toString('base64url'),
  startedAt: Date.now(),
});

export const isFresh = (attempt: LoginAttempt) => Date.now() - attempt.startedAt < HOUR;

/** The website reads this after the #, which browsers never send to a server. */
export function loginFragment({ verifier, state }: LoginAttempt, app: string): string {
  const challenge = createHash('sha256').update(verifier).digest('base64url');
  return ['vscode', challenge, state, app].join('.');
}

/** An access key may travel only encrypted, or inside this computer. */
export function checkAddress(address: string): string {
  const url = URL.canParse(address) ? new URL(address) : null;
  const local = url && ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
  if (!url || !(url.protocol === 'https:' || (url.protocol === 'http:' && local))) {
    throw new ServerError('bad_address', `The address ${address} in the vorqify settings must start with https://`);
  }
  return address.replace(/\/+$/, '');
}

async function ask<T>(server: string, path: string, options: { key?: string; body?: object; method?: string }): Promise<T> {
  const url = checkAddress(server) + path;
  let response: Response;
  try {
    response = await fetch(url, {
      method: options.method ?? (options.body ? 'POST' : 'GET'),
      headers: {
        ...(options.body && { 'Content-Type': 'application/json' }),
        ...(options.key && { Authorization: `Bearer ${options.key}` }),
      },
      ...(options.body && { body: JSON.stringify(options.body) }),
      redirect: 'error',
      signal: AbortSignal.timeout(15_000),
    });
  } catch {
    throw new ServerError('unreachable', 'We can’t reach vorqify at the moment. Try again in a minute.');
  }
  const answer = (await response.json().catch(() => null)) as { error?: string; message?: string } | null;
  if (!response.ok) throw new ServerError(answer?.error ?? 'internal', answer?.message ?? 'Something went wrong on our side. Try again later.');
  return answer as T;
}

export const getMember = (server: string, key: string) => ask<Member>(server, '/v1/vscode/me', { key });

export const getKey = async (server: string, code: string, verifier: string, name: string) =>
  (await ask<{ key: string }>(server, '/v1/vscode/key', { body: { code, verifier, name } })).key;

export const endKey = (server: string, key: string) => ask<null>(server, '/v1/vscode/logout', { key, method: 'POST' });
