import { describe, expect, it } from 'vitest';
import { TabTree } from './tab-tree';

const t = Array.from({ length: 6 }, (_, index) => `t${index}`);

describe('TabTree, as in shellfox-core', () => {
  it('keeps flat order on every level', () => {
    // t0 ─┬ t2 ─ t4
    //     └ t3
    // t1
    const tree = new TabTree([[t[0], null], [t[1], null], [t[2], t[0]], [t[3], t[0]], [t[4], t[2]]]);
    expect(tree.tabs()).toEqual([t[0], t[1], t[2], t[3], t[4]]);
    expect(tree.children(null)).toEqual([t[0], t[1]]);
    expect(tree.children(t[0])).toEqual([t[2], t[3]]);
    expect(tree.siblings(t[3])).toEqual([t[2], t[3]]);
    expect(tree.ancestors(t[4])).toEqual([t[2], t[0]]);
    expect(tree.root(t[4])).toBe(t[0]);
    expect(tree.root(t[1])).toBe(t[1]);
    expect(tree.depth(t[4])).toBe(2);
    expect(tree.subtree(t[0])).toEqual([t[0], t[2], t[4], t[3]]);
    expect(tree.descendantCount(t[0])).toBe(3);
    expect(tree.descendantCount(t[1])).toBe(0);
    expect(tree.height(t[0])).toBe(2);
    expect(tree.height(t[1])).toBe(0);
    expect(tree.parent(t[2])).toBe(t[0]);
    expect(tree.parent(t[0])).toBeNull();
  });
  it('hands the subtabs of a hidden tab to its nearest kept ancestor', () => {
    const tree = new TabTree([[t[0], null], [t[1], t[0]], [t[2], t[1]], [t[3], t[1]]]);
    const visible = tree.visible(id => id !== t[1]);
    expect(visible.tabs()).toEqual([t[0], t[2], t[3]]);
    expect(visible.children(t[0])).toEqual([t[2], t[3]]);
    expect(tree.visible(id => id !== t[0]).children(null)).toEqual([t[1]]);
  });
  it('picks the previous sibling, then the next, then the nearest alive ancestor', () => {
    const tree = new TabTree([[t[0], null], [t[1], t[0]], [t[2], t[0]], [t[3], t[0]], [t[4], null]]);
    expect(tree.successor(t[2], id => id !== t[2])).toBe(t[1]);
    expect(tree.successor(t[1], id => id !== t[1])).toBe(t[2]);
    expect(tree.successor(t[2], id => id === t[0] || id === t[4])).toBe(t[0]);
    expect(tree.successor(t[0], id => id === t[4])).toBe(t[4]);
    expect(tree.successor(t[0], () => false)).toBeNull();
    expect(tree.successor('unknown', () => true)).toBeNull();
    // t2 went with its parent t0: start from t0, not from t2.
    expect(tree.successor(t[2], id => id !== t[0] && id !== t[2])).toBe(t[4]);
  });
  it('turns missing parents and loops into roots', () => {
    const tree = new TabTree([[t[0], 'hidden'], [t[1], t[2]], [t[2], t[1]], [t[3], t[3]]]);
    expect(tree.parent(t[0])).toBeNull();
    expect(tree.parent(t[3])).toBeNull();
    expect(tree.children(null)).toEqual([t[0], t[1], t[2], t[3]]);
    expect(tree.siblings('hidden')).toEqual([]);
    expect(tree.subtree('hidden')).toEqual([]);
    expect(tree.contains('hidden')).toBe(false);
  });
  it('lists a repeated tab once', () => {
    const tree = new TabTree([[t[0], null], [t[1], t[0]], [t[1], t[0]]]);
    expect(tree.tabs()).toEqual([t[0], t[1]]);
    expect(tree.children(t[0])).toEqual([t[1]]);
  });
});
