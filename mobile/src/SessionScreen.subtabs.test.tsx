// @vitest-environment jsdom
import React, { type ReactNode } from 'react';
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import '@testing-library/jest-dom/vitest';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Alert } from 'react-native';
import { success, type SessionDto } from './shared/contracts';
import { session, snapshot } from './session-fixtures';
import { RemoteClient } from './client/client';
import { TestTransport } from './client/test-fixtures';
import type { MachineView, ShellfoxModel } from './useShellfox';
import type { MenuConfig } from './ActionMenu';
import type { TabParents } from './snapshot-read';
import { SessionScreen } from './SessionScreen';
import { LastViewed } from './tab-levels';

type NativeProps = {
  children?: ReactNode; accessibilityLabel?: string; accessibilityRole?: string; accessibilityState?: { selected?: boolean };
  disabled?: boolean; onPress?: () => void; onLongPress?: () => void; style?: unknown;
};
let terminalTab: string | null = null;
vi.mock('react-native', () => ({
  Alert: { alert: vi.fn() },
  Modal: ({ children }: NativeProps) => <div data-testid="modal">{children}</div>,
  Text: ({ children, style }: NativeProps) => <span data-color={(style as { color?: string } | undefined)?.color}>{children}</span>,
  View: ({ children }: NativeProps) => <div>{children}</div>,
  ScrollView: ({ children }: NativeProps) => <div>{children}</div>,
  // Backdrops carry no role; keep them from nesting buttons.
  Pressable: ({ children, accessibilityLabel, accessibilityRole, accessibilityState, disabled, onPress, onLongPress }: NativeProps) => !accessibilityRole
    ? <div aria-label={accessibilityLabel} onClick={onPress}>{children}</div> : <button role={accessibilityRole} aria-label={accessibilityLabel} aria-pressed={accessibilityState?.selected} disabled={disabled} onClick={onPress} onContextMenu={onLongPress}>{children}</button>,
}));
vi.mock('react-native-safe-area-context', () => ({ useSafeAreaInsets: () => ({ top: 0, bottom: 0, left: 0, right: 0 }) }));
vi.mock('./ui', () => ({
  useUi: () => ({ colors: {}, styles: {} }),
  Button: ({ title, onPress }: { title: string; onPress: () => void }) => <button onClick={onPress}>{title}</button>,
  Note: ({ children }: NativeProps) => <span>{children}</span>,
}));
vi.mock('./terminal/TerminalView', () => ({ TerminalView: (props: { tabId: string }) => { terminalTab = props.tabId; return <div data-testid="terminal" />; } }));
vi.mock('./SwipeView', () => ({ SwipeView: ({ children, onRight, onLeft }: { children: ReactNode; onRight?: () => void; onLeft?: () => void }) =>
  <div>{onRight && <button onClick={onRight}>Swipe right</button>}{onLeft && <button onClick={onLeft}>Swipe left</button>}{children}</div> }));
vi.mock('./ActionMenu', () => ({ ActionMenu: ({ menu, close }: { menu: MenuConfig; close: () => void }) => (
  <div role="dialog">{menu.actions.map(action => <button key={action.title} onClick={() => { close(); action.action(); }}>{action.title}</button>)}</div>
) }));
vi.mock('./ConnectionStatus', () => ({ ConnectionStatus: () => null }));
vi.mock('./StatusIndicator', () => ({
  StatusIndicator: ({ label }: { label: string }) => <span role="img" aria-label={label} />,
  useStatusColors: () => ({ shell: 'blue', running: 'green', busy: 'green', settled: 'gray', error: 'red' }),
}));
beforeEach(() => { vi.clearAllMocks(); terminalTab = null; });
afterEach(cleanup);

const id = (index: number) => `00000000-0000-4000-9000-${String(index).padStart(12, '0')}`;
const [root, alpha, second, beta, alphaOne] = [1, 2, 3, 4, 5].map(id);
/** root ─┬ alpha ── alpha one
 *        └ beta
 *  second            (flat order: root, alpha, second, beta, alpha one) */
