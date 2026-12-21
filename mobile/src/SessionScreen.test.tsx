// @vitest-environment jsdom
import React, { type ReactNode } from 'react';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import '@testing-library/jest-dom/vitest';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { failure, success, type SessionDto } from './shared/contracts';
import { profiles, session, snapshot } from './session-fixtures';
import { RemoteClient } from './client/client';
import { RemoteClientError } from './client';
import { TestTransport } from './client/test-fixtures';
import type { MachineView, ShellfoxModel } from './useShellfox';
import type { MenuConfig } from './ActionMenu';
import type { TerminalViewState } from './terminal/terminal-view-props';
import { TerminalOperationError } from './terminal/errors';
import { SessionScreen, type SessionControlIntent } from './SessionScreen';
import { LastViewed } from './tab-levels';

type NativeProps = {
  children?: ReactNode; accessibilityLabel?: string; accessibilityRole?: string; disabled?: boolean;
  onPress?: () => void; onLongPress?: () => void; testID?: string;
};
type TerminalProps = { tabId: string; onFileOpen?: (target: { path: string; line?: number; column?: number }) => void; readOnly?: boolean; takeoverIntent?: string; onTakeoverIntentConsumed?: (id: string) => void; onError: (error: Error) => void; onState: (state: TerminalViewState) => void };
let terminalProps: TerminalProps | null = null;
vi.mock('react-native', () => ({
  Alert: { alert: vi.fn() },
  Text: ({ children, accessibilityLabel, testID }: NativeProps) => <span aria-label={accessibilityLabel} data-testid={testID}>{children}</span>,
  View: ({ children }: NativeProps) => <div>{children}</div>,
  ScrollView: ({ children }: NativeProps) => <div>{children}</div>,
  Pressable: ({ children, accessibilityLabel, accessibilityRole, disabled, onPress, onLongPress }: NativeProps) => <button role={accessibilityRole} aria-label={accessibilityLabel} disabled={disabled} onClick={onPress} onContextMenu={onLongPress}>{children}</button>,
}));
vi.mock('react-native-safe-area-context', () => ({ useSafeAreaInsets: () => ({ top: 0, bottom: 0, left: 0, right: 0 }) }));
vi.mock('./ui', () => ({
  useUi: () => ({ colors: {}, styles: {} }),
  Button: ({ title, onPress }: { title: string; onPress: () => void }) => <button onClick={onPress}>{title}</button>,
  Note: ({ children }: NativeProps) => <span>{children}</span>,
}));
vi.mock('./terminal/TerminalView', () => ({ TerminalView: (props: TerminalProps) => { terminalProps = props; return <div data-testid="terminal" data-tab={props.tabId} data-readonly={props.readOnly} />; } }));
vi.mock('./SwipeView', () => ({ SwipeView: ({ children, onRight }: { children: ReactNode; onRight?: () => void }) =>
  <div>{onRight && <button onClick={onRight}>Swipe right</button>}{children}</div> }));
