interface SharedRead { result: Promise<unknown>; abort: AbortController; users: number }

/** Identical reads in flight share one host request. */
export class SharedReads {
  private readonly inflight = new Map<string, SharedRead>();

  /**
   * Resolves with `cancelled` once this caller's signal aborts. The shared
   * request is cancelled only when no caller is left.
   */
  run(key: string, signal: AbortSignal | undefined, start: (signal: AbortSignal) => Promise<unknown>, cancelled: unknown): Promise<unknown> {
    if (signal?.aborted) return Promise.resolve(cancelled);
    let shared = this.inflight.get(key);
    if (!shared) {
      const abort = new AbortController();
      const created: SharedRead = { result: start(abort.signal), abort, users: 0 };
      this.inflight.set(key, created);
      void created.result.finally(() => { if (this.inflight.get(key) === created) this.inflight.delete(key); }).catch(() => undefined);
      shared = created;
    }
    const entry = shared;
    entry.users++;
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
