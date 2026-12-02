/** User actions go ahead of background refreshes; each priority is FIFO. */
export type OperationPriority = 'user' | 'background';
export interface AdmissionOptions {
  priority?: OperationPriority;
  /** Withdraws the work while it waits. */
  signal?: AbortSignal;
  /** Maximum wait for a slot, not for the operation itself. */
  waitMs?: number;
  /** Background work moves ahead once a user action comes to depend on it. */
  urgency?: Urgency;
}

/** Raised when a user action joins background work, such as a shared read. */
export class Urgency {
  private listeners = new Set<() => void>();
  private value = false;
  get raised(): boolean { return this.value; }
  raise(): void {
    if (this.value) return;
    this.value = true;
    const listeners = [...this.listeners]; this.listeners.clear();
    for (const listener of listeners) listener();
  }
  subscribe(listener: () => void): () => void {
    this.listeners.add(listener); return () => { this.listeners.delete(listener); };
  }
}

export class AdmissionTimeoutError extends Error {
  constructor() { super('The host is busy. Try again in a moment.'); }
}
export class AdmissionAbortError extends Error {
  constructor() { super('Remote operation cancelled.'); this.name = 'AbortError'; }
}

interface Waiter { ticket: number; admit(): void; fail(error: Error): void }
const defaultWaitMs = 20000;
// Native can refuse while it still holds the result space of work JS has
// already settled. Retry soon even when nothing else releases a slot.
const refusedPauseMs = 50;

/**
 * Bounded admission in front of the native client. Work beyond the limit, or
 * refused by native, waits for a slot instead of failing.
 */
export class Admission {
  private readonly queues: Record<OperationPriority, Waiter[]> = { user: [], background: [] };
  private held = 0;
  private paused?: ReturnType<typeof setTimeout>;
  private closed?: Error;
  private tickets = 0;

  constructor(private readonly limit: number) {}

  /** A place in line. Work native refused retries with its original ticket, so the order holds. */
  ticket(): number { return ++this.tickets; }

  /** Resolves with a deadline-bound slot. Call release() exactly once afterwards. */
  acquire(options: AdmissionOptions = {}, deadline = Date.now() + (options.waitMs ?? defaultWaitMs), ticket = this.ticket()): Promise<void> {
    if (this.closed) return Promise.reject(this.closed);
    if (options.signal?.aborted) return Promise.reject(new AdmissionAbortError());
    let queue = this.queues[options.urgency?.raised ? 'user' : options.priority ?? 'user'];
    return new Promise<void>((resolve, reject) => {
      const remove = () => {
        const index = queue.indexOf(waiter);
        if (index >= 0) queue.splice(index, 1);
      };
      const promote = () => {
        remove(); queue = this.queues.user; this.enqueue(queue, waiter); this.pump();
      };
      const unsubscribe = queue === this.queues.background ? options.urgency?.subscribe(promote) : undefined;
      const finish = () => {
        clearTimeout(timer); unsubscribe?.();
        options.signal?.removeEventListener('abort', abort);
        remove();
      };
      const waiter: Waiter = {
        ticket,
        admit: () => { finish(); this.held++; resolve(); },
        fail: error => { finish(); reject(error); },
      };
      const abort = () => waiter.fail(new AdmissionAbortError());
      const timer = setTimeout(() => waiter.fail(new AdmissionTimeoutError()), Math.max(0, deadline - Date.now()));
      options.signal?.addEventListener('abort', abort, { once: true });
      this.enqueue(queue, waiter);
      this.pump();
    });
  }

  private enqueue(queue: Waiter[], waiter: Waiter): void {
    const after = queue.findIndex(other => other.ticket > waiter.ticket);
    queue.splice(after < 0 ? queue.length : after, 0, waiter);
  }

  /** Frees a slot. `refused` means native rejected the start: pause briefly before admitting more. */
  release(refused = false): void {
    this.held = Math.max(0, this.held - 1);
    if (refused) {
      clearTimeout(this.paused);
      this.paused = setTimeout(() => { this.paused = undefined; this.pump(); }, refusedPauseMs);
      return;
    }
    clearTimeout(this.paused); this.paused = undefined;
    this.pump();
  }

  close(error: Error): void {
    this.closed = error;
    clearTimeout(this.paused); this.paused = undefined;
    for (const waiter of [...this.queues.user, ...this.queues.background]) waiter.fail(error);
  }

  private pump(): void {
    while (!this.closed && !this.paused && this.held < this.limit) {
      const next = this.queues.user[0] ?? this.queues.background[0];
      if (!next) return;
      next.admit();
    }
  }
}
