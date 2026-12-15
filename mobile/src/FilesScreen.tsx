import React, { useEffect, useImperativeHandle, useMemo, useRef, useState } from 'react';
import { FlatList, Keyboard, Modal, Pressable, Text, TextInput, View } from 'react-native';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import type { ManagerApi } from './shared/contracts';
import type { BrowserDirectory, FileApi, FileOpenRequest } from './file-browser-types';
import { FileContent } from './FileContent';
import { FileLinkChoices } from './FileLinkChoices';
import { FileIconButton, FileIconGlyph, type FileIcon } from './FileIconButton';
import { FileMoreMenu, type FileMenuItem } from './FileMoreMenu';
import { FilePathSheet } from './FilePathSheet';
import { Prompt } from './Prompt';
import { FileToolbar, FILE_MODAL_ORIENTATIONS } from './FileToolbar';
import { FileTransferBar } from './FileTransferBar';
import { remoteFileName, visibleFileName } from './download-name';
import { textPreviewKind } from './file-preview-document';
import { useFileBrowser } from './useFileBrowser';
import { Note, useUi } from './ui';
import { SwipeView } from './SwipeView';

type Entry = BrowserDirectory['entries'][number];
function entryIcon(entry: Entry): FileIcon {
  if (entry.kind === 'directory') return 'folder';
  if (entry.kind === 'symlink') return 'symlink';
  if (/\.(png|jpe?g|gif|webp|bmp|ico|svg|avif|heic)$/i.test(entry.name)) return 'image';
  const kind = textPreviewKind(entry.name, '');
  return kind === 'code' || kind === 'html' ? 'code' : 'document';
}

