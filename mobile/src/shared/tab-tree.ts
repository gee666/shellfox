/**
 * Parent links between a session's tabs, ported from
 * `crates/shellfox-core/src/tab_tree.rs`. The flat tab order is the only
 * order: siblings keep their relative position in it. Keep both in step so
 * every client agrees on orphans, levels and the tab shown after a close.
 */
export type TabLink = readonly [id: string, parent: string | null];

/** Root tabs have depth 0; a tab may sit at most this many levels deep, minus one. */
export const MAX_TAB_DEPTH = 16;

export class TabTree {
  private readonly order: string[] = [];
  private readonly parents = new Map<string, string | null>();
  private readonly kids = new Map<string | null, string[]>();

  /**
   * Takes tabs in flat order. A parent missing from the input (hidden,
   * filtered or closed) makes the tab a root, and so does a link that would
   * close a loop in corrupt input.
   */
  constructor(tabs: Iterable<TabLink> = []) {
    const links = [...tabs];
    const declared = new Map(links);
    for (const [id, parent] of links) {
      const kept = parent !== null && declared.has(parent) && !loops(declared, id, parent) ? parent : null;
      this.parents.set(id, kept);
    }
    const seen = new Set<string>();
    for (const [id] of links) {
      if (seen.has(id)) continue;
      seen.add(id);
      this.order.push(id);
      const parent = this.parents.get(id) ?? null;
      const level = this.kids.get(parent);
      if (level) level.push(id);
      else this.kids.set(parent, [id]);
    }
  }

  /**
   * The tree of the tabs `keep` accepts. A tab whose parent is dropped hangs
   * from its nearest kept ancestor, so hiding a tab never moves its subtabs
   * to the top level.
   */
  visible(keep: (id: string) => boolean): TabTree {
    return new TabTree(this.order.filter(keep).map(id => [id, this.ancestors(id).find(keep) ?? null] as const));
  }

  /** All tabs in flat order. */
  tabs(): readonly string[] { return this.order; }

  /**
   * The tab to show once `gone` disappears, read from the tree that still
   * had it. When `gone` went with its ancestors, it starts from the topmost
   * one that went: its nearest earlier sibling, then the next one, then the
   * nearest ancestor that `alive` accepts. Null leaves the choice to the
   * caller, normally the first top-level tab.
   */
  successor(selected: string, alive: (id: string) => boolean): string | null {
    let gone = selected;
    for (const ancestor of this.ancestors(selected)) {
      if (alive(ancestor)) break;
      gone = ancestor;
    }
    const siblings = this.siblings(gone);
    const index = siblings.indexOf(gone);
    if (index < 0) return null;
    const candidates = [...siblings.slice(0, index).reverse(), ...siblings.slice(index + 1)];
    return candidates.find(alive) ?? this.ancestors(gone).find(alive) ?? null;
  }

  contains(id: string): boolean { return this.parents.has(id); }

  parent(id: string): string | null { return this.parents.get(id) ?? null; }

  /** Children of `parent` in flat order; null gives the top level. */
  children(parent: string | null): readonly string[] { return this.kids.get(parent) ?? []; }

  /** The tabs on `id`'s level, `id` included. Empty for an unknown tab. */
  siblings(id: string): readonly string[] {
    return this.contains(id) ? this.children(this.parent(id)) : [];
  }

  /** Nearest first; empty for a root. */
  ancestors(id: string): string[] {
    const ancestors: string[] = [];
    for (let current = this.parent(id); current !== null; current = this.parent(current)) ancestors.push(current);
    return ancestors;
  }

  /** The top-level tab above `id`, or `id` itself. */
  root(id: string): string { return this.ancestors(id).at(-1) ?? id; }

  depth(id: string): number { return this.ancestors(id).length; }

  /** `id` and every tab below it, parents before children, siblings in order. */
  subtree(id: string): string[] {
    if (!this.contains(id)) return [];
    const order: string[] = [];
    const stack = [id];
    for (let next = stack.pop(); next !== undefined; next = stack.pop()) {
      order.push(next);
      stack.push(...[...this.children(next)].reverse());
    }
    return order;
  }

  descendantCount(id: string): number { return Math.max(0, this.subtree(id).length - 1); }

  /** Levels below `id`, 0 for a leaf. */
  height(id: string): number {
    return Math.max(0, ...this.children(id).map(child => this.height(child) + 1));
  }
}

/** Whether following parents from `parent` reaches `id` again. */
function loops(declared: ReadonlyMap<string, string | null>, id: string, parent: string): boolean {
  let current: string | null = parent;
  for (let step = 0; step <= declared.size; step++) {
    if (current === null) return false;
    if (current === id) return true;
    current = declared.get(current) ?? null;
  }
  return true;
}
