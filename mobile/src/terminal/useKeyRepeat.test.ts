// @vitest-environment jsdom
import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { KEY_REPEAT_DELAY_MS as DELAY, KEY_REPEAT_INTERVAL_MS as INTERVAL, useKeyRepeat } from './useKeyRepeat';
import type { TerminalKey } from './protocol';

const app = vi.hoisted(() => ({ listeners: new Set<(state: string) => void>() }));
vi.mock('react-native', () => ({
  AppState: {
    addEventListener: (_: 'change', listener: (state: string) => void) => {
      app.listeners.add(listener);
      return { remove: () => app.listeners.delete(listener) };
    },
  },
}));

function setup(key: TerminalKey, send = vi.fn<(key: TerminalKey) => Promise<void> | void>()) {
  const hook = renderHook(() => useKeyRepeat(key, send));
  return { ...hook, send, repeat: hook.result.current };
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
    const { repeat, send } = setup('ArrowUp');
    repeat.tap();
    await elapse(1000);
    expect(send).toHaveBeenCalledOnce();
  });
});