const links: TabParents = { [alpha]: root, [beta]: root, [alphaOne]: alpha };
const titles: [string, string][] = [[root, 'root'], [alpha, 'alpha'], [second, 'second'], [beta, 'beta'], [alphaOne, 'alpha one']];
function tree(): SessionDto {
  const base = session();
  return { ...base, tabs: titles.map(([tabId, title], index) => ({ ...base.tabs[0], id: tabId, title, ordinal: index + 1,
    generation: `00000000-0000-4000-a000-${String(index + 1).padStart(12, '0')}`, status: tabId === alphaOne ? 'error' as const : 'waiting' as const })) };
}
function setup(tabParents: TabParents | null = links, item = tree(), lastViewed = new LastViewed()) {
  const client = new RemoteClient('host', new TestTransport(), { createClientId: () => '10000000-0000-4000-8000-000000000001' });
  const request = vi.spyOn(client, 'request').mockResolvedValue(success({ configured: true }));
  let machine: MachineView = {
    peer: { id: 'host', hostname: 'workstation', online: true, addresses: [] },
    client, state: { ...client.getState(), status: 'connected', connectionId: 'test' },
    snapshot: snapshot([item]), snapshotConnectionId: 'test', busyTabIds: {}, tabParents,
  };
  const model = {
    preferences: { hostname: 'phone', fontSize: 14, remembered: [] }, report: vi.fn(), refresh: vi.fn(), disconnect: vi.fn(),
  } as unknown as ShellfoxModel;
  const ui = () => <SessionScreen openFiles={vi.fn()} machine={machine} sessionId={item.id} model={model} lastViewed={lastViewed} back={vi.fn()} prompt={vi.fn()} />;
  const view = render(ui());
  const replace = (next: SessionDto) => { machine = { ...machine, snapshot: snapshot([next]) }; view.rerender(ui()); };
  return { item, request, replace };
}
const tabs = () => screen.queryAllByRole('tab').map(tab => tab.getAttribute('aria-label'));
async function press(name: string) { await act(async () => { fireEvent.click(screen.getByRole('button', { name })); }); }
async function hold(element: HTMLElement) { await act(async () => { fireEvent.contextMenu(element); }); }
const menu = () => within(screen.getByRole('dialog')).getAllByRole('button').map(button => button.textContent);

describe('subtab levels in the tab strip', () => {
  it('shows the top level with a badge tinted by the most urgent descendant, and enters the children level from it', async () => {
    setup();
    expect(tabs()).toEqual(['root', 'second']);
    expect(screen.queryByRole('button', { name: /^Back to/ })).toBeNull();
    const badge = screen.getByRole('button', { name: 'root subtabs (3)' });
    expect(within(badge).getByText('3')).toHaveAttribute('data-color', 'red');
    await press('root subtabs (3)');
    expect(tabs()).toEqual(['alpha', 'beta']);
    expect(terminalTab).toBe(alpha);
    expect(screen.getByRole('button', { name: 'Back to root' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Up to/ })).toBeNull();
  });
  it('offers Up two levels down and returns to the top-level ancestor with Back', async () => {
    setup();
    await press('root subtabs (3)');
    await press('alpha subtabs (1)');
    expect(tabs()).toEqual(['alpha one']);
    await press('Up to alpha');
    expect(terminalTab).toBe(alpha);
    await press('alpha subtabs (1)');
    await press('Back to root');
    expect(terminalTab).toBe(root);
    expect(tabs()).toEqual(['root', 'second']);
  });
  it('adds a sibling at the current level with + and a child with New subtab', async () => {
    const f = setup();
    await press('root subtabs (3)');
    await press('New terminal');
    expect(f.request).toHaveBeenCalledWith('addTab', { sessionId: f.item.id, parentId: root });
    await hold(screen.getByRole('tab', { name: 'alpha' }));
    expect(menu()).toEqual(['Rename', 'New subtab', 'Subtabs (1)', 'Move right', 'Close terminal...']);
    await press('New subtab');
    expect(f.request).toHaveBeenCalledWith('addTab', { sessionId: f.item.id, parentId: alpha });
  });
  it('moves a tab within its level by swapping flat positions in the full permutation', async () => {
    const f = setup();
    await press('root subtabs (3)');
    await hold(screen.getByRole('tab', { name: 'alpha' }));
    await press('Move right');
    expect(f.request).toHaveBeenCalledWith('reorderTabs', { sessionId: f.item.id, tabIds: [root, beta, second, alpha, alphaOne] });
  });
  it('enters the children level from the menu and counts subtabs in the close confirmation', async () => {
    const f = setup();
    await hold(screen.getByRole('tab', { name: 'root' }));
    await press('Close terminal...');
    const [title, , buttons] = vi.mocked(Alert.alert).mock.calls[0];
    expect(title).toBe('Close root and its 3 subtabs?');
    await act(async () => { buttons?.find(button => button.style === 'destructive')?.onPress?.(); });
    expect(f.request).toHaveBeenCalledWith('closeTab', { tabId: root, generation: f.item.tabs[0].generation });
    await hold(screen.getByRole('tab', { name: 'root' }));
    await press('Subtabs (3)');
    expect(tabs()).toEqual(['alpha', 'beta']);
  });
  it('enters a level at the child viewed there last, across visits', async () => {
    const lastViewed = new LastViewed();
    let f = setup(links, tree(), lastViewed);
    await press('root subtabs (3)');
    fireEvent.click(screen.getByRole('tab', { name: 'beta' }));
    await press('Back to root');
    await press('root subtabs (3)');
    expect(terminalTab).toBe(beta);
    cleanup();
    f = setup(links, tree(), lastViewed);
    await hold(screen.getByRole('tab', { name: 'root' }));
    await press('Subtabs (3)');
    expect(terminalTab).toBe(beta);
    f.replace({ ...f.item, tabs: f.item.tabs.filter(tab => tab.id !== beta) });
    await press('Back to root');
    await press('root subtabs (2)');
    expect(terminalTab).toBe(alpha);
  });
  it('shows the neighbour of the topmost closed ancestor when a subtree closes under the selection', async () => {
    const f = setup();
    await press('root subtabs (3)');
    await press('alpha subtabs (1)');
    expect(terminalTab).toBe(alphaOne);
    f.replace({ ...f.item, tabs: f.item.tabs.filter(tab => tab.id !== alpha && tab.id !== alphaOne) });
    expect(terminalTab).toBe(beta);
    expect(tabs()).toEqual(['beta']);
  });
  it('offers New subtab only above the depth limit', async () => {
    const base = session();
    const chain = Array.from({ length: 16 }, (_, index) => id(100 + index));
    const deep = { ...base, tabs: chain.map((tabId, index) => ({ ...base.tabs[0], id: tabId, title: `level ${index}`, ordinal: index + 1 })) };
    setup(Object.fromEntries(chain.slice(1).map((tabId, index) => [tabId, chain[index]])), deep);
    await press('Tabs tree');
    await hold(within(screen.getByTestId('modal')).getByRole('button', { name: 'level 14' }));
    expect(menu()).toEqual(['New subtab', 'Rename', 'Close terminal...']);
    await press('Tabs tree');
    await hold(within(screen.getByTestId('modal')).getByRole('button', { name: 'level 15' }));
    expect(menu()).toEqual(['Rename', 'Close terminal...']);
  });
  it('shows the previous sibling when the selected tab disappears', async () => {
    const f = setup();
    await press('root subtabs (3)');
    fireEvent.click(screen.getByRole('tab', { name: 'beta' }));
    f.replace({ ...f.item, tabs: f.item.tabs.filter(tab => tab.id !== beta) });
    expect(terminalTab).toBe(alpha);
    expect(tabs()).toEqual(['alpha']);
  });
  it('hides every subtab control on a host that predates subtabs and never sends it a parent', async () => {
    const f = setup(null);
    expect(tabs()).toEqual(['root', 'alpha', 'second', 'beta', 'alpha one']);
    expect(screen.queryByRole('button', { name: /subtabs/ })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Tabs tree' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Swipe left' })).toBeNull();
    fireEvent.click(screen.getByRole('tab', { name: 'alpha' }));
    await press('New terminal');
    expect(f.request).toHaveBeenCalledWith('addTab', { sessionId: f.item.id });
    await hold(screen.getByRole('tab', { name: 'alpha' }));
    expect(menu()).toEqual(['Rename', 'Move left', 'Move right', 'Close terminal...']);
  });
});

