/** Filters items by title. Every word has to appear; better matches of the first word come first. */
export function search<T extends { title: string }>(items: T[], query: string): T[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return items;
  const rank = (title: string): number => {
    const at = title.indexOf(words[0]);
    if (at === 0) return 0;
    return words[0] && title.split(/[^\p{L}\p{N}]+/u).some((word) => word.startsWith(words[0])) ? 1 : 2;
  };
  return items
    .map((item) => ({ item, title: item.title.toLowerCase() }))
    .filter(({ title }) => words.every((word) => title.includes(word)))
    .sort((a, b) => rank(a.title) - rank(b.title)) // stable, so equals keep their order
    .map(({ item }) => item);
}
