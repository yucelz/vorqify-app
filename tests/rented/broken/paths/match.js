/**
 * Whether a path fits a pattern, and which values it has. Null if it does not fit.
 * `:name` is exactly one piece, `:name?` one or none, and `*name` any number of pieces, also none.
 */
export function match(pattern, path) {
  const wanted = pieces(pattern);
  const given = pieces(path).map(decodeURIComponent);
  const values = {};
  let at = 0;
  for (const piece of wanted) {
    if (piece.startsWith('*')) {
      values[piece.slice(1)] = given.slice(at).join('/');
      at = given.length;
    } else if (piece.startsWith(':')) {
      const optional = piece.endsWith('?');
      if (at < given.length) values[piece.slice(1, optional ? -1 : undefined)] = given[at++];
      else if (!optional) return null;
    } else if (piece !== given[at++]) {
      return null;
    }
  }
  return at === given.length ? values : null;
}

export const pieces = (path) => path.split('/').filter(Boolean);
