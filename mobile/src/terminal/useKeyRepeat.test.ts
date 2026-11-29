// @vitest-environment jsdom
import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { KEY_REPEAT_DELAY_MS as DELAY, KEY_REPEAT_INTERVAL_MS as INTERVAL, useKeyRepeat } from './useKeyRepeat';
import { useStickyModifiers } from './useStickyModifiers';
import { emptyModifiers, type TerminalKey, type TerminalModifiers } from './protocol';

const app = vi.hoisted(() => ({ listeners: new Set<(state: string) => void>() }));
vi.mock('react-native', () => ({
  AppState: {
    addEventListener: (_: 'change', listener: (state: string) => void) => {
      app.listeners.add(listener);
      return { remove: () => app.listeners.delete(listener) };
    },
  },
}));

function setup(key: TerminalKey, send = vi.fn<(key: TerminalKey) => Promise<void> | void>(), onHold = vi.fn()) {
  const hook = renderHook(() => useKeyRepeat(key, send, onHold));
  return { ...hook, send, onHold, repeat: hook.result.current };
}
const elapse = async (ms: number) => { await act(async () => { await vi.advanceTimersByTimeAsync(ms); }); };

beforeEach(() => { vi.useFakeTimers(); app.listeners.clear(); });
afterEach(() => { vi.useRealTimers(); });

describe('useKeyRepeat', () => {
  it('sends exactly one key for a short tap', async () => {
    const { repeat, send } = setup('ArrowUp');
    repeat.start();
    expect(send).toHaveBeenCalledExactlyOnceWith('ArrowUp');
    await elapse(DELAY - 1);
    repeat.stop();
    await elapse(1000);
    expect(send).toHaveBeenCalledOnce();
  });

  it('repeats a held arrow after the delay at the interval until release', async () => {
    const { repeat, send } = setup('ArrowLeft');
    repeat.start();
    await elapse(DELAY);
    expect(send).toHaveBeenCalledOnce();
    await elapse(INTERVAL * 4);
    expect(send).toHaveBeenCalledTimes(5);
    repeat.stop();
    await elapse(1000);
    expect(send).toHaveBeenCalledTimes(5);
    expect(send.mock.calls.every(([key]) => key === 'ArrowLeft')).toBe(true);
  });

  it.each(['Escape', 'Tab', 'Enter', 'F1', 'c'])('does not repeat %s', async key => {
    const { repeat, send } = setup(key);
    repeat.start();
    await elapse(DELAY + INTERVAL * 10);
    expect(send).toHaveBeenCalledOnce();
  });

  it('skips ticks while a write is pending instead of queueing them', async () => {
    let finish!: () => void;
    const send = vi.fn(() => new Promise<void>(resolve => { finish = resolve; }));
    const { repeat } = setup('ArrowDown', send);
    repeat.start();
    await elapse(DELAY + INTERVAL * 10);
    expect(send).toHaveBeenCalledOnce();
    await act(async () => { finish(); });
    await elapse(INTERVAL);
    expect(send).toHaveBeenCalledTimes(2);
    await act(async () => { finish(); });
    repeat.stop();
    await elapse(1000);
    expect(send).toHaveBeenCalledTimes(2);
  });

  it('keeps repeating after a failed write', async () => {
    const send = vi.fn(() => Promise.reject(new Error('dropped')));
    const { repeat } = setup('ArrowRight', send);
    repeat.start();
    await elapse(DELAY + INTERVAL * 2);
    expect(send).toHaveBeenCalledTimes(3);
    repeat.stop();
  });

  it('stops on unmount', async () => {
    const { repeat, send, unmount } = setup('ArrowUp');
    repeat.start();
    await elapse(DELAY + INTERVAL);
    unmount();
    await elapse(1000);
    expect(send).toHaveBeenCalledTimes(2);
    expect(app.listeners.size).toBe(0);
  });

  it.each(['background', 'inactive'])('stops when the app becomes %s', async state => {
    const { repeat, send } = setup('ArrowUp');
    repeat.start();
    await elapse(DELAY + INTERVAL);
    act(() => app.listeners.forEach(listener => listener(state)));
    await elapse(1000);
    expect(send).toHaveBeenCalledTimes(2);
  });

  it('restarts cleanly when pressed again without a release', async () => {
    const { repeat, send } = setup('ArrowUp');
    repeat.start();
    await elapse(DELAY - 100);
    repeat.start();
    await elapse(DELAY - 1);
    expect(send).toHaveBeenCalledTimes(2);
    repeat.stop();
  });

  it('tap sends one key without arming a repeat', async () => {
    const { repeat, send, onHold } = setup('ArrowUp');
    repeat.tap();
    await elapse(1000);
    expect(send).toHaveBeenCalledOnce();
    expect(onHold).not.toHaveBeenCalled();
  });

  it('brackets a repeating hold once, across restarts, and not for keys that never repeat', async () => {
    const { repeat, onHold } = setup('ArrowUp');
    repeat.start();
    repeat.start();
    expect(onHold.mock.calls).toEqual([[true]]);
    repeat.stop();
    repeat.stop();
    expect(onHold.mock.calls).toEqual([[true], [false]]);
    const other = setup('Escape');
    other.repeat.start();
    other.repeat.stop();
    expect(other.onHold).not.toHaveBeenCalled();
  });

  it.each(['release', 'background'])('keeps a latched Ctrl on every repeat of a hold with slow writes, then releases 430 ms after %s', async end => {
    const WRITE_MS = 700;
    const sent: TerminalModifiers[] = [];
    const hook = renderHook(() => {
      const sticky = useStickyModifiers(() => undefined);
      const send = (_key: TerminalKey) => {
        sent.push(sticky.current.current);
        sticky.activity();
        return new Promise<void>(resolve => { setTimeout(resolve, WRITE_MS); });
      };
      return { sticky, repeat: useKeyRepeat('ArrowLeft', send, sticky.hold) };
    });
    const ctrl = { ...emptyModifiers, ctrl: true };
    act(() => hook.result.current.sticky.toggle('ctrl'));
    act(() => hook.result.current.repeat.start());
    await elapse(WRITE_MS * 4);
    expect(sent.length).toBeGreaterThanOrEqual(4);
    expect(sent.every(modifiers => modifiers.ctrl)).toBe(true);
    expect(hook.result.current.sticky.modifiers).toEqual(ctrl);
    if (end === 'release') act(() => hook.result.current.repeat.stop());
    else act(() => app.listeners.forEach(listener => listener('background')));
    const count = sent.length;
    await elapse(429);
    expect(hook.result.current.sticky.modifiers).toEqual(ctrl);
    await elapse(1);
    expect(hook.result.current.sticky.modifiers).toEqual(emptyModifiers);
    await elapse(1000);
    expect(sent).toHaveLength(count);
  });
});