vi.mock('./ActionMenu', () => ({ ActionMenu: ({ menu, close }: { menu: MenuConfig; close: () => void }) => (
  <div role="dialog">{menu.actions.map(action => <button key={action.title} onClick={() => { close(); action.action(); }}>{action.title}</button>)}</div>
) }));
vi.mock('./StatusIndicator', () => ({ StatusIndicator: ({ kind, label, loading }: { kind: string; label: string; loading?: boolean }) => <span role={loading ? 'progressbar' : 'img'} aria-label={label} data-kind={kind} /> }));
beforeEach(() => { vi.clearAllMocks(); terminalProps = null; });
afterEach(cleanup);
function setup(connected = true, item: SessionDto = session(), remembered: string[] = [], controlIntent?: SessionControlIntent) {
  if (item.tabs[0]) item.tabs[0].status = 'running';
  const transport = new TestTransport();
  const client = new RemoteClient('host', transport, { createClientId: () => '10000000-0000-4000-8000-000000000001' });
  const request = vi.spyOn(client, 'request').mockResolvedValue(success({ configured: true }));
  let machine: MachineView = {
    peer: { id: 'host', hostname: 'workstation', online: true, addresses: ['100.64.0.2'] },
    client, state: { ...client.getState(), status: connected ? 'connected' : 'disconnected', connectionId: 'test' },
    snapshot: snapshot([item]), snapshotConnectionId: 'test', busyTabIds: item.tabs[0] ? { [item.tabs[0].id]: true } : {}, tabParents: null,
  };
  let model: ShellfoxModel = {
    ready: true, loading: false, network: { status: 'online', loginUrl: null, error: null }, peers: [], machines: [machine],
    preferences: { hostname: 'phone', fontSize: 14, remembered }, error: null,
    setError: vi.fn(), report: vi.fn(), updatePreferences: vi.fn(), connect: vi.fn(), disconnect: vi.fn(),
    login: vi.fn(), logout: vi.fn(), renameDevice: vi.fn(), refresh: vi.fn(), retryStart: vi.fn(),
  };
  const captured = vi.fn(), openFiles = vi.fn();
  const ui = () => <SessionScreen openFiles={openFiles} onControlIntentCaptured={captured} controlIntent={controlIntent} machine={machine} sessionId={item.id} model={model} lastViewed={new LastViewed()} back={vi.fn()} prompt={vi.fn()} />;
  const view = render(ui());
  const update = (changes: Partial<MachineView>) => {
    machine = { ...machine, ...changes }; model = { ...model, machines: [machine] }; view.rerender(ui());
  };
  const replace = (next: SessionDto) => update({ snapshot: snapshot([next]) });
  return { item, client, request, model, machine, view, update, replace, captured, openFiles };
}
async function press(name: string) { await act(async () => { fireEvent.click(screen.getByRole('button', { name })); }); }
function newLiveSession(item: SessionDto) {
  const created = { ...session(2).tabs[0], sessionId: item.id, title: 'New live shell', ordinal: 1 };
  const closed = { ...session(3).tabs[0], sessionId: item.id, lifecycle: 'closed' as const, title: 'Closed shell', ordinal: 99 };
  return { ...item, tabs: [created, ...item.tabs, closed] };
}
describe('compact terminal chrome', () => {
  it('opens Files with the active host/tab while keeping the terminal mounted', async () => {
    const f = setup();
    await press('Files');
    expect(f.openFiles).toHaveBeenCalledExactlyOnceWith({ sessionId: f.item.id, tabId: f.item.tabs[0].id });
    expect(screen.getByTestId('terminal')).toBeInTheDocument();
    expect(terminalProps?.takeoverIntent).toBeUndefined();
  });
  it('resumes Files for the active tab on a right swipe, only while connected', async () => {
    const f = setup();
    await press('Swipe right');
    expect(f.openFiles).toHaveBeenCalledExactlyOnceWith({ sessionId: f.item.id, tabId: f.item.tabs[0].id }, true);
    expect(screen.getByTestId('terminal')).toBeInTheDocument();
    f.update({ state: { ...f.machine.state, status: 'disconnected' } });
    expect(screen.queryByRole('button', { name: 'Swipe right' })).toBeNull();
  });
  it('opens terminal file targets in the full-screen Files view', () => {
    const f = setup();
    act(() => terminalProps?.onFileOpen?.({ path: './src/main.ts', line: 12, column: 2 }));
    expect(f.openFiles).toHaveBeenCalledExactlyOnceWith({ sessionId: f.item.id, tabId: f.item.tabs[0].id,
      openRequest: { path: './src/main.ts', line: 12, column: 2 } });
    expect(screen.getByTestId('terminal')).toBeInTheDocument();
  });
  it('does not infer takeover from automatic initial selection or metadata rerenders', () => {
    const f = setup();
    expect(terminalProps?.takeoverIntent).toBeUndefined();
    f.replace({ ...f.item, title: 'Metadata update' });
    expect(terminalProps?.takeoverIntent).toBeUndefined();
  });
  it('forwards an explicit session navigation intent once and never on reconnect', () => {
    const f = setup(true, session(), [], { id: 'open-session', connectionId: 'test' });
    expect(terminalProps?.takeoverIntent).toBe('open-session');
    expect(f.captured).toHaveBeenCalledExactlyOnceWith('open-session');
    act(() => terminalProps?.onTakeoverIntentConsumed?.('open-session'));
    expect(terminalProps?.takeoverIntent).toBeUndefined();
    f.replace({ ...f.item, title: 'Metadata update' });
    expect(terminalProps?.takeoverIntent).toBeUndefined();
    f.update({ state: { ...f.machine.state, status: 'reconnecting', connectionId: null } });
    f.update({ state: { ...f.machine.state, status: 'connected', connectionId: 'replacement' }, snapshotConnectionId: 'replacement' });
    expect(terminalProps?.takeoverIntent).toBeUndefined();
  });
  it('waits for the first terminal metadata in the captured connection without inventing a new intent', () => {
    const item = session();
    const f = setup(true, { ...item, tabs: [] }, [], { id: 'waiting-for-metadata', connectionId: 'test' });
    expect(screen.queryByTestId('terminal')).toBeNull();
    f.replace(item);
    expect(terminalProps?.takeoverIntent).toBe('waiting-for-metadata');
    act(() => terminalProps?.onTakeoverIntentConsumed?.('waiting-for-metadata'));
    f.replace({ ...item, title: 'More metadata' });
    expect(terminalProps?.takeoverIntent).toBeUndefined();
  });
  it('expires a pending session intent if the connection changes before terminal metadata arrives', () => {
    const item = session();
    const f = setup(true, { ...item, tabs: [] }, [], { id: 'stale-selection', connectionId: 'test' });
    f.update({ state: { ...f.machine.state, connectionId: 'replacement' }, snapshotConnectionId: 'replacement' });
    f.replace(item);
    expect(terminalProps?.takeoverIntent).toBeUndefined();
  });
  it('creates a fresh one-shot intent on every tab focus tap, including the already active tab', async () => {
    const f = setup();
    fireEvent.click(screen.getByRole('tab', { name: f.item.tabs[0].title }));
    const first = terminalProps?.takeoverIntent;
    expect(first).toBeTruthy();
    act(() => terminalProps?.onTakeoverIntentConsumed?.(first!));
    expect(terminalProps?.takeoverIntent).toBeUndefined();
    act(() => terminalProps?.onState('blocked'));
    expect(terminalProps?.takeoverIntent).toBeUndefined();
    fireEvent.click(screen.getByRole('tab', { name: f.item.tabs[0].title }));
    const second = terminalProps?.takeoverIntent;
    expect(second).toBeTruthy(); expect(second).not.toBe(first);
    act(() => terminalProps?.onTakeoverIntentConsumed?.(first!));
    expect(terminalProps?.takeoverIntent).toBe(second);
    act(() => terminalProps?.onTakeoverIntentConsumed?.(second!));
    expect(terminalProps?.takeoverIntent).toBeUndefined();
  });
  it('keeps the session and host context with an accessible plus control and shared busy status', () => {
    const { item } = setup();
    expect(screen.getByText(item.title)).toBeInTheDocument();
    expect(screen.getByText('workstation')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New terminal' })).toHaveTextContent('+');
    expect(screen.getByRole('img', { name: 'Agent working' })).toHaveAttribute('data-kind', 'busy');
    expect(screen.queryByText('+ Tab')).not.toBeInTheDocument();
    expect(screen.getByTestId('terminal')).toHaveAttribute('data-tab', item.tabs[0].id);
  });
  it('does not mount a terminal or enable creation while disconnected', () => {
    setup(false);
    expect(screen.getByRole('button', { name: 'New terminal' })).toBeDisabled();
    expect(screen.queryByTestId('terminal')).not.toBeInTheDocument();
  });
  it.each(['connecting', 'reconnecting'] as const)('shows an automatic recovery loader with no reconnect button while %s', status => {
    const f = setup(false);
    const reconnect = vi.spyOn(f.client, 'reconnect');
    f.update({ state: { ...f.machine.state, status } });
    expect(screen.getByRole('progressbar', { name: status === 'connecting' ? 'Connecting' : 'Reconnecting' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /reconnect/i })).toBeNull();
    expect(reconnect).not.toHaveBeenCalled();
    f.update({ state: { ...f.machine.state, status: 'connected' } });
    expect(screen.getByTestId('terminal')).toBeInTheDocument();
    expect(screen.queryByRole('progressbar', { name: 'Reconnecting' })).toBeNull();
  });
  it('shows a loader for a remembered host waiting for automatic recovery, but not an explicit disconnect', () => {
    const f = setup(false, session(), ['host']);
    expect(screen.getByRole('progressbar', { name: 'Reconnecting' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /reconnect/i })).toBeNull();
    f.view.unmount();
    setup(false);
    expect(screen.getByText('Disconnected.')).toBeInTheDocument();
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(screen.queryByRole('button', { name: /reconnect/i })).toBeNull();
  });
  it('keeps approval cancellation available and does not spin or retry a rejected connection', async () => {
    const f = setup(false);
    vi.mocked(f.model.disconnect).mockResolvedValue(undefined);
    f.update({ state: { ...f.machine.state, status: 'awaiting-approval' } });
    expect(screen.getByText('Approve this device on the host.')).toBeInTheDocument();
    await press('Cancel request');
    expect(f.model.disconnect).toHaveBeenCalledWith(f.machine.peer.id);
    f.update({ state: { ...f.machine.state, status: 'rejected' } });
    expect(screen.getByText('Access denied.')).toBeInTheDocument();
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(screen.queryByRole('button', { name: /reconnect/i })).toBeNull();
  });
  it('adds the host default on a short press without requesting profiles, selecting the new live ID regardless of order', async () => {
    const f = setup(); const added = newLiveSession(f.item);
    f.request.mockResolvedValueOnce(success(added));
    vi.mocked(f.model.refresh).mockImplementation(async () => { f.replace(added); });
    await press('New terminal');
    expect(f.request).toHaveBeenCalledWith('addTab', { sessionId: f.item.id });
    expect(f.request).not.toHaveBeenCalledWith('getTerminalProfiles', expect.anything());
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByTestId('terminal')).toHaveAttribute('data-tab', added.tabs[0].id);
  });
  it('opens the profile chooser only on long press and filters unavailable or elevated profiles', async () => {
    const f = setup();
    f.request.mockResolvedValueOnce(success({ profiles: [...profiles,
      { ...profiles[0], id: 'admin', label: 'Administrator', elevation: true },
      { ...profiles[0], id: 'missing', label: 'Unavailable', available: false },
    ], defaultProfileId: 'pwsh', lifetime: 'app-owned', shellSurvival: false }));
    await act(async () => { fireEvent.contextMenu(screen.getByRole('button', { name: 'New terminal' })); });
    expect(f.request).toHaveBeenCalledWith('getTerminalProfiles', {});
    expect(f.request).not.toHaveBeenCalledWith('addTab', expect.anything());
    expect(screen.getByRole('button', { name: 'PowerShell 7' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Administrator' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Unavailable' })).toBeNull();
    f.request.mockResolvedValueOnce(success(newLiveSession(f.item)));
    await press('Ubuntu');
    expect(f.request).toHaveBeenCalledWith('addTab', { sessionId: f.item.id, profileId: 'wsl:Ubuntu' });
  });
  it('still shows a chooser for one available profile rather than creating on long press', async () => {
    const f = setup();
    f.request.mockResolvedValueOnce(success({ profiles: [profiles[0]], defaultProfileId: 'pwsh', lifetime: 'app-owned', shellSurvival: false }));
    await act(async () => { fireEvent.contextMenu(screen.getByRole('button', { name: 'New terminal' })); });
    expect(screen.getByRole('button', { name: 'PowerShell 7' })).toBeInTheDocument();
    expect(f.request).not.toHaveBeenCalledWith('addTab', expect.anything());
  });
  it('preserves typed operation failures from the default add action', async () => {
    const f = setup(); f.request.mockResolvedValueOnce(failure('TARGET_LOST', 'Host disconnected.', true));
    await press('New terminal');
    const error = vi.mocked(f.model.report).mock.calls[0][0];
    expect(error).toBeInstanceOf(RemoteClientError);
    expect(error).toMatchObject({ detail: { code: 'TARGET_LOST', retryable: true } });
  });
  it.each(['open', 'closed'] as const)('mounts a read-only automation view with lifecycle %s without requesting a new shell', lifecycle => {
    const item = session(); item.canAddTab = false;
    item.tabs[0].profileId = 'automation-pipe'; item.tabs[0].lifecycle = lifecycle;
    const f = setup(true, item);
    expect(screen.getByTestId('terminal')).toHaveAttribute('data-readonly', 'true');
    expect(screen.getByRole('button', { name: 'New terminal' })).toBeDisabled();
    expect(f.request).not.toHaveBeenCalledWith('addTab', expect.anything());
    expect(f.item.tabs[0].lifecycle).toBe(lifecycle);
  });
  it('attaches a tab whose shell is not running yet, as after a host restart', () => {
    const item = session(); item.tabs[0].lifecycle = 'launch-uncertain'; delete item.tabs[0].generation;
    setup(true, item);
    expect(screen.getByTestId('terminal')).toHaveAttribute('data-tab', item.tabs[0].id);
  });
  it('never mounts closed tabs and opens the new default shell without a stale global warning', async () => {
    const item = session(); item.tabs[0].lifecycle = 'closed';
    const f = setup(true, item);
    expect(screen.queryByTestId('terminal')).toBeNull(); expect(f.model.report).not.toHaveBeenCalled();
    expect(screen.getByText('This terminal has exited.')).toBeInTheDocument();
    expect(screen.queryByText('No open terminal.')).toBeNull();
    const added = newLiveSession(item); f.request.mockResolvedValueOnce(success(added));
    vi.mocked(f.model.refresh).mockImplementation(async () => { f.replace(added); });
    await press('New terminal');
    expect(screen.getByTestId('terminal')).toHaveAttribute('data-tab', added.tabs[0].id);
    expect(screen.queryByText(/terminal is closed/i)).toBeNull(); expect(f.model.report).not.toHaveBeenCalled();
  });
  it('keeps terminal errors local, clears them when a default tab opens, and ignores late callbacks from the previous tab', async () => {
    const f = setup(); const old = terminalProps!;
    act(() => old.onError(new Error('Old attach warning.')));
    expect(screen.getByText('Old attach warning.')).toBeInTheDocument(); expect(f.model.report).not.toHaveBeenCalled();
    const added = newLiveSession(f.item); f.request.mockResolvedValueOnce(success(added));
    vi.mocked(f.model.refresh).mockImplementation(async () => { f.replace(added); });
    await press('New terminal');
    expect(screen.queryByText('Old attach warning.')).toBeNull();
    act(() => terminalProps!.onError(new Error('Current warning.')));
    act(() => { old.onError(new Error('Late old warning.')); old.onState('attached'); });
    expect(screen.queryByText('Late old warning.')).toBeNull();
    expect(screen.getByText('Current warning.')).toBeInTheDocument(); expect(f.model.report).not.toHaveBeenCalled();
  });
  it('clears local warnings on generation or connection identity changes and attached state', () => {
    const f = setup(); act(() => terminalProps!.onError(new Error('Generation warning.')));
    f.replace({ ...f.item, tabs: [{ ...f.item.tabs[0], generation: session(8).tabs[0].generation }] });
    expect(screen.queryByText('Generation warning.')).toBeNull();
    act(() => terminalProps!.onError(new Error('Connection warning.')));
    f.update({ state: { ...f.machine.state, connectionId: 'next' } });
    expect(screen.queryByText('Connection warning.')).toBeNull();
    act(() => terminalProps!.onError(new Error('Temporary warning.')));
    act(() => terminalProps!.onState('attached'));
    expect(screen.queryByText('Temporary warning.')).toBeNull();
  });
  it('renders connection status live through attachment, disconnect, and reconnect without a dismiss notice', () => {
    const f = setup(); expect(screen.getByLabelText('Connection connecting...')).toBeInTheDocument();
    act(() => terminalProps!.onState('attached'));
    expect(screen.getByLabelText('Connection connected')).toBeInTheDocument();
    act(() => terminalProps!.onState('reconnecting'));
    expect(screen.getByLabelText('Connection reconnecting...')).toBeInTheDocument();
    f.update({ state: { ...f.machine.state, status: 'disconnected' } });
    expect(screen.getByLabelText('Connection disconnected')).toBeInTheDocument();
    f.update({ state: { ...f.machine.state, status: 'reconnecting', connectionId: null } });
    expect(screen.getByLabelText('Connection reconnecting...')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Dismiss' })).toBeNull(); expect(f.model.report).not.toHaveBeenCalled();
  });
  it.each(['NOT_FOUND', 'TARGET_LOST'] as const)('refreshes stale terminal identity on %s without a local or global notice', code => {
    const f = setup();
    act(() => terminalProps!.onError(new TerminalOperationError({ code, message: 'No open terminal.', retryable: false })));
    expect(screen.queryByText('No open terminal.')).toBeNull(); expect(f.model.report).not.toHaveBeenCalled();
    expect(f.model.refresh).toHaveBeenCalledWith(f.client);
  });
});
