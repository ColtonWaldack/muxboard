/** How far apart a title has these letters, in this order. Null if it does not have them. */
function spread(title: string, letters: string): number | null {
  const first = title.indexOf(letters[0]);
  let at = first - 1;
  for (const letter of letters) {
    at = title.indexOf(letter, at + 1);
    if (at < 0) return null;
  }
  return at - first;
}

/**
 * Filters items by title. Every word has to appear; better matches of the first word come first.
 * If nothing has them, the letters are enough, as in `rcpt` for a receipt.
 */
export function search<T extends { title: string }>(items: T[], query: string): T[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return items;
  const rank = (title: string): number => {
    const at = title.indexOf(words[0]);
    if (at === 0) return 0;
    return words[0] && title.split(/[^\p{L}\p{N}]+/u).some((word) => word.startsWith(words[0])) ? 1 : 2;
  };
  const all = items.map((item) => ({ item, title: item.title.toLowerCase() }));
  const found = all
    .filter(({ title }) => words.every((word) => title.includes(word)))
    .sort((a, b) => rank(a.title) - rank(b.title)) // stable, so equals keep their order
    .map(({ item }) => item);
  if (found.length > 0) return found;
  return all
    .flatMap(({ item, title }) => {
      const far = spread(title, words.join(""));
      return far === null ? [] : [{ item, far }];
    })
    .sort((a, b) => a.far - b.far)
    .map(({ item }) => item);
}