export interface FilesScreenHandle { confirmReplace: (action: () => void) => void }
export interface FilesScreenProps {
  api: FileApi;
  sessionId?: string;
  tabId?: string;
  directoryApi?: Pick<ManagerApi, 'getHomeDirectory' | 'completeDirectory'>;
  connectionEpoch?: string | null;
  hostName?: string;
  openRequest?: FileOpenRequest;
  available: boolean;
  visible?: boolean;
  guard?: React.Ref<FilesScreenHandle>;
  onHide?: () => void;
  onClose: () => void;
}
export function FilesScreen(props: FilesScreenProps) {
  const back = useRef(props.onClose);
  return <FilesView {...props} backHandler={back} />;
}
function FilesView(props: FilesScreenProps & { backHandler: React.RefObject<() => void> }) {
  const { colors, styles } = useUi();
  const browser = useFileBrowser(props);
  useImperativeHandle(props.guard, () => ({ confirmReplace: browser.confirmDiscard }), [browser.confirmDiscard]);
  const [pathOpen, setPathOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const [newFileOpen, setNewFileOpen] = useState(false);
  const [offlineDismissed, setOfflineDismissed] = useState(false);
  // HTML previews run no scripts until the user turns them on for the open file.
  const [scriptsFor, setScriptsFor] = useState<string | null>(null);
  useEffect(() => {
    if (props.visible === false) browser.restoreOffset.current = browser.scrollOffset.current;
  }, [props.visible, browser.restoreOffset, browser.scrollOffset]);
  useEffect(() => { if (props.available) setOfflineDismissed(false); }, [props.available]);
  const { file, fileOpen, directory, blocked, mode } = browser;
  const { list, filter, changeFilter } = browser;
  const sorted = useMemo(() => {
    const names = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
    return [...(directory?.entries ?? [])].sort((a, b) =>
      Number(b.kind === 'directory') - Number(a.kind === 'directory') || names.compare(a.name, b.name));
  }, [directory]);
  const entries = useMemo(() => {
    const query = filter.toLowerCase();
    return query ? sorted.filter(entry => entry.name.toLowerCase().includes(query)) : sorted;
  }, [sorted, filter]);
  const text = file?.kind === 'text';
  const editable = text || file?.kind === 'image' && /^(?:image\/png|image\/jpeg|image\/webp)$/.test(file.mimeType);
  const editing = !!editable && mode === 'edit';
  const imageEditing = file?.kind === 'image' && editing;
  const htmlPreview = text && mode === 'read' && textPreviewKind(file.path, file.mimeType) === 'html';
  const scripts = htmlPreview && scriptsFor === file.path;
  useEffect(() => { setScriptsFor(null); }, [file?.path]);
  const title = visibleFileName(remoteFileName(browser.canonicalPath));
  const canTransfer = props.available && browser.transfer.supported && !!(fileOpen ? browser.target : browser.uploadFolder);
  const canCopy = !!browser.target && !browser.busy && !browser.clipboard.copying;
  const showPath = () => { Keyboard.dismiss(); browser.setPath(browser.canonicalPath); setPathOpen(true); };
  const showMenu = () => { Keyboard.dismiss(); setMenuOpen(true); };
  const copyPath = () => { browser.clearError(); void browser.clipboard.copy(); };
  const download = () => { if (browser.target && !blocked) browser.transfer.download(browser.target); };
  const upload = () => { if (browser.uploadFolder && !blocked) browser.transfer.upload(browser.uploadFolder); };
  props.backHandler.current = () => {
    if (menuOpen) { setMenuOpen(false); return; }
    if (newFileOpen) { setNewFileOpen(false); return; }
    if (pathOpen) { setPathOpen(false); return; }
    browser.back();
  };
  const hide = () => { Keyboard.dismiss(); (props.onHide ?? props.onClose)(); };
  const newFile = () => { Keyboard.dismiss(); setNewFileOpen(true); };
  const cannotCreate = blocked || !props.available || !directory || !props.api.beginWrite;
  const items: FileMenuItem[] = [
    { label: 'Hide files', action: hide },
    { label: fileOpen ? 'Show file path' : 'Change directory', action: showPath, disabled: blocked },
    ...(!fileOpen ? [{ label: 'New file', action: newFile, disabled: cannotCreate }] : []),
    ...(fileOpen ? [{ label: 'Copy file path', action: copyPath, disabled: !canCopy }] : []),
    ...(fileOpen && editable ? [{ label: mode === 'edit' ? file?.kind === 'image' ? 'Preview image' : 'Read file' : text ? 'Edit source' : 'Edit image',
      action: () => browser.changeMode(mode === 'edit' ? 'read' : 'edit'), disabled: blocked }] : []),
    ...(text && textPreviewKind(file.path, file.mimeType) !== 'code' ? [{ label: 'View code', action: () => browser.changeMode('code'), disabled: blocked }] : []),
    ...(htmlPreview ? [{ label: scripts ? 'Stop scripts' : 'Run scripts', action: () => setScriptsFor(scripts ? null : file.path) }] : []),
    ...(text ? [{ label: browser.wrapLines ? 'Unwrap lines' : 'Wrap lines', action: () => browser.setWrapLines(!browser.wrapLines) }] : []),
    ...(fileOpen ? [{ label: 'Download selected file', action: download, disabled: !canTransfer || blocked }] : []),
    { label: fileOpen ? 'Reload' : 'Refresh', action: browser.reload, disabled: blocked || !props.available },
    ...(fileOpen || directory?.parentPath ? [{ label: 'Open parent folder', action: browser.parentFolder, disabled: blocked || !props.available }] : []),
    { label: 'Host home', action: () => browser.go('~'), disabled: blocked || !props.available },
  ];
  const notification = browser.clipboard.copied ? 'Path copied.' : browser.error ?? browser.transfer.error ?? browser.transfer.message
    ?? (!props.available && !offlineDismissed ? 'Host disconnected. Changes stay here until you close the file.' : null);
  const dismissNotice = () => { browser.clearError(); browser.transfer.dismiss(); browser.clipboard.clear(); setOfflineDismissed(true); };
  return <Modal visible={props.visible ?? true} animationType="slide" presentationStyle="fullScreen" supportedOrientations={FILE_MODAL_ORIENTATIONS}
    statusBarTranslucent navigationBarTranslucent onRequestClose={() => props.backHandler.current()}>
    <SafeAreaProvider><SwipeView onLeft={imageEditing ? undefined : hide}>
    <SafeAreaView testID="files-screen" style={styles.page} edges={['top', 'bottom', 'left', 'right']}>
    {!imageEditing && <FileToolbar title={title} file={fileOpen} editable={!!editable} editing={editing} text={text}
      dirty={!!browser.dirty} saving={browser.saving} blocked={blocked} canTransfer={canTransfer} canCopy={canCopy} canSave={props.available}
      close={browser.back} toggleMode={() => browser.changeMode(mode === 'edit' ? 'read' : 'edit')} path={showPath} copy={copyPath}
      download={download} upload={upload} refresh={browser.reload} more={showMenu} save={() => { void browser.save(); }} />}
    {fileOpen ? file && !browser.busy ? <FileContent key={file.path} file={file} draft={browser.draft} setDraft={browser.setDraft}
      saving={browser.saving || browser.transfer.running} mode={mode === 'edit' && !editable ? 'read' : mode} wrapLines={browser.wrapLines} openRequest={browser.initialPosition}
      previewHtml={browser.preview.html} previewLoading={browser.preview.loading} scripts={scripts} onPreviewError={browser.report}
      imageEditor={{ draftScope: browser.imageScope, onSave: browser.saveImage, onDirtyChange: browser.imageDirty,
        onSaved: browser.imageSaved, onFileAction: action => { if (action === 'close') browser.closeFile(); else showMenu(); } }} />
      : browser.choices && !browser.busy ? <FileLinkChoices paths={browser.choices} disabled={blocked || !props.available} open={browser.openChoice} />
      : <View testID="files-content" collapsable={false} style={{ flex: 1, alignItems: 'center', justifyContent: 'center' }}>
        {browser.openError && !browser.busy ? <>
          <Note error>{browser.openError.message}</Note>
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 4, maxWidth: '100%', paddingHorizontal: 12 }}>
            <Text testID="files-error-path" selectable style={{ flexShrink: 1, color: colors.text, fontSize: 12 }}>{browser.openError.path}</Text>
            <FileIconButton icon="copy" label="Copy searched path" onPress={copyPath} disabled={!canCopy} />
          </View>
        </> : <Note>{browser.busy ? 'Loading…' : 'No preview available.'}</Note>}
      </View>
      : <View testID="files-content" collapsable={false} style={styles.grow}>
        <View style={{ flexDirection: 'row', alignItems: 'center', paddingHorizontal: 4, gap: 4, height: 38, borderBottomWidth: 1, borderColor: colors.line }}>
          <FileIconButton testID="files-up" icon="up" label="Up one folder" disabled={!directory?.parentPath || blocked || !props.available} onPress={browser.parentFolder} />
          <View style={{ flex: 1, flexDirection: 'row', alignItems: 'center', backgroundColor: colors.surface, borderRadius: 3 }}>
            <TextInput testID="files-filter" accessibilityLabel="Filter by name" placeholder="Filter by name" placeholderTextColor={colors.muted}
              autoCapitalize="none" autoCorrect={false} returnKeyType="done" value={filter} onChangeText={changeFilter} editable={!!directory && !browser.busy}
              style={{ flex: 1, height: 32, paddingVertical: 0, paddingHorizontal: 8, fontSize: 14, color: colors.text }} />
            {!!filter && <FileIconButton icon="close" label="Clear filter" onPress={() => changeFilter('')} />}
          </View>
          <FileIconButton testID="files-new" icon="plus" label="Create file" disabled={cannotCreate} onPress={newFile} />
        </View>
        {directory?.truncated && <Note>Folder listing incomplete. Only loaded names are shown.</Note>}
        {directory ? <FlatList ref={list} testID="files-list" key={`${browser.context.sessionId ?? ''}/${browser.context.tabId ?? ''}/${directory.path}`}
          data={entries} keyExtractor={entry => entry.path} style={styles.grow} keyboardShouldPersistTaps="handled"
          getItemLayout={(_data, index) => ({ length: 40, offset: index * 40, index })}
          onScroll={event => browser.trackScroll(event.nativeEvent.contentOffset.y)} scrollEventThrottle={16}
          onContentSizeChange={() => {
            if (browser.restoreOffset.current === null) return;
            const offset = browser.restoreOffset.current; browser.restoreOffset.current = null; browser.scrollOffset.current = offset;
            list.current?.scrollToOffset({ offset, animated: false });
          }}
          contentContainerStyle={!entries.length ? { flexGrow: 1 } : undefined}
          ListEmptyComponent={<View style={{ flex: 1, alignItems: 'center', justifyContent: 'center' }}><Note>{browser.busy ? 'Loading…' : directory.truncated ? 'No matches in loaded entries' : directory.entries.length ? 'No matches' : 'Empty folder'}</Note></View>}
          renderItem={({ item }) => <Pressable accessibilityRole="button" accessibilityLabel={`${item.kind === 'directory' ? 'Open folder' : 'Open file'} ${visibleFileName(item.name)}`}
            disabled={blocked || !props.available || item.kind === 'other'} onPress={() => browser.openEntry(item)}
            style={({ pressed }) => ({ width: '100%', height: 40, paddingHorizontal: 10, flexDirection: 'row', alignItems: 'center', gap: 8,
              borderBottomWidth: 0.5, borderColor: colors.line, backgroundColor: pressed ? colors.surface : colors.bg })}>
            <FileIconGlyph icon={entryIcon(item)} color={item.kind === 'directory' ? colors.accent : colors.muted} />
            <Text numberOfLines={1} style={{ flex: 1, minWidth: 0, color: item.kind === 'other' ? colors.muted : colors.text, fontWeight: item.kind === 'directory' ? '600' : '400', fontSize: 14 }}>{visibleFileName(item.name)}</Text>
            {item.kind === 'directory' && <View style={{ width: 12, alignItems: 'center', transform: [{ scale: 0.6 }] }}><FileIconGlyph icon="go" color={colors.muted} /></View>}
          </Pressable>} /> : <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center' }}><Note>{browser.busy ? 'Loading…' : 'Folder unavailable.'}</Note></View>}
      </View>}
    <FileTransferBar progress={browser.transfer.progress} message={notification}
      error={!browser.clipboard.copied && !!(browser.error || browser.transfer.error || !props.available)} cancel={browser.transfer.cancel} dismiss={dismissNotice} />
    {pathOpen && <FilePathSheet api={props.directoryApi} value={browser.path} change={browser.setPath} hostName={props.hostName}
      editable={!blocked && props.available} close={() => setPathOpen(false)} submit={value => { setPathOpen(false); browser.go(value); }} />}
    {newFileOpen && <Prompt config={{ title: 'New file', label: 'File name', initial: '', action: 'Create', submit: browser.createFile }} onClose={() => setNewFileOpen(false)} />}
    {menuOpen && <FileMoreMenu path={browser.canonicalPath} hostName={props.hostName} items={items} close={() => setMenuOpen(false)} />}
  </SafeAreaView>
    </SwipeView></SafeAreaProvider>
  </Modal>;
}
