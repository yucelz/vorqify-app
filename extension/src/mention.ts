/** Files and folders that a question names with @. No VS Code in here, so it is easy to test. */
import { isSecretFile } from './private.ts';

/** Code and other text. Everything else can't be read by the model. */
const TEXT = /\.([cm]?[jt]sx?|vue|svelte|astro|pyi?|ipynb|rs|go|java|kts?|rb|php|c|cc|cpp|h|hpp|cs|swift|scala|dart|lua|r|jl|ex|exs|sh|bash|ps1|bat|sql|graphql|proto|html?|css|scss|sass|less|xml|svg|md|mdx|rst|txt|json|jsonc|ya?ml|toml|ini|cfg|conf|properties|csv|gradle|tf)$|(^|\/)(Dockerfile|Makefile|Procfile|Gemfile|Rakefile|\.gitignore|\.env\.(example|sample|template))$/i;
/** Written by programs, long, and never what somebody asks about. */
const MADE = /(^|\/)(package-lock\.json|[^/]*\.min\.(js|css)|[^/]*\.(svg|ipynb|csv))$/i;
export const isText = (name: string) => TEXT.test(name) && !isSecretFile(name);

/** What follows each @, without the sign that ends a sentence. */
export function mentionsIn(question: string): string[] {
  const found = [...question.matchAll(/(?:^|[\s(,])@(?:"([^"\n]+)"|([^\s"(),;]+))/g)].map(([, quoted, bare]) => quoted ?? bare!.replace(/[.:!?]+$/, ''));
  return [...new Set(found.map((name) => name.replace(/^\.\//, '')).filter(Boolean))];
}

/** How a name is written in a question. */
export const mention = (name: string) => (/[\s"(),;]/.test(name) ? `@"${name}"` : `@${name}`);

export interface Named {
  files: string[];
  /** The folders among the names, with what is in them. */
  folders: Map<string, string[]>;
  /** Why the question can't be sent, or nothing. */
  problem: string;
}

/** `names` are all files of the project, such as src/cart.py. */
export function findNamed(question: string, names: string[]): Named {
  const files = new Set<string>();
  const folders = new Map<string, string[]>();
  const stop = (problem: string): Named => ({ files: [], folders: new Map(), problem });
  for (const word of mentionsIn(question)) {
    if (isSecretFile(word)) return stop(`${word} is not sent, because files like this often hold passwords or keys. Nothing was sent.`);
    const folder = word.replace(/\/+$/, '');
    if (names.includes(word)) files.add(word);
    else {
      const ending = names.filter((name) => name.endsWith(`/${word}`));
      const inside = names.filter((name) => name.startsWith(`${folder}/`) && !MADE.test(name));
      if (inside.length) folders.set(`${folder}/`, inside);
      else if (ending.length === 1) files.add(ending[0]!);
      else if (ending.length) return stop(`There is more than one ${word}: ${some(ending)}. Write which one you mean.`);
      // @property or @types/node in a question is not a file.
      else if (isText(word) || word.endsWith('/')) return stop(`vorqify found no ${word} in this project. Type @ and choose it from the list.`);
    }
  }
  return { files: [...files], folders, problem: '' };
}

/** "a, b, c and 4 more" */
export const some = (names: string[], most = 8) => names.slice(0, most).join(', ') + (names.length > most ? ` and ${names.length - most} more` : '');

/** The list while someone types after @. Those in `open` come first. */
export function suggest(typed: string, names: string[], open: string[] = [], most = 8): string[] {
  const wanted = typed.toLowerCase();
  const folders = new Set<string>();
  for (const name of names) for (let end = name.indexOf('/'); end > 0; end = name.indexOf('/', end + 1)) folders.add(name.slice(0, end + 1));
  const score = (name: string) => {
    const path = name.toLowerCase();
    const last = path.replace(/\/$/, '').split('/').pop()!;
    const place = last.startsWith(wanted) ? 0 : path.startsWith(wanted) ? 1 : last.includes(wanted) ? 2 : path.includes(wanted) ? 3 : 9;
    return place * 2 + (open.includes(name) ? 0 : 1);
  };
  return [...names, ...folders]
    .map((name) => ({ name, score: score(name) }))
    .filter(({ score }) => score < 18)
    .sort((a, b) => a.score - b.score || a.name.split('/').length - b.name.split('/').length || a.name.localeCompare(b.name))
    .slice(0, most)
    .map(({ name }) => name);
}

/** As many as fit, in their order. */
export function fitting(files: { name: string; letters: number }[], most: number): string[] {
  let left = most;
  return files.filter(({ letters }) => letters <= left && ((left -= letters), true)).map(({ name }) => name);
}
