// @vitest-environment jsdom
import { act, renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { TabDto } from './shared/contracts';
import { TabTree } from './shared/tab-tree';
import { LastViewed, moveWithinLevel, sessionTabTree, subtreeDot, treeRows, useTabSelection } from './tab-levels';

const tab = (id: string, overrides: Partial<TabDto> = {}): TabDto => ({
  id, sessionId: 'session', title: id, cwd: '/work', ordinal: 0, createdAt: '2026-01-01',
  lifecycle: 'open', status: 'waiting', agents: 0, monitoringReason: null, error: null, ...overrides,
});

describe('session tab levels', () => {
  it('hides closed tabs and hangs their subtabs from the nearest viewable ancestor', () => {
    const tabs = [tab('a'), tab('b', { lifecycle: 'closed' }), tab('c'), tab('d', { lifecycle: 'closed', profileId: 'automation-pipe' })];
    const tree = sessionTabTree(tabs, { b: 'a', c: 'b' });
    expect(tree.tabs()).toEqual(['a', 'c', 'd']);
    expect(tree.children('a')).toEqual(['c']);
    expect(sessionTabTree(tabs, null).children(null)).toEqual(['a', 'c', 'd']);
  });
  it('moves a tab past its level neighbour by swapping flat positions in the full permutation', () => {
    const tabs = [tab('a'), tab('x'), tab('b'), tab('gone', { lifecycle: 'closed' }), tab('c')];
    const tree = sessionTabTree(tabs, { b: 'a', c: 'a' });
    expect(moveWithinLevel(tabs, tree, 'c', -1)).toEqual(['a', 'x', 'c', 'gone', 'b']);
    expect(moveWithinLevel(tabs, tree, 'b', 1)).toEqual(['a', 'x', 'c', 'gone', 'b']);
    expect(moveWithinLevel(tabs, tree, 'b', -1)).toBeNull();
    expect(moveWithinLevel(tabs, tree, 'a', 1)).toEqual(['x', 'a', 'b', 'gone', 'c']);
    expect(moveWithinLevel(tabs, tree, 'gone', 1)).toBeNull();
  });
  it('tints a badge by the most urgent descendant, not the tab itself', () => {
    const tabs = new Map([tab('a', { status: 'error' }), tab('b', { status: 'running' }), tab('c', { status: 'running' })].map(item => [item.id, item]));
    const tree = new TabTree([['a', null], ['b', 'a'], ['c', 'b']]);
    expect(subtreeDot(tree, 'a', tabs, {}).kind).toBe('running');
    expect(subtreeDot(tree, 'a', tabs, { c: true }).kind).toBe('busy');
    expect(subtreeDot(tree, 'c', tabs, {}).kind).toBe('shell');
  });
  it('lays out connectors that continue only past rows with a later sibling', () => {
    // r ─┬ a ─┬ a1
    //    │    └ a2
    //    └ b ── b1
    const tree = new TabTree([['r', null], ['a', 'r'], ['a1', 'a'], ['a2', 'a'], ['b', 'r'], ['b1', 'b'], ['other', null]]);
    expect(treeRows(tree, 'r')).toEqual([
      { id: 'r', depth: 0, more: false, guides: [] },
      { id: 'a', depth: 1, more: true, guides: [] },
      { id: 'a1', depth: 2, more: true, guides: [true] },
      { id: 'a2', depth: 2, more: false, guides: [true] },
      { id: 'b', depth: 1, more: false, guides: [] },
      { id: 'b1', depth: 2, more: false, guides: [false] },
    ]);
  });
});

describe('tab selection', () => {
  const tree = (links: [string, string | null][]) => new TabTree(links);
  it('defaults to the first top-level tab and follows the successor rule when the choice disappears', () => {
    const full = tree([['r', null], ['a', 'r'], ['b', 'r'], ['c', 'r'], ['s', null]]);
    const view = renderHook(({ current }) => useTabSelection(current), { initialProps: { current: full } });
    expect(view.result.current[0]).toBe('r');
    act(() => view.result.current[1]('b'));
    expect(view.result.current[0]).toBe('b');
    view.rerender({ current: tree([['r', null], ['a', 'r'], ['c', 'r'], ['s', null]]) });
    expect(view.result.current[0]).toBe('a');
    view.rerender({ current: tree([['r', null], ['c', 'r'], ['s', null]]) });
    expect(view.result.current[0]).toBe('c');
    view.rerender({ current: tree([['r', null], ['s', null]]) });
    expect(view.result.current[0]).toBe('r');
    view.rerender({ current: tree([['s', null]]) });
    expect(view.result.current[0]).toBe('s');
    view.rerender({ current: tree([['t', null], ['s', null]]) });
    expect(view.result.current[0]).toBe('s');
  });
  it('moves past a closed subtree to the neighbour of its topmost closed tab', () => {
    // A ─┬ B ─ B1
    //    └ C
    const view = renderHook(({ current }) => useTabSelection(current), { initialProps: { current: tree([['A', null], ['B', 'A'], ['B1', 'B'], ['C', 'A']]) } });
    act(() => view.result.current[1]('B1'));
    view.rerender({ current: tree([['A', null], ['C', 'A']]) });
    expect(view.result.current[0]).toBe('C');
  });
  it('waits for a chosen tab that the tree has not seen yet', () => {
    const view = renderHook(({ current }) => useTabSelection(current), { initialProps: { current: tree([['r', null]]) } });
    act(() => view.result.current[1]('new'));
    expect(view.result.current[0]).toBe('r');
    view.rerender({ current: tree([['r', null], ['new', 'r']]) });
    expect(view.result.current[0]).toBe('new');
  });
  it('falls back to the first top-level tab when nothing on the old path is alive', () => {
    const view = renderHook(({ current }) => useTabSelection(current), { initialProps: { current: tree([['r', null], ['a', 'r'], ['s', null]]) } });
    act(() => view.result.current[1]('a'));
    view.rerender({ current: tree([['s', null]]) });
    expect(view.result.current[0]).toBe('s');
  });
});

describe('last viewed child', () => {
  it('enters a level at its last viewed child, per scope, else at the first child', () => {
    const tree = new TabTree([['r', null], ['a', 'r'], ['b', 'r'], ['b1', 'b']]);
    const memory = new LastViewed(2);
    expect(memory.child('one', tree, 'r')).toBe('a');
    memory.remember('one', tree, 'b');
    memory.remember('one', tree, 'r');
    expect(memory.child('one', tree, 'r')).toBe('b');
    expect(memory.child('two', tree, 'r')).toBe('a');
    expect(memory.child('one', new TabTree([['r', null], ['a', 'r']]), 'r')).toBe('a');
    memory.remember('one', tree, 'b1');
    memory.remember('two', tree, 'b');
    expect(memory.child('one', tree, 'r')).toBe('a');
    expect(memory.child('one', tree, 'b')).toBe('b1');
    expect(memory.child('one', tree, 'b1')).toBeNull();
  });
});
