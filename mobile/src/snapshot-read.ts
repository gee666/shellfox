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
