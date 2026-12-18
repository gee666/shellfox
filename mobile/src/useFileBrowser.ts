import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert, Keyboard, type FlatList } from 'react-native';
import { failure } from './shared/contracts';
import type { FileLocation, FileWriteResult } from './shared/file-contracts';
import { createTextFile, openFileTarget, resolveFileLink } from './shared/file-actions';
import { discardImageEditorDraft, getImageDraftScope } from './shared/image-editor-drafts';
import type { BrowserDirectory, BrowserFile, FileApi, FileOpenRequest, FileViewMode } from './file-browser-types';
import { fileParentPath } from './file-preview-document';
import { useFileTransfers } from './useFileTransfers';
import { useFileHtmlPreview } from './useFileHtmlPreview';
import { useFilePathCopy } from './useFilePathCopy';

type Context = Omit<FileLocation, 'path'>;
export interface DirectorySnapshot { directory: BrowserDirectory; context: Context; offset: number; filter: string }
interface Origin { page: DirectorySnapshot; history: DirectorySnapshot[] }
interface Options { api: FileApi; sessionId?: string; tabId?: string; openRequest?: FileOpenRequest; available: boolean; connectionEpoch?: string | null; onClose: () => void }
const sameScope = (a: Context, b: Context) => a.sessionId === b.sessionId && a.tabId === b.tabId;

