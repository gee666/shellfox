import type { HostClient } from './client/host-client';
import { isHostBusy } from './client/protocol';

/** Pauses before re-reading a snapshot the host never answered. */
const unansweredRetryMs = [1000, 2000, 4000, 8000, 16000];
const sleep = (ms: number) => new Promise<void>(resolve => setTimeout(resolve, ms));

/**
 * Reads the host snapshot while `isCurrent` holds. A read the host rejected
 * waits for the next host change or a pull to refresh. One the host never
 * answered tries again: once after a busy queue, and with backoff after a
 * network failure. A failed read keeps the connection, so without this a
 * reconnected view could stay without sessions until the host next changes.
 */
export async function fetchSnapshot(client: HostClient, isCurrent: () => boolean) {
  const read = () => client.request('getSnapshot', {}, { background: true });
  let result = await read();
  if (!result.ok && isHostBusy(result.error) && isCurrent()) {
    await sleep(2000);
    if (isCurrent()) result = await read();
  }
  for (const delay of unansweredRetryMs) {
    if (result.ok || result.error.code !== 'NATIVE_UNAVAILABLE' || !isCurrent()) break;
    await sleep(delay);
    if (!isCurrent()) break;
    result = await read();
  }
  return result;
}

/** Subtab links by tab ID: each listed tab hangs from its parent. */
export type TabParents = Readonly<Record<string, string>>;
/**
 * `unsupported`: the host predates subtabs, so every tab is top-level and no
 * subtab control may show. `failed`: a passing failure, keep what was known.
 */
export type TabParentsRead = { kind: 'links'; parents: TabParents } | { kind: 'unsupported' } | { kind: 'failed' };

/** Reads the subtab links that go with a snapshot read. Never warns. */
async function fetchTabParents(client: HostClient): Promise<TabParentsRead> {
  const result = await client.request('getTabParents', {}, { background: true });
  if (result.ok) return { kind: 'links', parents: Object.fromEntries(result.value.tabs.map(link => [link.tabId, link.parentId])) };
  const { code, retryable } = result.error;
  // An older host refuses the unknown method as an invalid request.
  return code === 'UNSUPPORTED' || code === 'VALIDATION' && !retryable ? { kind: 'unsupported' } : { kind: 'failed' };
}

/** The links to show with a newly read snapshot of connection `connectionId`. */
export function nextTabParents(read: TabParentsRead, known: { tabParents: TabParents | null; snapshotConnectionId: string | null }, connectionId: string | null): TabParents | null {
  if (read.kind === 'links') return read.parents;
  return read.kind === 'failed' && known.snapshotConnectionId === connectionId ? known.tabParents : null;
}

/**
 * A snapshot and then its subtab links. Reading the links second means a tab
 * added between the two reads is never shown without its parent.
 */
export async function fetchSnapshotWithLinks(client: HostClient, isCurrent: () => boolean) {
  const result = await fetchSnapshot(client, isCurrent);
  const links: TabParentsRead = result.ok && isCurrent() ? await fetchTabParents(client) : { kind: 'failed' };
  return { result, links };
}
