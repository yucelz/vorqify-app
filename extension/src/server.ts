/** Talks to vorqify-server. */
import type { Earned } from './protocol.ts';
import { createHash, randomBytes } from 'node:crypto';

export interface Member {
  id: string;
  email: string;
  must_accept_terms: boolean;
  /** The member allows us to improve the model with their questions and code. Older servers don't say. */
  improve_model?: boolean;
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

const isLocal = (url: URL) => ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);

/** A test on this computer. Then a small model answers, and the member's card can take part. */
export const isTest = (address: string) => URL.canParse(address) && isLocal(new URL(address));

/** An access key may travel only encrypted, or inside this computer. */
export function checkAddress(address: string): string {
  const url = URL.canParse(address) ? new URL(address) : null;
  if (!url || !(url.protocol === 'https:' || (url.protocol === 'http:' && isLocal(url)))) {
    throw new ServerError('bad_address', `The address ${address} in the vorqify settings must start with https://`);
  }
  return address.replace(/\/+$/, '');
}

interface Options {
  key?: string;
  body?: object;
  method?: string;
  signal?: AbortSignal;
}

/** Sends one request. Every problem becomes a ServerError, except when the member stopped it. */
export async function send(server: string, path: string, options: Options): Promise<Response> {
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
      ...(options.signal && { signal: options.signal }),
    });
  } catch (error) {
    if (options.signal?.aborted && options.signal.reason?.name !== 'TimeoutError') throw error;
    throw new ServerError('unreachable', 'We can’t reach vorqify at the moment. Try again in a minute.');
  }
  if (response.ok) return response;
  const answer = (await response.json().catch(() => null)) as { error?: string; message?: string } | null;
  throw new ServerError(answer?.error ?? 'internal', answer?.message ?? 'Something went wrong on our side. Try again later.');
}

async function ask<T>(server: string, path: string, options: Options): Promise<T> {
  const timeout = AbortSignal.timeout(15_000);
  const signal = options.signal ? AbortSignal.any([options.signal, timeout]) : timeout;
  const response = await send(server, path, { ...options, signal });
  return (await response.json().catch(() => null)) as T;
}

export const getMember = (server: string, key: string) => ask<Member>(server, '/v1/vscode/me', { key });

export const improveModel = (server: string, key: string, allow: boolean) => ask<null>(server, '/v1/vscode/improve-model', { key, body: { allow } });

export const getKey = async (server: string, code: string, verifier: string, name: string) =>
  (await ask<{ key: string }>(server, '/v1/vscode/key', { body: { code, verifier, name } })).key;

/** Adds this computer to the member's account. */
export const addComputer = (server: string, key: string, computer: string, name: string) =>
  ask<{ id: string }>(server, '/v1/vscode/computer', { key, body: { key: computer, name } });

/** The key that signs what the server tells a computer that shares. A released extension will have it built in. */
export const getServerKey = async (server: string) => (await ask<{ server_key: string }>(server, '/v1/sharing', {})).server_key;

/** The free questions of today, for the whole account. */
export interface Usage {
  asked: number;
  limit: number;
  /** When the count starts again, such as 2026-12-28T00:00:00Z. */
  resets_at: string;
  earned?: Earned;
}

export const getUsage = (server: string, key: string) => ask<Usage>(server, '/v1/usage', { key });

export interface Models {
  data: { id: string; name: string | null; context_window_tokens: number | null }[];
}

export const getModels = (server: string, key: string, signal: AbortSignal) => ask<Models>(server, '/v1/models', { key, signal });

/** What the member writes about a problem, with the technical details if they allow it. */
export const reportProblem = (server: string, key: string, text: string) => ask<null>(server, '/v1/vscode/problem', { key, body: { text } });

export const endKey = (server: string, key: string) => ask<null>(server, '/v1/vscode/logout', { key, method: 'POST' });
