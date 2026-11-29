// @vitest-environment jsdom
import React, { type ReactNode } from 'react';
import '@testing-library/jest-dom/vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ShellfoxModel } from './useShellfox';
import { defaultPreferences } from './preferences';

const native = vi.hoisted(() => ({ openURL: vi.fn(), appState: { currentState: 'active' as string | null }, platform: { OS: 'ios' }, updates: { check: vi.fn(), install: vi.fn(), progress: vi.fn() } }));
vi.mock('react-native', () => ({
  Alert: { alert: vi.fn() }, AppState: native.appState, Linking: { openURL: native.openURL }, Platform: native.platform,
  ScrollView: ({ children }: { children?: ReactNode }) => <div>{children}</div>,
  Text: ({ children }: { children?: ReactNode }) => <span>{children}</span>,
  View: ({ children }: { children?: ReactNode }) => <div>{children}</div>,
}));
vi.mock('./ui', () => ({
  useUi: () => ({ colors: {}, styles: {} }),
  Button: ({ title, disabled, onPress }: { title: string; disabled?: boolean; onPress: () => void }) => <button disabled={disabled} onClick={onPress}>{title}</button>,
  Card: ({ children }: { children?: ReactNode }) => <div>{children}</div>,
  Note: ({ children }: { children?: ReactNode }) => <span>{children}</span>,
  Field: () => null,
}));
vi.mock('./updates/native', () => ({ updates: native.updates }));
vi.mock('./preferences', () => ({ defaultPreferences: { hostname: 'shellfox-mobile', remembered: [], fontSize: 14, autoUpdate: true, accentColor: '#ec4899', backgroundColor: '#111016' } }));
vi.mock('./ColorSwatches', () => ({ ColorSwatches: () => null }));
const { SettingsScreen } = await import('./SettingsScreen');
const valid = 'https://login.tailscale.com/a/test-only';
function setup(loginUrl: string | null = valid, returnedUrl: string | null = valid, click = true) {
  const model: ShellfoxModel = {
    ready: true, preferencesLoaded: true, loading: false, preferences: defaultPreferences,
    network: { status: 'login-required', loginUrl, error: null }, peers: [], machines: [], error: null,
    setError: vi.fn(), report: vi.fn(), updatePreferences: vi.fn(async () => {}), connect: vi.fn(), disconnect: vi.fn(),
    login: vi.fn(async () => ({ status: 'login-required', loginUrl: returnedUrl, error: null })), logout: vi.fn(),
    renameDevice: vi.fn(), refresh: vi.fn(), retryStart: vi.fn(),
  };
  const view = render(<SettingsScreen model={model} prompt={vi.fn()} />);
  const rerender = () => view.rerender(<SettingsScreen model={model} prompt={vi.fn()} />);
  if (click) fireEvent.click(screen.getByRole('button', { name: /sign in.*browser/i }));
  return { ...model, rerender, unmount: view.unmount, source: model };
}
beforeEach(() => { vi.resetAllMocks(); native.openURL.mockResolvedValue(undefined); native.appState.currentState = 'active'; native.platform.OS = 'ios'; native.updates.check.mockResolvedValue({ version: '0.9.8' }); native.updates.install.mockResolvedValue(true); native.updates.progress.mockResolvedValue(null); });
afterEach(() => { cleanup(); vi.useRealTimers(); });
it.each(['android', 'ios'])('does not offer a modifier release delay setting on %s', os => {
  native.platform.OS = os;
  const model = setup(null, null, false);
  expect(screen.queryByRole('slider')).not.toBeInTheDocument();
  expect(screen.queryByText(/modifier release delay/i)).not.toBeInTheDocument();
  expect(model.updatePreferences).not.toHaveBeenCalled();
});

