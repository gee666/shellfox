import React, { useState } from 'react';
import { Alert, Platform, ScrollView, Text, View } from 'react-native';
import { remoteHostnameSchema } from '../../src/shared/remote-schemas';
import type { ShellfoxModel } from './useShellfox';
import { Button, Card, Field, Note, useUi } from './ui';
import { ColorSwatches } from './ColorSwatches';
import { DEFAULT_ACCENT, DEFAULT_BACKGROUND } from './theme';
import type { PromptConfig } from './Prompt';
import { updates } from './updates/native';
import { progressMessage, updateFailureMessage, watchProgress } from './updates/status';
import { updateConstraint, type MobileUpdateStatus } from './updates/useUpdates';
import { useBrowserLogin } from './browser-login';
import { StatusIndicator } from './StatusIndicator';
import { ConnectionStatus } from './ConnectionStatus';
import { hostSilentNote, isConnectionFailure } from './connection-status';
import { HostEnvironmentSettings } from './HostEnvironmentSettings';
import { HostUploadSettings } from './HostUploadSettings';

export function SettingsScreen({
  model,
  prompt,
  updateStatus,
}: {
  model: ShellfoxModel;
  prompt: (value: PromptConfig) => void;
  updateStatus?: MobileUpdateStatus;
}) {
  const { styles } = useUi();
  const [authKey, setAuthKey] = useState('');
  const [actionBusy, setBusy] = useState(false);
  const browser = useBrowserLogin(model);
  const busy = actionBusy || browser.pending;
  const peers = [...model.peers];
  for (const machine of model.machines) {
    if (!peers.some(peer => peer.id === machine.peer.id) && model.preferences.remembered.includes(machine.peer.id)) peers.push(machine.peer);
  }
  const [updateMessage, setUpdateMessage] = useState<string | null>(null);
  const [updateAvailable, setUpdateAvailable] = useState(false);
  const run = (action: () => Promise<unknown>) => {
    setBusy(true);
    void action()
      .catch(model.report)
      .finally(() => setBusy(false));
  };
  const signIn = () =>
    run(async () => {
      const key = authKey.trim();
      setAuthKey('');
      await model.login(key);
    });
  const checkUpdate = () =>
    run(async () => {
      setUpdateMessage('Checking GitHub...');
      try {
        const update = await updates.check();
        setUpdateAvailable(update !== null);
        setUpdateMessage(update ? `Version ${update.version} is available.` : 'You have the latest release.');
      } catch (cause) {
        setUpdateMessage('Could not check for updates. Try again.');
        throw cause;
      }
    });
  return (
    <View style={styles.page}>
      <View style={styles.header}>
        <Text style={[styles.title, styles.grow]}>Settings</Text>
        <ConnectionStatus model={model} />
      </View>
      <ScrollView contentContainerStyle={styles.content} keyboardShouldPersistTaps="handled">
        <Text style={styles.section}>Tailscale</Text>
        <Card>
          <View style={styles.row}>
            <View style={styles.grow}>
              <Text style={styles.label}>{model.preferences.hostname}</Text>
              <Note>{model.network.status.replaceAll('-', ' ')}</Note>
            </View>
            <Button
              title="Rename"
              subtle
              disabled={busy}
              onPress={() =>
                prompt({
                  title: 'Device name',
                  label: 'Hostname',
                  initial: model.preferences.hostname,
                  submit: async (hostname) => {
                    await model.renameDevice(remoteHostnameSchema.parse(hostname));
                  },
                })
              }
            />
          </View>
          {model.network.error && <Note error>{model.network.error}</Note>}
          {!model.ready && model.error && (
            <Button title="Retry startup" subtle disabled={busy} onPress={() => run(model.retryStart)} />
          )}
          {model.network.status !== 'online' && (
            <>
              <Button
                title={browser.pending ? 'Opening browser...' : 'Sign in with browser'}
                disabled={busy || !model.ready}
                onPress={browser.start}
              />
              <Field
                label="Auth key"
                placeholder="tskey-auth-..."
                secureTextEntry
                value={authKey}
                onChangeText={setAuthKey}
                autoCapitalize="none"
                autoCorrect={false}
                textContentType="none"
              />
              <Button
                title="Use auth key"
                subtle
                disabled={busy || !authKey.trim() || !model.ready}
                onPress={signIn}
              />
            </>
          )}
          {model.network.status === 'online' && (
            <Button
              title="Sign out"
              subtle
              disabled={busy}
              onPress={() =>
                Alert.alert(
                  'Sign out of Tailscale?',
                  'Remote shells will keep running. You can sign in again to reconnect.',
                  [
                    { text: 'Cancel', style: 'cancel' },
                    { text: 'Sign out', style: 'destructive', onPress: () => run(model.logout) },
                  ],
                )
              }
            />
          )}
        </Card>
        {model.network.status === 'online' && <Text style={styles.section}>Machines</Text>}
        {!peers.length && model.network.status === 'online' && (
          model.loading ? <StatusIndicator loading label="Finding hosts" /> : <Note>No hosts</Note>
        )}
        {peers.map((peer) => {
          const machine = model.machines.find((item) => item.peer.id === peer.id);
          const remembered = model.preferences.remembered.includes(peer.id);
          const silent = remembered ? hostSilentNote(peer.hostname, peer.online, machine?.state) : null;
          return (
            <Card key={peer.id}>
              <View style={styles.row}>
                <View style={styles.grow}>
                  <Text style={styles.label}>{peer.hostname}</Text>
                  <Note>
                    {machine ? machine.state.status.replaceAll('-', ' ') : peer.online ? 'online' : 'offline'}
                  </Note>
                </View>
                <Button
                  title={machine?.state.status === 'awaiting-approval' ? 'Cancel request' : remembered ? 'Disconnect' : 'Connect'}
                  subtle
                  disabled={busy || (!peer.online && !remembered)}
                  onPress={() => run(() => (remembered || machine?.state.status === 'awaiting-approval' ? model.disconnect(peer.id) : model.connect(peer)))}
                />
              </View>
              {machine?.state.status === 'connected' && machine.snapshot && machine.snapshotConnectionId === machine.state.connectionId && (
                <React.Fragment key={machine.state.connectionId}>
                  <HostEnvironmentSettings machine={machine} refresh={model.refresh} disabled={busy} />
                  <HostUploadSettings machine={machine} run={run} disabled={busy} />
                </React.Fragment>
              )}
              {machine?.state.status === 'awaiting-approval' && (
                <Note>Approve {model.preferences.hostname} in the host's Shellfox remote settings.</Note>
              )}
              {silent && <Note>{silent}</Note>}
              {machine?.state.lastError && !isConnectionFailure(machine.state.lastError) && (
                <Note error>{machine.state.lastError.message}</Note>
              )}
              {machine && !remembered && (
                <Button
                  title="Forget machine"
                  subtle
                  onPress={() => run(() => model.disconnect(peer.id, true))}
                />
              )}
            </Card>
          );
        })}
        <Text style={styles.section}>Colors</Text>
        <Card>
          <ColorSwatches
            kind="accent"
            value={model.preferences.accentColor ?? DEFAULT_ACCENT}
            saved={model.preferences.customAccentColors ?? []}
            disabled={busy}
            onChange={accentColor => run(() => model.updatePreferences({ accentColor }))}
            onSave={customAccentColors => run(() => model.updatePreferences({ customAccentColors }))}
          />
          <ColorSwatches
            kind="background"
            value={model.preferences.backgroundColor ?? DEFAULT_BACKGROUND}
            saved={model.preferences.customBackgroundColors ?? []}
            disabled={busy}
            onChange={backgroundColor => run(() => model.updatePreferences({ backgroundColor }))}
            onSave={customBackgroundColors => run(() => model.updatePreferences({ customBackgroundColors }))}
          />
        </Card>
        <Text style={styles.section}>Terminal</Text>
        <Card>
          <View style={styles.row}>
            <View style={styles.grow}>
              <Text style={styles.label}>Text size</Text>
              <Note>{model.preferences.fontSize} px</Note>
            </View>
            <Button
              title="−"
              subtle
              disabled={model.preferences.fontSize <= 10}
              onPress={() => run(() => model.updatePreferences({ fontSize: model.preferences.fontSize - 1 }))}
            />
            <Button
              title="+"
              subtle
              disabled={model.preferences.fontSize >= 24}
              onPress={() => run(() => model.updatePreferences({ fontSize: model.preferences.fontSize + 1 }))}
            />
          </View>
        </Card>
        <Text style={styles.section}>Updates</Text>
        <Card>
          <Button title={`Automatic updates: ${model.preferences.autoUpdate ? 'On' : 'Off'}`} subtle disabled={busy}
            onPress={() => run(() => model.updatePreferences({ autoUpdate: !model.preferences.autoUpdate }))} />
          <Note>{updateConstraint(Platform.OS)}</Note>
          {Platform.OS === 'android' && <>
              {(updateMessage ?? updateStatus?.message) && <Note>{updateMessage ?? updateStatus?.message}</Note>}
              <Button title="Check for updates" subtle disabled={busy} onPress={checkUpdate} />
              {(updateAvailable || updateStatus?.version) && (
                <Button
                  title="Download and install"
                  disabled={busy}
                  onPress={() =>
                    run(async () => {
                      setUpdateMessage(progressMessage(null));
                      const stop = watchProgress(updates, setUpdateMessage);
                      try {
                        const installed = await updates.install().finally(stop);
                        setUpdateMessage(
                          installed
                            ? 'Confirm the update in the Android installer.'
                            : 'No newer release is available.',
                        );
                        if (!installed) setUpdateAvailable(false);
                      } catch (cause) {
                        setUpdateMessage(updateFailureMessage(cause, 'Could not install the update. Try again.'));
                        throw cause;
                      }
                    })
                  }
                />
              )}
          </>}
        </Card>
      </ScrollView>
    </View>
  );
}
