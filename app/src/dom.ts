// Two helpers for building elements. Text always goes in as text, never as HTML: much of it
// comes from whatever runs in the terminals.

type Child = Node | string | null | undefined | false;
type Props = { [name: string]: unknown };

/** Builds an element. `on...` props are listeners, null and false props are left out. */
export function h<K extends keyof HTMLElementTagNameMap>(tag: K, props: Props = {}, ...children: Child[]): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (value === null || value === undefined || value === false) continue;
    if (name.startsWith("on")) el.addEventListener(name.slice(2), value as EventListener);
    else el.setAttribute(name, value === true ? "" : String(value));
  }
  el.append(...children.filter((child): child is Node | string => child !== null && child !== undefined && child !== false));
  return el;
}

const SVG = "http://www.w3.org/2000/svg";

/** An icon from the symbols in index.html. */
export function icon(name: "plus" | "x" | "dots" | "branch" | "caret" | "folder" | "split-h" | "split-v" | "gear"): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "i");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG, "use");
  use.setAttribute("href", `#${name}`);
  svg.append(use);
  return svg;
}
