// Finds web addresses and file names in a line of terminal text, and writes file names the way
// a shell reads them. Whether a file exists is for the daemon to say.

export type Link = { start: number; end: number } & ({ url: string } | { path: string; line: number | null });

const WEB = /https?:\/\/[^\s"'`<>\\^{|}]+/g;
/** In quotes a name can have spaces. Python puts the line after them. */
const QUOTED = /(["'`])([^"'`]{1,260})\1(?:, line (\d+))?/g;
const PLAIN = /(?:[A-Za-z]:(?=[\\/]))?[^\s"'`<>|:*?()[\]{},;=]+/g;
/** Behind a name: `:12`, `:12:5`, `(12)` or `(12,5)`. */
const LINE = /^:(\d+)(?::\d+)?|^\((\d+)(?:,\s?\d+)?\)/;

const looksLikeFile = (name: string): boolean =>
  /[\\/][^\\/.]|\.[\p{L}\p{N}_-]{1,12}$/u.test(name) && !/^[\d.]+$/.test(name);

/** Everything in the text that may be a link. They can overlap: the first that exists counts. */
export function findLinks(text: string): Link[] {
  const links: Link[] = [];
  for (const { 0: found, index } of text.matchAll(WEB)) {
    let url = found.replace(/[.,;:!?]+$/, "");
    // A closing bracket belongs to the address only if it was opened in it.
    while (/[)\]]$/.test(url) && url.split(/[)\]]/).length > url.split(/[([]/).length) url = url.slice(0, -1).replace(/[.,;:!?]+$/, "");
    links.push({ start: index, end: index + url.length, url });
  }
  const web = [...links];
  for (const { 2: name, 3: line, index } of text.matchAll(QUOTED)) {
    if (looksLikeFile(name)) links.push({ start: index + 1, end: index + 1 + name.length, path: name, line: line ? Number(line) : null });
  }
  for (const { 0: found, index } of text.matchAll(PLAIN)) {
    const name = found.replace(/\.+$/, "");
    if (!looksLikeFile(name) || web.some((link) => index < link.end && index + name.length > link.start)) continue;
    const [suffix, a, b] = LINE.exec(text.slice(index + name.length)) ?? [""];
    links.push({ start: index, end: index + name.length + suffix.length, path: name, line: a || b ? Number(a ?? b) : null });
  }
  return links;
}

/**
 * Pasted text without the control characters that a terminal takes for keys. One of them ends the
 * paste, and what follows would then run as if it was typed.
 */
export function cleanPaste(text: string): string {
  return text.replace(/[^\P{Cc}\t\r\n]/gu, "");
}

/**
 * A path as it has to be typed in a pane whose folder is `cwd`. Null for one with control
 * characters, which could run something.
 */
export function quotePath(path: string, windows: boolean, cwd: string): string | null {
  if (/\p{Cc}/u.test(path)) return null;
  if (windows && !/^\\\\wsl\.localhost\\/i.test(cwd)) {
    // PowerShell also takes the curly ones for quotes.
    return /[$`\u2018-\u201f]/.test(path) ? `'${path.replace(/['\u2018-\u201b]/g, "$&$&")}'` : `"${path}"`;
  }
  const inside = path
    .replace(/^\\\\wsl\.localhost\\[^\\]+/i, "")
    .replace(/^([a-z]):(?=\\)/i, (_, drive: string) => `/mnt/${drive.toLowerCase()}`);
  return (windows ? inside.replaceAll("\\", "/") : path).replace(/[^\p{L}\p{N}_\-.,:/@+%]/gu, "\\$&");
}
