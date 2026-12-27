/** Asks the model. For now it runs on this computer. Later, vorqify-server answers in the same way. */
import type { Prepared } from './question.ts';

/** The message can be shown to people. */
export class ModelError extends Error {}

export interface Model {
  name: string;
  context: number;
}

const NOT_RUNNING = 'The test model isn’t running. In your vorqify-app folder, run: bash tests/local/start.sh';

async function reach(url: string, options: RequestInit): Promise<Response> {
  try {
    return await fetch(url, options);
  } catch (error) {
    if (options.signal?.aborted) throw error;
    throw new ModelError(NOT_RUNNING);
  }
}

export async function findModel(url: string, signal: AbortSignal): Promise<Model> {
  const response = await reach(`${url}/v1/models`, { signal });
  const answer = (await response.json().catch(() => null)) as { data?: { id: string; name?: string; context_window_tokens?: number }[] } | null;
  const model = answer?.data?.[0];
  if (!model) throw new ModelError(response.ok ? 'The test model is still loading. Try again in a moment.' : NOT_RUNNING);
  return { name: model.name ?? model.id, context: model.context_window_tokens ?? 4096 };
}

interface Piece {
  error?: { message?: string } | string;
  choices?: { delta?: { content?: string }; finish_reason?: string | null }[];
}

/** Calls `onText` for every piece. Returns whether the answer is complete, and not cut off by its limit. */
export async function answer(url: string, question: Prepared, signal: AbortSignal, onText: (text: string) => void): Promise<boolean> {
  const response = await reach(`${url}/v1/chat/completions`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ messages: question.messages, max_tokens: question.maxTokens, temperature: 0, stream: true }),
    signal,
  });
  if (!response.ok || !response.body) throw new ModelError(`The model could not answer (error ${response.status}). Try again.`);
  let complete = false;
  for await (const data of events(response.body)) {
    if (data === '[DONE]') return complete;
    const piece = JSON.parse(data) as Piece;
    if (piece.error) throw new ModelError((typeof piece.error === 'string' ? piece.error : piece.error.message) || 'The model could not answer. Try again.');
    const choice = piece.choices?.[0];
    if (choice?.delta?.content) onText(choice.delta.content);
    if (choice?.finish_reason) complete = choice.finish_reason === 'stop';
  }
  throw new ModelError('The connection to the model ended in the middle of the answer. Try again.');
}

/** The data of server-sent events. */
export async function* events(body: AsyncIterable<Uint8Array>): AsyncGenerator<string> {
  const decoder = new TextDecoder();
  let rest = '';
  for await (const bytes of body) {
    rest += decoder.decode(bytes, { stream: true });
    const lines = rest.split('\n');
    rest = lines.pop()!;
    for (const line of lines) if (line.startsWith('data:')) yield line.slice(5).trim();
  }
}
