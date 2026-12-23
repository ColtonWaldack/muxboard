// Turns a tab's split tree into rectangles. All numbers are fractions of the tab's area.

import type { Dir, Id, Tree } from "./model.ts";

export type Rect = { x: number; y: number; w: number; h: number };
export type PaneRect = Rect & { pane: Id };
/** `path` leads from the root to the split: 0 is the first child, 1 the second. */
export type SplitRect = Rect & { path: number[]; dir: Dir; ratio: number };
export type Side = "left" | "right" | "up" | "down";

export function layout(tree: Tree): { panes: PaneRect[]; splits: SplitRect[] } {
  const panes: PaneRect[] = [];
  const splits: SplitRect[] = [];
  const walk = (node: Tree, path: number[], { x, y, w, h }: Rect): void => {
    if (node.type === "leaf") {
      panes.push({ pane: node.pane, x, y, w, h });
      return;
    }
    const { dir, ratio } = node;
    splits.push({ path, dir, ratio, x, y, w, h });
    if (dir === "right") {
      walk(node.a, [...path, 0], { x, y, w: w * ratio, h });
      walk(node.b, [...path, 1], { x: x + w * ratio, y, w: w * (1 - ratio), h });
    } else {
      walk(node.a, [...path, 0], { x, y, w, h: h * ratio });
      walk(node.b, [...path, 1], { x, y: y + h * ratio, w, h: h * (1 - ratio) });
    }
  };
  walk(tree, [], { x: 0, y: 0, w: 1, h: 1 });
  return { panes, splits };
}

/** The pane touching `pane` on the given side. Of several, the top-most or left-most. */
export function neighbour(tree: Tree, pane: Id, side: Side): Id | null {
  const EPS = 1e-6;
  const { panes } = layout(tree);
  const from = panes.find((p) => p.pane === pane);
  if (!from) return null;
  const horizontal = side === "left" || side === "right";
  const touching = panes.filter((p) => {
    const gap = {
      right: p.x - (from.x + from.w),
      left: from.x - (p.x + p.w),
      down: p.y - (from.y + from.h),
      up: from.y - (p.y + p.h),
    }[side];
    const overlaps = horizontal
      ? p.y < from.y + from.h - EPS && p.y + p.h > from.y + EPS
      : p.x < from.x + from.w - EPS && p.x + p.w > from.x + EPS;
    return p !== from && overlaps && Math.abs(gap) < EPS;
  });
  touching.sort((a, b) => (horizontal ? a.y - b.y : a.x - b.x));
  return touching[0]?.pane ?? null;
}

export type Size = { width: number; height: number };

/** How many columns and rows of text there is room for. Null while the size of a letter is not known. */
export function textSize(room: Size, cell: Size, scrollbar: number): { cols: number; rows: number } | null {
  if (!(cell.width > 0 && cell.height > 0)) return null;
  return {
    cols: Math.max(2, Math.floor((room.width - scrollbar) / cell.width)),
    rows: Math.max(1, Math.floor(room.height / cell.height)),
  };
}

export const clampRatio = (ratio: number): number => Math.min(0.9, Math.max(0.1, ratio));

export function setRatio(tree: Tree, path: number[], ratio: number): void {
  let node = tree;
  for (const step of path) {
    if (node.type === "leaf") return;
    node = step === 0 ? node.a : node.b;
  }
  if (node.type === "split") node.ratio = clampRatio(ratio);
}
