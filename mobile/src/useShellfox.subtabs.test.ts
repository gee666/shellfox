// @vitest-environment jsdom
import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { NetworkPeer, NetworkStatus } from './network';
import type { Preferences } from './preferences';
import { snapshotSchema } from './shared/schemas';
import { flush, ids, session } from './client/test-fixtures';
import { TestNative } from './rust-client/test-native';

// The real Rust client adapter over an inert native module.
const mocks = vi.hoisted(() => ({
  appState: { currentState: 'active', addEventListener: vi.fn() },
  native: undefined as TestNative | undefined,
}));
vi.mock('react-native', () => ({ AppState: mocks.appState }));
vi.mock('./network', () => ({
  nativeNetwork: { start: async () => '', stop: async () => undefined, login: async () => '', logout: async () => undefined, resume: async () => undefined },
  networkStatus: async (): Promise<NetworkStatus> => ({ status: 'online', loginUrl: null, error: null }),
  discoverHosts: async () => ({ peers: [host], discovering: false }),
}));
vi.mock('./rust-client/create-client', async () => {
  const { RustHostClient } = await import('./rust-client/rust-host-client');
  return { createNativeClient: (peerId: string, options: import('./client/host-client').RemoteClientOptions) =>
    new RustHostClient(peerId, mocks.native!, options) };
});
vi.mock('./preferences', () => ({
  defaultPreferences: { hostname: 'shellfox-mobile', remembered: [], fontSize: 14 },
  loadPreferences: async (): Promise<Preferences> => ({ hostname: 'shellfox-mobile', remembered: [host.id], fontSize: 14 }),
  savePreferences: async () => undefined,
}));
const { useShellfox } = await import('./useShellfox');

const host: NetworkPeer = { id: 'host-1', hostname: 'workstation', online: true, addresses: ['100.64.0.2'] };
const child = '20000000-0000-4000-8000-000000000002';
const tab = (id: string, title: string) => ({
  id, sessionId: ids.session, title, cwd: '/work', ordinal: 0, createdAt: session.createdAt,
  lifecycle: 'open', status: 'waiting', agents: 0, monitoringReason: null, error: null,
});
const snapshot = snapshotSchema.parse({
  revision: 1,
  sessions: [{ ...session, tabs: [tab(ids.tab, 'parent'), tab(child, 'child')] }],
  settings: { version: 1, pythonPath: null, accentColor: '#abcdef', backgroundColor: '#111016', adapterId: 'embedded-pty', shellId: 'bash', shellExecutable: null, processRules: [], historyPageSize: 10, sessionSettleHours: 24, sessionDeleteHours: 720 },
  probe: { platform: 'linux', arch: 'x64', adapterId: 'embedded-pty', available: true, terminalVersion: null, shells: [], reasons: [], capabilities: { createWindow: false, addTab: true, focusWindow: false, activateTab: false, splitPane: false, attachExisting: false, closeTerminal: true, commandExitStatus: false, processTracking: false, explorerContextMenu: false } },
  explorer: { supported: false, installed: false, folderItemInstalled: false, backgroundInstalled: false, reason: null },
  cli: { supported: false, installed: false, command: 'shellfox', reason: null },
});
const links = { ok: true, value: { tabs: [{ tabId: child, parentId: ids.tab }] } };
const refused = { ok: false, error: { code: 'VALIDATION', message: 'Invalid or bounded remote request.', retryable: false } };
const unsupported = { ok: false, error: { code: 'UNSUPPORTED', message: 'Subtab links are unavailable.', retryable: false } };
const busy = { ok: false, error: { code: 'VALIDATION', message: 'The host is busy. Try again in a moment.', retryable: true } };
let parents: unknown = links;
async function settle(ms = 200) { await act(async () => { await vi.advanceTimersByTimeAsync(ms); await flush(); }); }
const methods = () => mocks.native!.operation.mock.calls.map(([, json]) => (JSON.parse(json) as { method: string }).method);

beforeEach(() => {
  vi.useFakeTimers();
  mocks.appState.addEventListener.mockImplementation(() => ({ remove: () => undefined }));
  parents = links;
  const native = new TestNative();
  native.result = method => method === 'getSnapshot' ? { ok: true, value: snapshot } : method === 'getTabParents' ? parents : { ok: true, value: {} };
  mocks.native = native;
});
afterEach(() => { cleanup(); vi.useRealTimers(); });

it('reads subtab links beside every snapshot and shows both together', async () => {
  const native = mocks.native!;
  const operate = native.operation.getMockImplementation()!;
  let held: string | undefined;
  native.operation.mockImplementation(async (handle, json) => {
    if (held || (JSON.parse(json) as { method: string }).method !== 'getTabParents') return operate(handle, json);
    held = '9000';
    return held;
  });
  const { result } = renderHook(useShellfox); await settle();
  expect(methods()).toEqual(expect.arrayContaining(['getSnapshot', 'getTabParents']));
  expect(result.current.machines[0].snapshot).toBeNull();
  await act(async () => { native.event(held!, links); await flush(); }); await settle();
  expect(result.current.machines[0].snapshot?.sessions[0].tabs).toHaveLength(2);
  expect(result.current.machines[0].tabParents).toEqual({ [child]: ids.tab });
  const reads = methods().length;
  await act(async () => { await result.current.refresh(result.current.machines[0].client); });
  expect(methods().slice(reads).sort()).toEqual(['getSnapshot', 'getTabParents']);
});

it.each([['refuses the method', refused], ['reports it unsupported', unsupported]])('treats a host that %s as predating subtabs, silently', async (_name, reply) => {
  parents = reply;
  const { result } = renderHook(useShellfox); await settle();
  expect(result.current.machines[0].snapshot?.sessions[0].tabs).toHaveLength(2);
  expect(result.current.machines[0].tabParents).toBeNull();
  expect(result.current.error).toBeNull();
});

it('keeps known links through a passing failure, but not into a new connection', async () => {
  const { result } = renderHook(useShellfox); await settle();
  const client = result.current.machines[0].client;
  expect(result.current.machines[0].tabParents).toEqual({ [child]: ids.tab });
  parents = busy;
  await act(async () => { await result.current.refresh(client); });
  expect(result.current.machines[0].tabParents).toEqual({ [child]: ids.tab });
  expect(result.current.error).toBeNull();
  await act(async () => { client.reconnect(); await flush(); }); await settle();
  expect(result.current.machines[0].state.status).toBe('connected');
  expect(result.current.machines[0].tabParents).toBeNull();
  parents = refused;
  await act(async () => { await result.current.refresh(client); });
  expect(result.current.machines[0].tabParents).toBeNull();
});
