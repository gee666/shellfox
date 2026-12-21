import { useEffect, useRef, useState } from 'react';
import type { TabDto } from './shared/contracts';
import { TabTree } from './shared/tab-tree';
import { isAutomationView, isViewableTab } from './shared/terminal-view';
import { mostUrgent, tabDot, type DotState } from './shared/terminal-status';
import type { TabParents } from './snapshot-read';

/**
 * The session's tabs as the screen shows them: viewable tabs only, each
 * hanging from its nearest viewable ancestor. Null parents mean a host that
 * predates subtabs, where every tab is top-level.
 */
export function sessionTabTree(tabs: readonly TabDto[], parents: TabParents | null): TabTree {
  const viewable = new Set(tabs.filter(isViewableTab).map(tab => tab.id));
  return new TabTree(tabs.map(tab => [tab.id, parents?.[tab.id] ?? null] as const)).visible(id => viewable.has(id));
}

/** Automation views replay a run; they stay top-level and never get subtabs. */
export const canParent = (tab: TabDto) => !isAutomationView(tab);

/**
 * The complete flat permutation with `id` swapped with its neighbour on its
 * level, or null at the level's edge. Hosts take only whole permutations.
 */
export function moveWithinLevel(tabs: readonly TabDto[], tree: TabTree, id: string, offset: -1 | 1): string[] | null {
  const level = tree.siblings(id);
  const other = level[level.indexOf(id) + offset];
  if (!level.includes(id) || other === undefined) return null;
  const order = tabs.map(tab => tab.id);
  const from = order.indexOf(id), to = order.indexOf(other);
  [order[from], order[to]] = [order[to], order[from]];
  return order;
}

/** Badge status: the most urgent dot among the tab's descendants. */
export function subtreeDot(tree: TabTree, id: string, tabs: ReadonlyMap<string, TabDto>, busy: Readonly<Record<string, boolean>>): DotState {
  return mostUrgent(tree.subtree(id).slice(1).flatMap(child => {
    const tab = tabs.get(child);
    return tab ? [tabDot(tab, busy[child])] : [];
  }));
}

export interface TreeRow {
  id: string;
  /** Levels below the root. */
  depth: number;
  /** Whether a sibling follows, so the connector continues past this row. */
  more: boolean;
  /** Per ancestor level below the root, whether its connector passes this row. */
  guides: boolean[];
}
/** The rows of `root`'s tree diagram, parents before children. */
export function treeRows(tree: TabTree, root: string): TreeRow[] {
  const hasNext = (id: string) => tree.siblings(id).at(-1) !== id;
  return tree.subtree(root).map(id => {
    const ancestors = tree.ancestors(id);
    const depth = ancestors.indexOf(root) + 1;
    return { id, depth, more: depth > 0 && hasNext(id), guides: ancestors.slice(0, depth - 1).reverse().map(hasNext) };
  });
}

/**
 * The tab to show. An explicit choice that disappears moves to its successor
 * in the tree that still had it, else the first top-level tab. A chosen tab
 * the tree has not seen yet, such as one just created, waits for it.
 */
export function useTabSelection(tree: TabTree): [string | null, (id: string) => void] {
  const [selected, setSelected] = useState<string | null>(null);
  const previous = useRef(tree);
  const fallback = tree.children(null)[0] ?? null;
  let active = fallback, gone = false;
  if (selected !== null && tree.contains(selected)) active = selected;
  else if (selected !== null && previous.current.contains(selected)) {
    gone = true;
    active = previous.current.successor(selected, id => tree.contains(id)) ?? fallback;
  }
  useEffect(() => {
    previous.current = tree;
    if (gone) setSelected(active);
  });
  return [active, setSelected];
}

/**
 * The last child viewed under each parent, per host and session, for as long
 * as the app runs. Entering a level goes back to it.
 */
export class LastViewed {
  private readonly children = new Map<string, string>();
  constructor(private readonly limit = 1000) {}

  remember(scope: string, tree: TabTree, id: string): void {
    const parent = tree.parent(id);
    if (parent === null) return;
    const key = `${scope}\n${parent}`;
    this.children.delete(key);
    this.children.set(key, id);
    const oldest = this.children.keys().next();
    if (this.children.size > this.limit && !oldest.done) this.children.delete(oldest.value);
  }

  /** The child to show when entering `parent`'s level: the last one viewed, else the first. */
  child(scope: string, tree: TabTree, parent: string): string | null {
    const last = this.children.get(`${scope}\n${parent}`);
    return last !== undefined && tree.parent(last) === parent ? last : tree.children(parent)[0] ?? null;
  }
}