describe('explicit browser sign-in', () => {
  it('retains manual Android check and install buttons while automatic updates are off', async () => {
    native.platform.OS = 'android';
    const model = setup(null, null, false);
    model.source.preferences = { ...model.source.preferences, autoUpdate: false }; model.rerender();
    expect(screen.getByRole('button', { name: 'Automatic updates: Off' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Check for updates' }));
    await waitFor(() => expect(screen.getByText('Version 0.9.8 is available.')).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Download and install' }));
    await waitFor(() => expect(screen.getByText('Confirm the update in the Android installer.')).toBeInTheDocument());
    expect(native.updates.install).toHaveBeenCalledTimes(1);
    expect(screen.getByText(/Android requires your permission and installer confirmation/)).toBeInTheDocument();
  });
  it('shows manual download progress and a specific failure', async () => {
    native.platform.OS = 'android';
    const model = setup(null, null, false);
    fireEvent.click(screen.getByRole('button', { name: 'Check for updates' }));
    await waitFor(() => expect(screen.getByText('Version 0.9.8 is available.')).toBeInTheDocument());
    let fail!: (cause: unknown) => void;
    native.updates.install.mockImplementation(() => new Promise((_resolve, reject) => { fail = reject; }));
    native.updates.progress.mockResolvedValue({ received: 30, size: 100 });
    fireEvent.click(screen.getByRole('button', { name: 'Download and install' }));
    await waitFor(() => expect(screen.getByText('Downloading APK... 30%')).toBeInTheDocument());
    const failure = Object.assign(new Error('native'), { code: 'INSTALLER_UNAVAILABLE' });
    fail(failure);
    await waitFor(() => expect(screen.getByText('No Android package installer is available on this device.')).toBeInTheDocument());
    expect(model.report).toHaveBeenCalledWith(failure);
  });
  it('shows the iOS update restriction and saves the default-on toggle without offering APK installation', async () => {
    const model = setup(null, null, false);
    fireEvent.click(screen.getByRole('button', { name: 'Automatic updates: On' }));
    await waitFor(() => expect(model.updatePreferences).toHaveBeenCalledWith({ autoUpdate: false }));
    expect(screen.getByText(/iOS manages updates through your distribution channel/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Download and install' })).not.toBeInTheDocument();
  });
  it('shows degraded network health after startup without asking for login again', () => {
    const model = setup(null, null, false);
    model.source.network = { status: 'online', loginUrl: null, error: 'Relay connectivity is degraded.' };
    model.rerender();
    expect(screen.getByText('Relay connectivity is degraded.')).toBeInTheDocument();
    expect(native.openURL).not.toHaveBeenCalled(); expect(model.login).not.toHaveBeenCalled();
  });
  it.each(['active', 'inactive', 'background', null])('opens the validated URL even when AppState is %s', async state => {
    native.appState.currentState = state;
    const model = setup();
    await waitFor(() => expect(native.openURL).toHaveBeenCalledWith(valid));
    expect(model.login).not.toHaveBeenCalled();
    expect(model.report).not.toHaveBeenCalled();
  });
  it('does not launch a URL merely because settings opens', () => {
    setup(valid, valid, false);
    expect(native.openURL).not.toHaveBeenCalled();
  });
  it('times out a pending URL request and re-enables sign-in', async () => {
    vi.useFakeTimers();
    const model = setup(null, null);
    await act(async () => { await Promise.resolve(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(30000); });
    expect(model.report).toHaveBeenCalledWith(expect.objectContaining({ message: 'Sign-in timed out. Try again.' }));
    expect(screen.getByRole('button', { name: 'Sign in with browser' })).not.toBeDisabled();
    expect(native.openURL).not.toHaveBeenCalled();
  });
  it('waits for native login and opens its returned URL', async () => {
    const model = setup(null);
    await waitFor(() => expect(native.openURL).toHaveBeenCalledWith(valid));
    expect(model.login).toHaveBeenCalledOnce();
  });
  it('waits for a later polled URL and opens once, not on startup or subsequent polls', async () => {
    const model = setup(null, null);
    await waitFor(() => expect(model.login).toHaveBeenCalledOnce());
    expect(screen.getByRole('button', { name: 'Opening browser...' })).toBeDisabled();
    expect(native.openURL).not.toHaveBeenCalled();
    model.source.network = { ...model.source.network, loginUrl: valid };
    model.rerender();
    await waitFor(() => expect(native.openURL).toHaveBeenCalledOnce());
    model.rerender();
    expect(native.openURL).toHaveBeenCalledOnce();
  });
  it('does not open a late URL after leaving settings', async () => {
    const model = setup(null, null);
    await waitFor(() => expect(model.login).toHaveBeenCalledOnce());
    model.unmount();
    model.source.network = { ...model.source.network, loginUrl: valid };
    expect(native.openURL).not.toHaveBeenCalled();
  });
  it('reports a native error while waiting for a URL and re-enables sign-in', async () => {
    const model = setup(null, null);
    await waitFor(() => expect(model.login).toHaveBeenCalledOnce());
    model.source.network = { ...model.source.network, error: 'Login failed' };
    model.rerender();
    await waitFor(() => expect(model.report).toHaveBeenCalledWith(expect.objectContaining({ message: 'Login failed' })));
    expect(native.openURL).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Sign in with browser' })).not.toBeDisabled();
  });
  it.each(['http://login.tailscale.com/a/test', 'https://evil.test/a/test', 'https://user:pass@login.tailscale.com/a/test'])('rejects an unsafe sign-in URL %s', async url => {
    const model = setup(url);
    await waitFor(() => expect(model.report).toHaveBeenCalled());
    expect(native.openURL).not.toHaveBeenCalled();
  });
  it('reports launch failure instead of silently ignoring the tap', async () => {
    native.openURL.mockRejectedValue(new Error('No browser available'));
    const model = setup();
    await waitFor(() => expect(model.report).toHaveBeenCalledWith(expect.objectContaining({ message: 'No browser available' })));
  });
});
