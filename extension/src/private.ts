/** Stops passwords and keys from being sent by mistake. It can't find all of them. */

const PATTERNS = [
  /-----BEGIN [A-Z ]*PRIVATE KEY-----/,
  /\b(sk-|sk_live_|ghp_|github_pat_|glpat-|xox[abprs]-|vq_)[\w-]{16,}/,
  /\bAKIA[0-9A-Z]{16}\b/,
  // password = "hunter22", but not password = input("Password") or an empty text
  /(password|passwd|secret|token|api[_-]?key)["']?\s*[:=]\s*(["'`])(?!\s*\2)[^\s"'`$<{]{6,}\2/i,
];
/** In a question, people write it without quotes. */
const IN_A_QUESTION = /(password|passwd|secret|api[_-]?key)\s*(is|[:=])\s*(?=\S*\d)\S{6,}/i;

export const hasSecret = (code: string) => PATTERNS.some((pattern) => pattern.test(code));

export const questionHasSecret = (text: string) => hasSecret(text) || IN_A_QUESTION.test(text);

/** Files that are made for secrets are never added to a question. */
export const isSecretFile = (path: string) =>
  /(^|[\\/])(\.env(\.(?!example$|sample$|template$)[^\\/]*)?|\.netrc|\.npmrc|\.pypirc|id_(rsa|dsa|ecdsa|ed25519)|[^\\/]*\.(pem|key|p12|pfx|jks))$/i.test(path);

/** For text that is only read, such as the output of tests. */
export const withoutSecrets = (text: string) =>
  text
    .replace(/-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(-----END [A-Z ]*PRIVATE KEY-----|$)/g, '(left out by vorqify)')
    .split('\n')
    .map((line) => (hasSecret(line) ? '(left out by vorqify)' : line))
    .join('\n');
