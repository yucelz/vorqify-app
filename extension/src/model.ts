/** Asks the model, through vorqify-server. The server checks our key and counts the question. */
import type { Prepared } from './question.ts';
import { getModels, send, ServerError } from './server.ts';

/** Where to ask, and as whom. */
export interface Connection {
  server: string;
  key: string;
}

export interface Model {
  name: string;
  context: number;
}

export async function findModel({ server, key }: Connection, signal: AbortSignal): Promise<Model> {
  const model = (await getModels(server, key, signal)).data[0];
  if (!model) throw new ServerError('model_offline', 'No computer can answer at the moment. Try again later.');
  return { name: model.name ?? model.id, context: model.context_window_tokens ?? 4096 };
}

interface Piece {
  error?: { code: string; message: string };
  choices?: { delta?: { content?: string; thinking?: boolean }; finish_reason?: string | null }[];
}

const cutOff = () => new ServerError('answer_failed', 'The connection to vorqify ended in the middle of the answer. Try again.');

/** Calls `onText` for every piece, and `onThinking` while the model thinks before it answers. The thoughts stay on the server. Returns whether the answer is complete, and not cut off by its limit. */
export async function answer({ server, key }: Connection, question: Prepared, signal: AbortSignal, onText: (text: string) => void, onThinking: () => void = () => {}): Promise<boolean> {
  const body = { messages: question.messages, max_tokens: question.maxTokens, temperature: question.temperature ?? 0, stream: true };
  const response = await send(server, '/v1/chat/completions', { key, body, signal });
  if (!response.body) throw cutOff();
  let complete = false;
  try {
    for await (const data of events(response.body)) {
      if (data === '[DONE]') return complete;
      const piece = JSON.parse(data) as Piece;
      if (piece.error) throw new ServerError(piece.error.code, piece.error.message);
      const choice = piece.choices?.[0];
      if (choice?.delta?.thinking) onThinking();
      if (choice?.delta?.content) onText(choice.delta.content);
      if (choice?.finish_reason) complete = choice.finish_reason === 'stop';
    }
  } catch (error) {
    // A lost connection has its own kind of error.
    if (signal.aborted || error instanceof ServerError) throw error;
  }
  throw cutOff();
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
