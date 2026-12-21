import React, { useCallback, useEffect, useRef, useState } from 'react';
import { v4 as uuid } from 'uuid';
import { BackHandler, Pressable, StatusBar, Text, View } from 'react-native';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import { useShellfox, type ShellfoxModel } from './src/useShellfox';
import { SessionsScreen, type OpenSession } from './src/SessionsScreen';
import { SettingsScreen } from './src/SettingsScreen';
import { SessionScreen, type SessionControlIntent } from './src/SessionScreen';
import { Prompt, type PromptConfig } from './src/Prompt';
import { Button, Note, useUi } from './src/ui';
import { ThemeProvider, useTheme } from './src/theme';
import { useUpdates } from './src/updates/useUpdates';
import { FilesScreen, type FilesScreenHandle } from './src/FilesScreen';
import type { FileOpenRequest } from './src/file-browser-types';
import { LastViewed } from './src/tab-levels';

function Shellfox({ controlURL }: { controlURL?: string }) {
  const model = useShellfox(controlURL);
  return (
    <ThemeProvider accentColor={model.preferences.accentColor} backgroundColor={model.preferences.backgroundColor}>
      <ShellfoxView model={model} />
    </ThemeProvider>
  );
}

function ShellfoxView({ model }: { model: ShellfoxModel }) {
  const { colors, styles } = useUi();
  const { palette } = useTheme();
  const [section, setSection] = useState<'sessions' | 'settings'>('sessions');
  const [selection, setSelection] = useState<(OpenSession & { controlIntent?: SessionControlIntent }) | null>(null);
  type FileTarget = { peerId: string; sessionId?: string; tabId?: string; openRequest?: FileOpenRequest };
  const [files, setFiles] = useState<(FileTarget & { id: number; visible: boolean }) | null>(null);
  const filesGuard = useRef<FilesScreenHandle>(null);
  const [lastViewed] = useState(() => new LastViewed());
  const openFiles = (target: FileTarget, resume = false) => {
    if (resume && files && files.peerId === target.peerId && files.sessionId === target.sessionId && files.tabId === target.tabId) {
      setFiles({ ...files, visible: true });
      return;
    }
    const replace = () => setFiles(previous => previous === files
      ? { ...target, id: (previous?.id ?? 0) + 1, visible: true } : previous);
    if (filesGuard.current) filesGuard.current.confirmReplace(replace);
    else replace();
  };
  const hideFiles = () => setFiles(previous => previous ? { ...previous, visible: false } : null);
  const openSession = (next: OpenSession) => {
    const state = model.machines.find(item => item.peer.id === next.peerId)?.state;
    setSelection({ ...next, controlIntent: next.takeControl && state?.status === 'connected'
      ? { id: uuid(), connectionId: state.connectionId } : undefined });
  };
  const clearControlIntent = useCallback((id: string) => setSelection(value => value?.controlIntent?.id === id
    ? { ...value, controlIntent: undefined } : value), []);
  const [prompt, setPrompt] = useState<{ id: string; config: PromptConfig } | null>(null);
  const showPrompt = useCallback((config: PromptConfig) => setPrompt({ id: uuid(), config }), []);
  const updateStatus = useUpdates(model.preferencesLoaded, model.preferences.autoUpdate);
  const updateVersion = updateStatus.version;
  const machine = model.machines.find((item) => item.peer.id === selection?.peerId);
  const fileMachine = model.machines.find(item => item.peer.id === files?.peerId);
  const fileMetadataCurrent = fileMachine?.snapshotConnectionId === fileMachine?.state.connectionId;
  const fileSession = fileMachine?.snapshot?.sessions.find(item => item.id === files?.sessionId);
  const fileSessionId = fileMetadataCurrent && fileMachine?.snapshot && !fileSession ? undefined : files?.sessionId;
  const fileTabId = fileSessionId && (!fileMetadataCurrent || fileSession?.tabs.some(item => item.id === files?.tabId)) ? files?.tabId : undefined;
  useEffect(() => {
    const handler = BackHandler.addEventListener('hardwareBackPress', () => {
      if (prompt) {
        setPrompt(null);
        return true;
      }
      if (selection) {
        setSelection(null);
        return true;
      }
      if (section !== 'sessions') {
        setSection('sessions');
        return true;
      }
      return false;
    });
    return () => handler.remove();
  }, [prompt, selection, section]);
  useEffect(() => {
    if (selection && model.ready && !machine) setSelection(null);
  }, [selection, model.ready, machine]);
  return (
    <SafeAreaView style={styles.page} edges={['top', 'left', 'right', 'bottom']}>
      <StatusBar barStyle={palette.scheme === 'dark' ? 'light-content' : 'dark-content'} />
      {section === 'sessions' ? (
        selection && machine ? (
          <SessionScreen
            key={`${machine.peer.id}/${selection.sessionId}`}
            controlIntent={selection.controlIntent}
            onControlIntentCaptured={clearControlIntent}
            machine={machine}
            sessionId={selection.sessionId}
            model={model}
            lastViewed={lastViewed}
            back={() => setSelection(null)}
            prompt={showPrompt}
            openFiles={(request, resume) => openFiles({ peerId: machine.peer.id, ...request }, resume)}
          />
        ) : (
          <SessionsScreen
            model={model}
            open={openSession}
            prompt={showPrompt}
            settings={() => setSection('settings')}
            openFiles={(peerId, resume) => openFiles({ peerId }, resume)}
          />
        )
      ) : (
        <SettingsScreen model={model} prompt={showPrompt} updateStatus={updateStatus} />
      )}
      {updateVersion && !selection && section === 'sessions' && (
        <View style={[styles.row, { padding: 12, backgroundColor: colors.panel }]}>
          <View style={styles.grow}>
            <Note>{updateStatus.message ?? `Shellfox ${updateVersion} is available.`}</Note>
          </View>
          <Button title="View update" subtle onPress={() => setSection('settings')} />
        </View>
      )}
      {model.error && !(section === 'settings' && model.error === model.network.error) && (
        <View
          style={[
            styles.row,
            { padding: 12, backgroundColor: colors.panel, borderTopWidth: 1, borderColor: colors.danger },
          ]}
        >
          <View style={styles.grow}>
            <Note error>{model.error}</Note>
          </View>
          <Button title="Dismiss" subtle onPress={() => model.setError(null)} />
        </View>
      )}
      {!selection && (
        <View
          accessibilityRole="tablist"
          style={{ flexDirection: 'row', borderTopWidth: 1, borderColor: colors.line }}
        >
          {(['sessions', 'settings'] as const).map((tab) => (
            <Pressable
              key={tab}
              testID={`tab-${tab}`}
              accessibilityRole="tab"
              accessibilityLabel={tab === 'sessions' ? 'Sessions' : 'Settings'}
              accessibilityState={{ selected: section === tab }}
              onPress={() => setSection(tab)}
              style={({ pressed }) => ({
                flex: 1,
                minHeight: 58,
                justifyContent: 'center',
                alignItems: 'center',
                backgroundColor: section === tab ? colors.panel : colors.bg,
                opacity: pressed ? 0.6 : 1,
              })}
            >
              <Text
                style={{
                  color: section === tab ? colors.accent : colors.muted,
                  fontSize: 14,
                  fontWeight: '600',
                }}
              >
                {tab === 'sessions' ? '>_  Sessions' : '⚙  Settings'}
              </Text>
            </Pressable>
          ))}
        </View>
      )}
      {files && fileMachine && <FilesScreen key={`${files.peerId}/${files.id}`} visible={files.visible} guard={filesGuard} api={fileMachine.client.files} directoryApi={fileMachine.client}
        sessionId={fileSessionId} tabId={fileTabId} openRequest={files.openRequest}
        connectionEpoch={fileMachine.state.connectionId} available={fileMachine.state.status === 'connected'}
        hostName={fileMachine.peer.hostname} onHide={hideFiles} onClose={() => setFiles(null)} />}
      {prompt && (
        <Prompt
          key={prompt.id}
          config={prompt.config}
          onClose={() => setPrompt((value) => (value?.id === prompt.id ? null : value))}
        />
      )}
    </SafeAreaView>
  );
}
export default function App({ shellfoxControlURL }: { shellfoxControlURL?: string }) {
  return (
    <SafeAreaProvider>
      <Shellfox controlURL={shellfoxControlURL} />
    </SafeAreaProvider>
  );
}
