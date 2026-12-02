import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { RustHostClient } from './rust-host-client';
import { ids } from '../client/test-fixtures';
import { TestNative } from './test-native';
import { z } from 'zod';

const clients: RustHostClient[] = [];
const tick = (ms = 120) => vi.advanceTimersByTimeAsync(ms);
beforeEach(() => vi.useFakeTimers());
afterEach(async () => {
  for (const client of clients.splice(0)) client.stop();
  await tick(300); vi.useRealTimers();
});

/** A native client that refuses starts past `capacity`, as a full result budget does. */
async function busyHost(capacity = 2) {
  const native = new TestNative();
  const held: { id: string; method: string; payload: unknown }[] = [];
  let next = 1000;
  native.operation.mockImplementation(async (_handle: string, json: string) => {
    if (held.length >= capacity) throw Object.assign(new Error('Native client operation failed.'), { code: 'RUST_BUSY' });
    const input = z.object({ method: z.string(), payload: z.unknown() }).parse(JSON.parse(json));
    const id = String(next++);
    held.push({ id, ...input });
    return id;
  });
  const finish = (result: unknown = { ok: true, value: { cwd: '/home/work' } }) => {
    const work = held.shift();
    if (work) native.event(work.id, result);
    return work;
  };
  const client = new RustHostClient('node_123', native, { createClientId: () => ids.client });
  clients.push(client);
  client.connect(); await tick();
  return { native, client, held, finish };
}
const directories = (count: number) => Array.from({ length: count }, (_, i) => `/work/${i}`);

describe('Rust host client admission', () => {
  it('completes a burst beyond the native capacity in order instead of failing', async () => {
    const { client, held, finish } = await busyHost();
    const results = directories(12).map(path => client.request('resolveDirectory', { path }));
    await tick();
    expect(held.map(work => work.payload)).toEqual([{ path: '/work/0' }, { path: '/work/1' }]);
    const sent: unknown[] = [];
    for (let i = 0; i < 12; i++) { sent.push(finish()?.payload); await tick(60); }
    expect(sent).toEqual(directories(12).map(path => ({ path })));
    for (const result of await Promise.all(results)) expect(result).toEqual({ ok: true, value: { cwd: '/home/work' } });
  });

  it('sends user actions ahead of waiting background refreshes', async () => {
    const { client, held, finish } = await busyHost(1);
    void client.request('resolveDirectory', { path: '/first' });
    await tick();
    void client.request('getSnapshot', {}, { background: true });
    void client.request('resolveDirectory', { path: '/user' });
    await tick();
    finish(); await tick(60);
    expect(held.map(work => work.method)).toEqual(['resolveDirectory']);
    expect(held[0]?.payload).toEqual({ path: '/user' });
  });

  it('moves a waiting background read ahead once a user action joins it', async () => {
    const { client, held, finish } = await busyHost(1);
    void client.request('resolveDirectory', { path: '/first' });
    await tick();
    void client.getHomeDirectory({ background: true });
    void client.request('resolveDirectory', { path: '/user' });
    void client.getHomeDirectory();
    await tick();
    finish(); await tick(60);
    expect(held.map(work => work.method)).toEqual(['getHomeDirectory']);
    finish(); await tick(60);
    expect(held[0]?.payload).toEqual({ path: '/user' });
  });

  it('shares one host request between identical reads in flight', async () => {
    const { client, native, held, finish } = await busyHost();
    const reads = [client.getHomeDirectory(), client.getHomeDirectory(), client.getHomeDirectory()];
    await tick();
    expect(held).toHaveLength(1);
    finish(); await tick();
    for (const read of await Promise.all(reads)) expect(read).toEqual({ ok: true, value: { cwd: '/home/work' } });
    void client.getHomeDirectory(); await tick();
    expect(native.operation).toHaveBeenCalledTimes(2);
  });

  it('sends only the latest waiting visible-session interest, in order', async () => {
    const { client, held, finish } = await busyHost();
    const configured = { ok: true, value: { configured: true } };
    const first = client.setVisibleSessions({ sessionIds: [ids.session] });
    await tick();
    const replaced = client.setVisibleSessions({ sessionIds: [] });
    const latest = client.setVisibleSessions({ sessionIds: [ids.session] });
    await tick();
    expect(held.map(work => work.payload)).toEqual([{ sessionIds: [ids.session] }]);
    finish(configured); await tick();
    expect(held.map(work => work.payload)).toEqual([{ sessionIds: [ids.session] }]);
    finish(configured); await tick();
    expect(await Promise.all([first, replaced, latest])).toEqual([configured, configured, configured]);
  });

  it('cancels a read once its only caller unmounts, without warning', async () => {
    const { client, native, held } = await busyHost();
    const abort = new AbortController();
    const read = client.getUploadDeleteHours({ background: true, signal: abort.signal });
    await tick();
    const [sent] = held;
    abort.abort(); await tick();
    expect(native.cancel).toHaveBeenCalledWith('1', sent?.id);
    expect(await read).toMatchObject({ ok: false, error: { retryable: true } });
  });

  it('withdraws queued work on abort before it reaches the host', async () => {
    const { client, native, held } = await busyHost(0);
    const abort = new AbortController();
    const read = client.getUploadDeleteHours({ background: true, signal: abort.signal });
    await tick();
    abort.abort(); await tick(200);
    expect(held).toHaveLength(0);
    expect(await read).toMatchObject({ ok: false, error: { retryable: true } });
    expect(native.cancel).not.toHaveBeenCalled();
  });

  it('fails a user action with an actionable message only after it waited its bound', async () => {
    const { client } = await busyHost(0);
    const action = client.request('renameSession', { sessionId: ids.session, title: 'work' });
    await tick(19000);
    let settled = false; void action.then(() => { settled = true; });
    await tick(0); expect(settled).toBe(false);
    await tick(1200);
    expect(await action).toEqual({ ok: false, error: { code: 'VALIDATION', message: 'The host is busy. Try again in a moment.', retryable: true } });
  });
});
