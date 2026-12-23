// Commands as one line of text, the way they are typed into a field, and as a list of arguments.

/** The arguments in a command line. Null if a quote is not closed. */
export function splitArgs(text: string): string[] | null {
  const args: string[] = [];
  let arg: string | null = null;
  let quote = "";
  // A backslash is only a backslash, because paths on Windows are full of them.
  for (const char of text) {
    if (char === quote) quote = "";
    else if (quote) arg += char;
    else if (char === '"' || char === "'") {
      quote = char;
      arg ??= "";
    } else if (!/\s/.test(char)) arg = (arg ?? "") + char;
    else if (arg !== null) {
      args.push(arg);
      arg = null;
    }
  }
  if (quote) return null;
  return arg === null ? args : [...args, arg];
}

export function joinArgs(args: string[]): string {
  return args.map((arg) => {
    if (/^[^\s"']+$/.test(arg)) return arg;
    if (!arg.includes('"')) return `"${arg}"`;
    return arg.includes("'") ? arg.split('"').map((part) => `"${part}"`).join(`'"'`) : `'${arg}'`;
  }).join(" ");
}