/** Browser state survives temporary sheets; a file's origin is a page snapshot, not a fresh RPC. */
export function useFileBrowser({ api, sessionId, tabId, openRequest, available, connectionEpoch, onClose }: Options) {
  const initialPath = openRequest?.path ?? (sessionId ? '.' : '~');
  const [context, setContext] = useState<Context>(() => sessionId ? { sessionId, ...(tabId ? { tabId } : {}) } : {});
  const [directory, setDirectory] = useState<BrowserDirectory | null>(null);
  const [file, setFile] = useState<BrowserFile | null>(null);
  const [fileOpen, setFileOpen] = useState(!!openRequest);
  const [history, setHistory] = useState<DirectorySnapshot[]>([]);
  const [path, setPath] = useState(initialPath);
  const [target, setTarget] = useState<string | null>(openRequest?.path ?? null);
  const [draft, setDraft] = useState('');
  const [mode, setMode] = useState<FileViewMode>('read');
  const [wrapLines, setWrapLines] = useState(true);
  const [imageDirty, setImageDirty] = useState(false);
  const [busy, setBusy] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** A file request that could not be opened, with the absolute path that was searched. */
  const [openError, setOpenError] = useState<{ message: string; path: string } | null>(null);
  /** Host files a terminal link may name, when the text around it does not say which. */
  const [choices, setChoices] = useState<string[] | null>(null);
  const origin = useRef<Origin | null>(null);
  const operation = useRef(0), mounted = useRef(true), writePending = useRef(false);
  const list = useRef<FlatList<BrowserDirectory['entries'][number]>>(null);
  const [filter, setFilter] = useState('');
  const scrollOffset = useRef(0), restoreOffset = useRef<number | null>(null);
  const initialFile = useRef<{ path: string; context: Context } | null>(null);
  // A file created from a folder makes that folder's snapshot stale.
  const originStale = useRef(false);
  const renderVersion = operation.current;
  const report = useCallback((message: string) => setError(message), []);
  const preview = useFileHtmlPreview(api, context, file, draft, available, report);
  const clipboard = useFilePathCopy({ api, context, file, target, resolved: openError?.path ?? null, operation, mounted, report });
  const transfer = useFileTransfers({ api, context, available, connectionEpoch, uploaded: () => {
    if (operation.current === renderVersion && directory && !fileOpen) void load(directory.path, 'directory', history, true);
  } });
  const imageScope = getImageDraftScope(api, context.sessionId, context.tabId);
  const dirty = imageDirty || file?.kind === 'text' && draft !== file.text;
  const blocked = busy || saving || transfer.running;
  const uploadFolder = directory && !fileOpen ? directory.path : file ? fileParentPath(file.path) : target ? fileParentPath(target) : null;
  const canonicalPath = file?.path ?? (fileOpen ? target ?? path : directory?.path ?? path);
  const changeFilter = (value: string) => {
    if (value === filter) return;
    setFilter(value);
    restoreOffset.current = null;
    scrollOffset.current = 0;
    list.current?.scrollToOffset({ offset: 0, animated: false });
  };
  const confirmDiscard = (action: () => void) => {
    if (writePending.current) return;
    if (!dirty) { action(); return; }
    Alert.alert('Discard changes?', 'This file has unsaved changes.', [
      { text: 'Keep editing', style: 'cancel' }, { text: 'Discard', style: 'destructive', onPress: () => {
        if (file?.kind === 'image') discardImageEditorDraft(file, imageScope);
        setImageDirty(false); action();
      } },
    ]);
  };
  const snapshot = (): DirectorySnapshot | null => directory ? { directory, context, filter, offset: scrollOffset.current } : null;
  const navigationHistory = () => {
    const page = fileOpen ? origin.current?.page : snapshot();
    const previous = fileOpen ? origin.current?.history ?? history : history;
    return page ? [...previous, page].slice(-50) : previous;
  };
  /** link: the file opened for the terminal link, which keeps the link's line and column. */
  async function load(nextPath: string, kind: 'directory' | 'auto', previous: DirectorySnapshot[], keepView = false, link = false) {
    if (writePending.current || !available) return;
    const id = ++operation.current;
    const hostHome = nextPath === '' || nextPath === '~', nextContext = hostHome ? {} : context;
    if (hostHome) { nextPath = '~'; kind = 'directory'; previous = []; }
    if (kind === 'auto') {
      const page = snapshot();
      if (!fileOpen && page) origin.current = { page, history };
      setFileOpen(true); setTarget(nextPath); setFile(null);
    }
    setPath(nextPath); setBusy(true); setError(null); setOpenError(null); setChoices(null); clipboard.clear();
    try {
      let result: { kind: 'file'; value: BrowserFile } | { kind: 'directory'; value: BrowserDirectory };
      if (kind === 'directory') {
        const listed = await api.list({ ...nextContext, path: nextPath });
        if (!listed.ok) throw new Error(listed.error.message);
        result = { kind: 'directory', value: listed.value };
      } else {
        const opened = await openFileTarget(api, { ...nextContext, path: nextPath });
        if (id !== operation.current) return;
        if (opened.kind === 'error') { setOpenError({ message: opened.error.message, path: opened.path }); return; }
        result = opened.kind === 'file' ? { kind: 'file', value: opened.file } : { kind: 'directory', value: opened.listing };
      }
      if (id !== operation.current) return;
      setContext(nextContext); setPath(result.value.path); setImageDirty(false);
      if (result.kind === 'directory') {
        let offset = keepView ? scrollOffset.current : 0;
        let query = keepView ? filter : '';
        const duplicate = previous.at(-1);
        if (duplicate?.directory.path === result.value.path && sameScope(duplicate.context, nextContext)) {
          query = duplicate.filter; offset = duplicate.offset; previous = previous.slice(0, -1);
        }
        origin.current = null; scrollOffset.current = offset; restoreOffset.current = offset;
        setFilter(query); setDirectory(result.value); setHistory(previous); setFileOpen(false); setFile(null); setTarget(null); setDraft('');
      } else {
        if (link) initialFile.current = { path: result.value.path, context: nextContext };
        setFile(result.value); setFileOpen(true); setTarget(result.value.path);
        setDraft(result.value.kind === 'text' ? result.value.text : '');
        if (!keepView) { setMode(link && openRequest?.line && result.value.kind === 'text' ? 'edit' : 'read'); setWrapLines(true); }
      }
    } catch (cause) {
      if (id === operation.current) report(cause instanceof Error ? cause.message : 'Unable to open this path.');
    } finally { if (id === operation.current) setBusy(false); }
  }
  /** A link may name a file outside the tab's folder, so the host looks for it first. Without a match, open it as written. */
  async function openLink(request: FileOpenRequest) {
    if (writePending.current || !available) return;
    const id = ++operation.current;
    setBusy(true); setError(null); setOpenError(null); setChoices(null); clipboard.clear();
    const found = await resolveFileLink(api, { ...context, path: request.path, context: request.context ?? [] });
    if (id !== operation.current) return;
    if (found.kind === 'choices') { setChoices(found.paths); setBusy(false); return; }
    await load(found.kind === 'found' ? found.path : request.path, 'auto', [], false, true);
  }
  useEffect(() => {
    mounted.current = true;
    if (openRequest) void openLink(openRequest); else void load(initialPath, 'directory', []);
    return () => { mounted.current = false; operation.current++; };
  }, []);
  const restore = (page: DirectorySnapshot, previous: DirectorySnapshot[]) => {
    operation.current++; origin.current = null;
    scrollOffset.current = page.offset; restoreOffset.current = page.offset;
    setFilter(page.filter); setContext(page.context); setDirectory(page.directory); setHistory(previous); setPath(page.directory.path);
    setFileOpen(false); setFile(null); setTarget(null); setDraft(''); setImageDirty(false); setBusy(false); setError(null); setOpenError(null); setChoices(null); clipboard.clear();
  };
  const closeFile = () => {
    Keyboard.dismiss();
    confirmDiscard(() => {
      transfer.cancel();
      if (origin.current) {
        const { page, history: previous } = origin.current;
        restore(page, previous);
        if (originStale.current) void load(page.directory.path, 'directory', previous, true);
      } else { operation.current++; onClose(); }
      originStale.current = false;
    });
  };
  const back = () => {
    Keyboard.dismiss();
    if (fileOpen) { closeFile(); return; }
    if (filter) { changeFilter(''); return; }
    transfer.cancel();
    const page = history.at(-1);
    if (page) restore(page, history.slice(0, -1)); else { operation.current++; onClose(); }
  };
  const go = (value: string) => {
    if (transfer.running) return;
    Keyboard.dismiss(); confirmDiscard(() => { void load(value, 'auto', navigationHistory()); });
  };
  const openEntry = (entry: BrowserDirectory['entries'][number]) => {
    if (blocked) return;
    Keyboard.dismiss(); void load(entry.path, entry.kind === 'directory' ? 'directory' : 'auto', navigationHistory());
  };
  const createFile = async (name: string) => {
    if (!directory || fileOpen || blocked || !available) throw new Error('Open a folder before creating a file.');
    const created = await createTextFile(api, { ...context, path: directory.path }, name);
    if (!created.ok) throw new Error(created.error.message);
    Keyboard.dismiss();
    await load(created.value.path, 'auto', history);
    originStale.current = true; setMode('edit');
  };
  const changeMode = (next: FileViewMode) => {
    if (blocked) return;
    Keyboard.dismiss();
    if (file?.kind === 'image' && mode === 'edit' && next !== 'edit') confirmDiscard(() => setMode(next));
    else setMode(next);
  };
  const reload = () => {
    Keyboard.dismiss();
    confirmDiscard(() => {
      if (choices && openRequest) void openLink(openRequest);
      else void load(canonicalPath, fileOpen ? 'auto' : 'directory', history, true);
    });
  };
  const openChoice = (choice: string) => {
    if (blocked || !choices?.includes(choice)) return;
    // Sent to the resolver too, so the host remembers the folder for the next link.
    void resolveFileLink(api, { ...context, path: choice, context: [] });
    void load(choice, 'auto', [], false, true);
  };
  const save = async () => {
    if (file?.kind !== 'text' || writePending.current || !available) return;
    writePending.current = true; setSaving(true); setError(null);
    try {
      const result = await api.write({ ...context, path: file.path, text: draft, revision: file.revision });
      if (!mounted.current) return;
      if (!result.ok) throw new Error(result.error.message);
      setFile({ ...file, text: draft, revision: result.value.revision, size: result.value.size });
    } catch (cause) { if (mounted.current) report(cause instanceof Error ? cause.message : 'Unable to save this file.'); }
    finally { writePending.current = false; if (mounted.current) setSaving(false); }
  };
  const saveImage = async (dataUrl: string): ReturnType<FileApi['writeImage']> => {
    if (file?.kind !== 'image') return failure('VALIDATION', 'No image is open.');
    if (writePending.current || !available) return failure('NATIVE_UNAVAILABLE', 'Wait for the host connection before saving.');
    writePending.current = true; setSaving(true);
    try { return await api.writeImage({ ...context, path: file.path, revision: file.revision, dataUrl }); }
    catch (cause) { return failure('NATIVE_UNAVAILABLE', cause instanceof Error ? cause.message : 'Unable to save this image.'); }
    finally { writePending.current = false; if (mounted.current) setSaving(false); }
  };
  const imageSaved = (result: FileWriteResult, dataUrl: string) => {
    if (file?.kind !== 'image' || !mounted.current) return;
    setFile({ ...file, revision: result.revision, size: result.size, dataUrl }); setImageDirty(false);
  };
  const parentFolder = () => {
    if (blocked) return;
    const parent = !fileOpen && directory ? directory.parentPath : fileParentPath(canonicalPath);
    if (parent) confirmDiscard(() => { void load(parent, 'directory', navigationHistory()); });
  };
  const initialPosition = file && initialFile.current?.path === file.path && sameScope(initialFile.current.context, context) ? openRequest : undefined;
  const updateDraft = (value: string) => { if (operation.current === renderVersion && fileOpen) setDraft(value); };
  const trackScroll = (offset: number) => { if (operation.current === renderVersion && !fileOpen) scrollOffset.current = offset; };
  return { file, directory, fileOpen, path, setPath, target, draft, setDraft: updateDraft, mode, wrapLines, setWrapLines, dirty, busy, saving, blocked,
    error, openError, choices, openChoice, report, clearError: () => setError(null), context, canonicalPath, imageScope, imageDirty: setImageDirty, imageSaved, initialPosition,
    list, filter, changeFilter, preview, clipboard, transfer, uploadFolder, scrollOffset, restoreOffset, trackScroll,
    back, closeFile, go, openEntry, createFile, changeMode, reload, save, saveImage, parentFolder, confirmDiscard,
  };
}
