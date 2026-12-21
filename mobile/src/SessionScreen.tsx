import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { v4 as uuid } from 'uuid';
import { Pressable, Text, View } from 'react-native';
import type { TabDto } from './shared/contracts';
import { isAutomationView } from './shared/terminal-view';
import type { MachineView, ShellfoxModel } from './useShellfox';
import { Button, Note, useUi } from './ui';
import type { PromptConfig } from './Prompt';
import { TerminalView } from './terminal/TerminalView';
import { ActionMenu, type MenuConfig } from './ActionMenu';
import { StatusIndicator } from './StatusIndicator';
import { ConnectionStatus } from './ConnectionStatus';
import { TerminalOperationError } from './terminal/errors';
import type { TerminalViewState } from './terminal/terminal-view-props';
import { isConnectionFailure } from './connection-status';
import { FolderButton } from './FileTransferBar';
import { FileIconButton } from './FileIconButton';
import type { FileOpenRequest } from './file-browser-types';
import { SwipeView } from './SwipeView';
import { sessionTabTree, useTabSelection, type LastViewed } from './tab-levels';
import { tabActions } from './tab-actions';
import { TabStrip, type TabViewProps } from './TabStrip';
import { TabTreeSheet } from './TabTreeSheet';

export interface SessionControlIntent { id: string; connectionId: string | null }
interface FocusIntent extends SessionControlIntent { tabId?: string; generation?: TabDto['generation'] }