describe('tabs tree sheet', () => {
  it('opens from the header or a left swipe and shows the current top-level tree with the selection', async () => {
    setup();
    await press('Tabs tree');
    const sheet = within(screen.getByTestId('modal'));
    expect(sheet.getAllByRole('button').flatMap(button => button.getAttribute('aria-pressed') === null || button.getAttribute('aria-label') === 'Close' ? [] : [button.getAttribute('aria-label')]))
      .toEqual(['root', 'alpha', 'alpha one', 'beta']);
    expect(sheet.getByRole('button', { name: 'Close' })).toBeInTheDocument();
    expect(sheet.getByRole('button', { name: 'root' })).toHaveAttribute('aria-pressed', 'true');
    await press('alpha one');
    expect(screen.queryByTestId('modal')).toBeNull();
    expect(terminalTab).toBe(alphaOne);
    expect(tabs()).toEqual(['alpha one']);
    await press('Swipe left');
    expect(within(screen.getByTestId('modal')).getByRole('button', { name: 'alpha one' })).toHaveAttribute('aria-pressed', 'true');
  });
  it('opens New subtab, Rename and Close for a node on long press', async () => {
    const f = setup();
    await press('Tabs tree');
    await hold(within(screen.getByTestId('modal')).getByRole('button', { name: 'beta' }));
    expect(screen.queryByTestId('modal')).toBeNull();
    expect(menu()).toEqual(['New subtab', 'Rename', 'Close terminal...']);
    await press('New subtab');
    expect(f.request).toHaveBeenCalledWith('addTab', { sessionId: f.item.id, parentId: beta });
  });
});
