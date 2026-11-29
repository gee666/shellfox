import { useCallback, useEffect, useRef } from 'react';
import { AppState } from 'react-native';
import type { TerminalKey } from './protocol';

export const KEY_REPEAT_DELAY_MS = 400;
export const KEY_REPEAT_INTERVAL_MS = 50;
const repeatable: ReadonlySet<TerminalKey> = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight']);

/**
 * Press-and-hold auto-repeat for a key-bar key. Press-in sends the key once;
 * arrows then repeat while held. A tick is skipped while the previous write is
 * still pending, so a held key never builds a backlog.
 */
export function useKeyRepeat(key: TerminalKey, send: (key: TerminalKey) => Promise<void> | void) {
  const sendRef = useRef(send);
  sendRef.current = send;
  const pending = useRef(false);
  const delay = useRef<ReturnType<typeof setTimeout> | null>(null);
  const interval = useRef<ReturnType<typeof setInterval> | null>(null);

  const write = useCallback(() => {
    pending.current = true;
    const done = () => { pending.current = false; };
    Promise.resolve(sendRef.current(key)).then(done, done);
  }, [key]);
  const stop = useCallback(() => {
    if (delay.current !== null) clearTimeout(delay.current);
    if (interval.current !== null) clearInterval(interval.current);
    delay.current = null;
    interval.current = null;
  }, []);
  const start = useCallback(() => {
    stop();
    write();
    if (!repeatable.has(key)) return;
    delay.current = setTimeout(() => {
      delay.current = null;
      interval.current = setInterval(() => { if (!pending.current) write(); }, KEY_REPEAT_INTERVAL_MS);
    }, KEY_REPEAT_DELAY_MS);
  }, [key, stop, write]);

  useEffect(() => {
    const subscription = AppState.addEventListener('change', state => { if (state !== 'active') stop(); });
    return () => { subscription.remove(); stop(); };
  }, [stop]);
  return { start, stop, tap: write };
}