export function SessionScreen({
  machine,
  controlIntent,
  onControlIntentCaptured,
  sessionId,
  model,
  lastViewed,
  back,
  prompt,
  openFiles,
}: {
  machine: MachineView;
  controlIntent?: SessionControlIntent;
  onControlIntentCaptured?: (id: string) => void;
  sessionId: string;
  model: ShellfoxModel;
  /** Shared by every session screen, so a level remembers its last tab across visits. */
  lastViewed: LastViewed;
  back: () => void;
  prompt: (value: PromptConfig) => void;
  openFiles: (request: { sessionId: string; tabId?: string; openRequest?: FileOpenRequest }, resume?: boolean) => void;
}) {
  const { colors, styles } = useUi();
  const metadataCurrent = machine.snapshotConnectionId === machine.state.connectionId;
  const session = machine.snapshot?.sessions.find((item) => item.id === sessionId);
  const tabs = session?.tabs ?? [];
  const tabParents = machine.tabParents;
  const subtabs = tabParents !== null;
  const tree = useMemo(() => sessionTabTree(tabs, tabParents), [tabs, tabParents]);
  const byId = useMemo(() => new Map(tabs.map(tab => [tab.id, tab])), [tabs]);
  const [activeId, setSelected] = useTabSelection(tree);
  const [menu, setMenu] = useState<MenuConfig | null>(null);
  const [treeOpen, setTreeOpen] = useState(false);
  // With no viewable tab left, the first one still explains why nothing is shown.
  const active = (activeId === null ? undefined : byId.get(activeId)) ?? tabs[0];
  const [focusIntent, setFocusIntent] = useState<FocusIntent | null>(() => controlIntent
    ? { ...controlIntent, ...(metadataCurrent && active ? { tabId: active.id, generation: active.generation } : {}) } : null);
  useEffect(() => {
    if (controlIntent) onControlIntentCaptured?.(controlIntent.id);
  }, [controlIntent?.id, onControlIntentCaptured]);
  const consumeIntent = useCallback((id: string) => setFocusIntent(value => value?.id === id ? null : value), []);
  const client = machine.client;
  const terminalApi = client.terminalApi;

  useEffect(() => {
    setFocusIntent(value => {
      if (!value) return value;
      if (value.connectionId !== machine.state.connectionId) return null;
      if (value.tabId || !metadataCurrent || !active) return value;
      return { ...value, tabId: active.id, generation: active.generation };
    });
  }, [machine.state.connectionId, metadataCurrent, active?.id, active?.generation]);
  // A tab with no live shell (launch-uncertain, e.g. after a host restart) attaches too:
  // the host starts its shell on attach. Never leave the tab blank.
  const canAttach = metadataCurrent && !!active && (active.lifecycle === 'open' || active.lifecycle === 'launch-uncertain'
    || active.lifecycle === 'closed' && isAutomationView(active)) && active.terminalKind !== 'external-legacy';
  const terminalKey = `${machine.peer.id}/${sessionId}/${active?.id ?? ''}/${active?.generation ?? ''}/${machine.state.connectionId ?? ''}`;
  const currentTerminalKey = useRef(terminalKey);
  currentTerminalKey.current = terminalKey;
  const [terminalPhase, setTerminalPhase] = useState<{ key: string; state: TerminalViewState } | null>(null);
  const [terminalError, setTerminalError] = useState<{ key: string; message: string } | null>(null);
  const phase = terminalPhase?.key === terminalKey ? terminalPhase.state : canAttach || !metadataCurrent || active?.lifecycle === 'launching' ? 'attaching' : 'closed';
  const onTerminalState = useCallback((state: TerminalViewState) => {
    if (currentTerminalKey.current !== terminalKey) return;
    setTerminalPhase(previous => previous?.key === terminalKey && previous.state === state ? previous : { key: terminalKey, state });
    if (state === 'attached' || state === 'closed' || state === 'blocked') setTerminalError(previous => previous?.key === terminalKey ? null : previous);
  }, [terminalKey]);
  const onTerminalError = useCallback((error: Error) => {
    if (currentTerminalKey.current !== terminalKey) return;
    if (error instanceof TerminalOperationError) {
      if (isConnectionFailure(error.detail)) return;
      if (error.detail.code === 'TARGET_LOST' || error.detail.code === 'NOT_FOUND') { void model.refresh(client); return; }
    }
    setTerminalError({ key: terminalKey, message: error.message });
  }, [terminalKey, model.refresh, client]);
  useEffect(() => {
    if (machine.state.status !== 'connected') return;
    void client.request('setVisibleSessions', { sessionIds: [sessionId] }, { background: true });
    return () => {
      void client.request('setVisibleSessions', { sessionIds: [] }, { background: true });
    };
  }, [client, sessionId, machine.state.status, machine.state.connectionId]);
  const run = (operation: () => Promise<void>) => {
    void operation().catch(model.report);
  };
  const select = (id: string) => {
    const tab = byId.get(id);
    setSelected(id);
    setTreeOpen(false);
    if (tab) setFocusIntent({ id: uuid(), connectionId: machine.state.connectionId, tabId: tab.id, generation: tab.generation });
  };
  const scope = `${machine.peer.id}
${sessionId}`;
  useEffect(() => { if (activeId !== null) lastViewed.remember(scope, tree, activeId); }, [lastViewed, scope, tree, activeId]);
  const enter = (parent: string) => {
    const child = lastViewed.child(scope, tree, parent);
    if (child !== null) select(child);
  };
  const actions = tabActions({
    client, sessionId, tabs, tree, subtabs, run, prompt, select, enter,
    refresh: () => model.refresh(client), showMenu: setMenu,
  });
  const menuFor = (build: (tab: TabDto) => MenuConfig) => (id: string) => {
    const tab = byId.get(id);
    setTreeOpen(false);
    if (tab) setMenu(build(tab));
  };
  const levelParent = active && tree.contains(active.id) ? tree.parent(active.id) : null;
  const connected = !!session && metadataCurrent && machine.state.status === 'connected';
  useEffect(() => { if (!connected || !subtabs) setTreeOpen(false); }, [connected, subtabs]);
  const view: TabViewProps = {
    tree, tabs: byId, active: activeId, busy: machine.busyTabIds, loading: !metadataCurrent, select, enter,
    manage: menuFor(actions.tabMenu),
  };
  return (
    <SwipeView onRight={connected ? () => openFiles({ sessionId, tabId: active?.id }, true) : undefined}>
    <View style={styles.page}>
      {menu && <ActionMenu menu={menu} close={() => setMenu(null)} />}
      {treeOpen && connected && subtabs && <TabTreeSheet {...view} manage={menuFor(actions.nodeMenu)} close={() => setTreeOpen(false)} />}
      <View style={styles.header}>
        <Button title="‹ Sessions" subtle onPress={back} />
        <View style={styles.grow}>
          <Text numberOfLines={1} style={styles.label}>
            {session?.title ?? 'Session'}
          </Text>
          <View style={[styles.row, { gap: 6 }]}>
            <Text numberOfLines={1} style={[styles.subtitle, styles.grow]}>{machine.peer.hostname}</Text>
            <ConnectionStatus model={model} peerId={machine.peer.id} terminalState={phase} />
          </View>
        </View>
        {subtabs && <FileIconButton icon="tree" label="Tabs tree" size={36} disabled={!connected} onPress={() => setTreeOpen(true)} />}
        <FolderButton disabled={!connected}
          onPress={() => openFiles({ sessionId, tabId: active?.id })} />
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="New terminal"
          accessibilityState={{ disabled: !session?.canAddTab || machine.state.status !== 'connected' }}
          disabled={!session?.canAddTab || machine.state.status !== 'connected'}
          accessibilityHint="Tap to add the default shell. Long press to choose a profile."
          onPress={() => actions.add(undefined, levelParent)}
          onLongPress={() => actions.chooseProfile(levelParent)}
          style={({ pressed }) => ({
            width: 44, height: 44, borderRadius: 22, borderWidth: 1, borderColor: colors.line,
            alignItems: 'center', justifyContent: 'center',
            opacity: !session?.canAddTab || machine.state.status !== 'connected' ? 0.4 : pressed ? 0.65 : 1,
          })}
        >
          <Text style={{ color: colors.text, fontSize: 26, lineHeight: 30 }}>+</Text>
        </Pressable>
      </View>
      {machine.state.status !== 'connected' ? (
        <View style={styles.content}>
          {machine.state.status === 'awaiting-approval' && <Note>Approve this device on the host.</Note>}
          {machine.state.status === 'connecting' || machine.state.status === 'reconnecting'
            || machine.state.status === 'disconnected' && model.preferences.remembered.includes(machine.peer.id)
            ? <StatusIndicator loading label={machine.state.status === 'connecting' ? 'Connecting' : 'Reconnecting'} /> : null}
          {machine.state.status === 'rejected' && <Note error>{machine.state.lastError?.message ?? 'Access denied.'}</Note>}
          {machine.state.status === 'disconnected' && !model.preferences.remembered.includes(machine.peer.id) && <Note>Disconnected.</Note>}
          {machine.state.status === 'awaiting-approval'
            && <Button title="Cancel request" onPress={() => run(() => model.disconnect(machine.peer.id))} />}
        </View>
      ) : !session ? (
        <View style={styles.content}>
          <Note>This session is no longer available on the host.</Note>
        </View>
      ) : (
        <>
          <TabStrip {...view} />
          {canAttach && terminalError?.key === terminalKey && <View style={[styles.row, { paddingHorizontal: 12, paddingVertical: 6 }]}><View style={styles.grow}><Note error>{terminalError.message}</Note></View><Button title="Dismiss" subtle onPress={() => setTerminalError(null)} /></View>}
          <SwipeView onLeft={connected && subtabs ? () => setTreeOpen(true) : undefined}>
          {canAttach && active ? (
            <TerminalView
              key={`${active.id}/${active.generation ?? ''}`}
              api={terminalApi}
              uploadApi={client}
              tabId={active.id}
              readOnly={isAutomationView(active)}
              takeoverIntent={focusIntent?.connectionId === machine.state.connectionId && focusIntent?.tabId === active.id
                && focusIntent.generation === active.generation ? focusIntent.id : undefined}
              onTakeoverIntentConsumed={consumeIntent}
              fontSize={model.preferences.fontSize}
              connectionEpoch={machine.state.connectionId ?? ''}
              onError={onTerminalError}
              onState={onTerminalState}
              onFileOpen={target => openFiles({ sessionId, tabId: active.id, openRequest: target })}
            />
          ) : (
            <View style={styles.content}>
              {!metadataCurrent || active?.lifecycle === 'launching' ? <StatusIndicator loading label="Opening terminal" /> : active?.terminalKind === 'external-legacy' ? <Note>External terminal</Note>
                : active?.lifecycle === 'closed' ? <Note>This terminal has exited.</Note> : null}
            </View>
          )}
          </SwipeView>
        </>
      )}
    </View>
    </SwipeView>
  );
}
