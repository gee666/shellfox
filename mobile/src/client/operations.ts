import type { RemoteMethod, RemoteRequestPayload, RemoteResponse } from '../shared/remote-contracts';
import { createFileApi } from '../shared/file-api';

export interface RequestOptions {
  /** Refreshes the user did not ask for: they yield to user actions and never warn. */
  background?: boolean;
  /** Abandons a read the caller no longer needs, such as on unmount. */
  signal?: AbortSignal;
}

/** Convenience methods retain the shared request and Result types. */
export abstract class RemoteOperations {
  abstract request<M extends RemoteMethod>(method: M, payload: RemoteRequestPayload<M>, options?: RequestOptions): Promise<RemoteResponse<M>>;

  readonly files = createFileApi({
    list: input => this.request('listFiles', input),
    resolveLink: input => this.request('resolveFileLink', input),
    beginRead: input => this.request('beginFileRead', input),
    readChunk: input => this.request('readFileChunk', input),
    beginWrite: input => this.request('beginFileWrite', input),
    writeChunk: input => this.request('writeFileChunk', input),
    finishWrite: input => this.request('finishFileWrite', input),
    cancelTransfer: input => this.request('cancelFileTransfer', input),
  });

  beginTerminalUpload(input: RemoteRequestPayload<'beginTerminalUpload'>) { return this.request('beginTerminalUpload', input); }
  writeTerminalUpload(input: RemoteRequestPayload<'writeTerminalUpload'>) { return this.request('writeTerminalUpload', input); }
  finishTerminalUpload(input: RemoteRequestPayload<'finishTerminalUpload'>) { return this.request('finishTerminalUpload', input); }
  cancelTerminalUpload(input: RemoteRequestPayload<'cancelTerminalUpload'>) { return this.request('cancelTerminalUpload', input); }

  getSnapshot() { return this.request('getSnapshot', {}); }
  getTerminalProfiles() { return this.request('getTerminalProfiles', {}); }
  getHomeDirectory() { return this.request('getHomeDirectory', {}); }
  getSessionStats(input: RemoteRequestPayload<'getSessionStats'> = {}) { return this.request('getSessionStats', input); }
  createSession(input: RemoteRequestPayload<'createSession'>) { return this.request('createSession', input); }
  addTab(input: RemoteRequestPayload<'addTab'>) { return this.request('addTab', input); }
  activateSession(input: RemoteRequestPayload<'activateSession'>) { return this.request('activateSession', input); }
  renameSession(input: RemoteRequestPayload<'renameSession'>) { return this.request('renameSession', input); }
  renameTab(input: RemoteRequestPayload<'renameTab'>) { return this.request('renameTab', input); }
  reorderTabs(input: RemoteRequestPayload<'reorderTabs'>) { return this.request('reorderTabs', input); }
  setSessionPinned(input: RemoteRequestPayload<'setSessionPinned'>) { return this.request('setSessionPinned', input); }
  settleSession(input: RemoteRequestPayload<'settleSession'>) { return this.request('settleSession', input); }
  unsettleSession(input: RemoteRequestPayload<'unsettleSession'>) { return this.request('unsettleSession', input); }
  deleteSession(input: RemoteRequestPayload<'deleteSession'>) { return this.request('deleteSession', input); }
  clearSessionError(input: RemoteRequestPayload<'clearSessionError'>) { return this.request('clearSessionError', input); }
  setSessionEnv(input: RemoteRequestPayload<'setSessionEnv'>) { return this.request('setSessionEnv', input); }
  setTerminalEnv(input: RemoteRequestPayload<'setTerminalEnv'>) { return this.request('setTerminalEnv', input); }
  getUploadDeleteHours(options?: RequestOptions) { return this.request('getUploadDeleteHours', {}, options); }
  setUploadDeleteHours(input: RemoteRequestPayload<'setUploadDeleteHours'>) { return this.request('setUploadDeleteHours', input); }
  setVisibleSessions(input: RemoteRequestPayload<'setVisibleSessions'>) { return this.request('setVisibleSessions', input); }
  resolveDirectory(input: RemoteRequestPayload<'resolveDirectory'>) { return this.request('resolveDirectory', input); }
  createDirectory(input: RemoteRequestPayload<'createDirectory'>) { return this.request('createDirectory', input); }
  completeDirectory(input: RemoteRequestPayload<'completeDirectory'>) { return this.request('completeDirectory', input); }
  takeTerminalControl(input: RemoteRequestPayload<'takeTerminalControl'>) { return this.request('takeTerminalControl', input); }
  attachTerminal(input: RemoteRequestPayload<'attachTerminal'>) { return this.request('attachTerminal', input); }
  writeTerminal(input: RemoteRequestPayload<'writeTerminal'>) { return this.request('writeTerminal', input); }
  resizeTerminal(input: RemoteRequestPayload<'resizeTerminal'>) { return this.request('resizeTerminal', input); }
  acknowledgeTerminal(input: RemoteRequestPayload<'acknowledgeTerminal'>) { return this.request('acknowledgeTerminal', input); }
  detachTerminal(input: RemoteRequestPayload<'detachTerminal'>) { return this.request('detachTerminal', input); }
  closeTab(input: RemoteRequestPayload<'closeTab'>) { return this.request('closeTab', input); }
}
