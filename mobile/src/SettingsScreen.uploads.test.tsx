// @vitest-environment jsdom
import React, { type ReactNode } from 'react';
import '@testing-library/jest-dom/vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { failure, success } from '../../src/shared/contracts';
import { snapshot } from '../../src/renderer/test-fixtures';
import { SettingsScreen } from './SettingsScreen';
import { RemoteClient } from './client/client';
import { ids, TestTransport } from './client/test-fixtures';
import { defaultPreferences } from './preferences';
import type { MachineView, ShellfoxModel } from './useShellfox';

const native = vi.hoisted(() => ({ platform: { OS: 'ios' } }));
vi.mock('@react-native-async-storage/async-storage', () => ({ default: {} }));
vi.mock('react-native', () => ({
  Alert: { alert: vi.fn() }, Platform: native.platform,
  ScrollView: ({ children }: { children?: ReactNode }) => <div>{children}</div>,
  Text: ({ children }: { children?: ReactNode }) => <span>{children}</span>,
  View: ({ children }: { children?: ReactNode }) => <div>{children}</div>,
  Pressable: ({ children }: { children?: ReactNode }) => <div>{children}</div>,
  Modal: ({ children }: { children?: ReactNode }) => <div role="dialog">{children}</div>,
}));
vi.mock('./ui', () => ({
  useUi: () => ({ colors: {}, styles: {} }),
  Button: ({ title, disabled, onPress }: { title: string; disabled?: boolean; onPress: () => void }) => <button disabled={disabled} onClick={onPress}>{title}</button>,
  Card: ({ children }: { children?: ReactNode }) => <div>{children}</div>,
  Note: ({ children }: { children?: ReactNode }) => <span>{children}</span>,
  Field: () => null,
}));
vi.mock('./browser-login', () => ({ useBrowserLogin: () => ({ pending: false, start: vi.fn() }) }));
vi.mock('./updates/native', () => ({ updates: {} }));
vi.mock('./ColorSwatches', () => ({ ColorSwatches: () => null }));
vi.mock('./ConnectionStatus', () => ({ ConnectionStatus: () => null }));
vi.mock('./StatusIndicator', () => ({ StatusIndicator: () => null }));
afterEach(cleanup);

function machine(id: string): MachineView {
  const client = new RemoteClient(id, new TestTransport(), { createClientId: () => ids.client });
  return {
    peer: { id, hostname: id, online: true, addresses: [] }, client,
    state: { peerId: id, status: 'connected', lastError: null, connectionId: `${id}:1` },
    snapshot: snapshot([]), snapshotConnectionId: `${id}:1`, busyTabIds: {},
  };
}
function setup(machines: MachineView[]) {
  const model: ShellfoxModel = {
    ready: true, preferencesLoaded: true, loading: false,
    preferences: { ...defaultPreferences, remembered: machines.map(host => host.peer.id) },
    network: { status: 'online', loginUrl: null, error: null },
    peers: machines.map(host => host.peer), machines, error: null,
    setError: vi.fn(), report: vi.fn(), updatePreferences: vi.fn(), connect: vi.fn(), disconnect: vi.fn(),
    login: vi.fn(), logout: vi.fn(), renameDevice: vi.fn(), refresh: vi.fn(async () => {}), retryStart: vi.fn(),
  };
  render(<SettingsScreen model={model} prompt={vi.fn()} />);
  return model;
}

describe.each(['android', 'ios'])('host upload retention on %s', os => {
  it('shows each host value and saves a choice to that host only', async () => {
    native.platform.OS = os;
    const first = machine('linux');
    const second = machine('windows');
    vi.spyOn(first.client, 'getUploadDeleteHours').mockResolvedValue(success({ hours: 24 }));
    vi.spyOn(second.client, 'getUploadDeleteHours').mockResolvedValue(success({ hours: 0 }));
    const saveFirst = vi.spyOn(first.client, 'setUploadDeleteHours');
    const saveSecond = vi.spyOn(second.client, 'setUploadDeleteHours').mockResolvedValue(success({ hours: 168 }));
    setup([first, second]);
    expect(await screen.findByRole('button', { name: 'Delete terminal uploads after: 1 day' })).toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: 'Delete terminal uploads after: Never' }));
    expect(screen.queryByRole('button', { name: 'Never' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '7 days' }));
    expect(await screen.findByRole('button', { name: 'Delete terminal uploads after: 7 days' })).toBeInTheDocument();
    expect(saveSecond).toHaveBeenCalledExactlyOnceWith({ hours: 168 });
    expect(saveFirst).not.toHaveBeenCalled();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('hides the control on a host that predates it and reports a failed save', async () => {
    native.platform.OS = os;
    const old = machine('old-host');
    const current = machine('new-host');
    vi.spyOn(old.client, 'getUploadDeleteHours').mockResolvedValue(failure('VALIDATION', 'Remote request could not be completed.'));
    vi.spyOn(current.client, 'getUploadDeleteHours').mockResolvedValue(success({ hours: 24 }));
    vi.spyOn(current.client, 'setUploadDeleteHours').mockResolvedValue(failure('STORAGE_FAILED', 'Host metadata operation failed.'));
    const model = setup([old, current]);
    fireEvent.click(await screen.findByRole('button', { name: 'Delete terminal uploads after: 1 day' }));
    expect(screen.getAllByRole('button', { name: /^Delete terminal uploads after/ })).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: '1 hour' }));
    await waitFor(() => expect(model.report).toHaveBeenCalledOnce());
    expect(screen.getByRole('button', { name: 'Delete terminal uploads after: 1 day' })).toBeInTheDocument();
  });

  it('reads once a host connects, in the background, and abandons the read on unmount', async () => {
    native.platform.OS = os;
    const host = machine('late-host');
    const read = vi.spyOn(host.client, 'getUploadDeleteHours').mockResolvedValue(success({ hours: 24 }));
    const offline = { ...host, state: { ...host.state, status: 'reconnecting' as const, connectionId: null } };
    setup([offline]);
    expect(read).not.toHaveBeenCalled();
    cleanup();
    setup([host]);
    expect(await screen.findByRole('button', { name: 'Delete terminal uploads after: 1 day' })).toBeInTheDocument();
    expect(read).toHaveBeenCalledExactlyOnceWith({ background: true, signal: expect.any(AbortSignal) });
    const signal = read.mock.calls[0]?.[0]?.signal;
    cleanup();
    expect(signal?.aborted).toBe(true);
  });
});
