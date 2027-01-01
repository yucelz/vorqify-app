/** The last things that happened, for "Report a problem". Only what kind of thing: never code, questions, file names or messages. */
const MOST = 8;
const steps: string[] = [];

export function happened(step: string) {
  steps.push(`${new Date().toISOString().slice(11, 16)} UTC  ${step}`);
  if (steps.length > MOST) steps.shift();
}

/** The kind of an error. Its message could name a file. */
export function kindOf(error: unknown): string {
  const { code, name } = (error ?? {}) as { code?: unknown; name?: unknown };
  return [code, name].find((word): word is string => typeof word === 'string' && /^\w{1,40}$/.test(word)) ?? 'unknown';
}

export const lastSteps = (): readonly string[] => steps;
