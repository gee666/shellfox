import { Urgency } from './admission';

interface SharedRead { result: Promise<unknown>; abort: AbortController; urgency: Urgency; users: number }
export interface ReadCaller { background: boolean; signal?: AbortSignal }

/** Identical reads in flight share one host request. */
export class SharedReads {
  private readonly inflight = new Map<string, SharedRead>();

  /**
   * Resolves with `cancelled` once this caller's signal aborts. The shared
   * request is cancelled only when no caller is left. A user caller raises the
   * shared request's urgency, so a waiting background read moves ahead.
   */
  run(key: string, caller: ReadCaller, start: (signal: AbortSignal, urgency: Urgency) => Promise<unknown>, cancelled: unknown): Promise<unknown> {
    const { signal } = caller;
    if (signal?.aborted) return Promise.resolve(cancelled);
    let shared = this.inflight.get(key);
    if (!shared) {
      const abort = new AbortController(), urgency = new Urgency();
      const created: SharedRead = { result: start(abort.signal, urgency), abort, urgency, users: 0 };
      this.inflight.set(key, created);
      void created.result.finally(() => { if (this.inflight.get(key) === created) this.inflight.delete(key); }).catch(() => undefined);
      shared = created;
    }
    const entry = shared;
    entry.users++;
    if (!caller.background) entry.urgency.raise();
    if (!signal) return entry.result;
    return new Promise((resolve, reject) => {
      const leave = () => {
        if (--entry.users === 0) {
          if (this.inflight.get(key) === entry) this.inflight.delete(key);
          entry.abort.abort();
        }
        resolve(cancelled);
      };
      signal.addEventListener('abort', leave, { once: true });
      entry.result.then(resolve, reject).finally(() => signal.removeEventListener('abort', leave));
    });
  }
}

interface Latest<P, R> { scope: string | null; next: P | null; promise?: Promise<R> }

/**
 * One request at a time per scope. A newer payload replaces one still waiting,
 * and every caller gets the result of the request that covers its call.
 */
export class LatestOnly<P, R> {
  private current?: Latest<P, R>;

  run(scope: string | null, payload: P, send: (payload: P) => Promise<R>): Promise<R> {
    const current = this.current;
    if (current?.scope === scope && current.promise) { current.next = payload; return current.promise; }
    const task: Latest<P, R> = { scope, next: null };
    this.current = task;
    const promise = (async () => {
      try {
        let result = await send(payload);
        for (let next = task.next; next !== null; next = task.next) { task.next = null; result = await send(next); }
        return result;
      } finally { if (this.current === task) this.current = undefined; }
    })();
    task.promise = promise;
    return promise;
  }
}
