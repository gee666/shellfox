import type { FileApi, FileLocation } from './file-contracts';
import type { DesktopFilesApi } from './desktop-file-contracts';
import type { TabStatDto } from './process-stats-schemas';
export interface SessionStatsDto { sessions: SessionDto[]; tabs: TabStatDto[] }
export const ADMIN_POWERSHELL_PROFILE = 'administrator-powershell';
export type Id = string;
export type Timestamp = string;
export type Status = 'waiting' | 'error' | 'running' | 'unknown' | 'settled';
export type TabStatus = Exclude<Status, 'settled'>;
export type TabLifecycle = 'launching' | 'open' | 'closed' | 'launch-uncertain';
export type AdapterId = 'windows-terminal' | 'gnome-terminal' | 'embedded-pty';
export type ShellId = 'pwsh' | 'windows-powershell' | 'bash' | 'login-shell' | 'wsl';
export type ErrorCode = 'VALIDATION' | 'NOT_FOUND' | 'UNSUPPORTED' | 'DEPENDENCY_MISSING' | 'LAUNCH_FAILED' | 'REGISTRATION_TIMEOUT' | 'TARGET_LOST' | 'TARGET_AMBIGUOUS' | 'FOCUS_DENIED' | 'MONITOR_UNAVAILABLE' | 'NATIVE_UNAVAILABLE' | 'AUTH_FAILED' | 'APPROVAL_REQUIRED' | 'ACCESS_DENIED' | 'TERMINAL_CONTROL_REQUIRED' | 'SETTLE_CONFIRM_REQUIRED' | 'RETRY_CONFIRM_REQUIRED' | 'STORAGE_FAILED' | 'FILE_CONFLICT' | 'INTERNAL';
export interface AppError { code: ErrorCode; message: string; retryable: boolean }
export type Result<T> = { ok: true; value: T } | { ok: false; error: AppError };
export interface Counts { running: number; waiting: number; unknown: number; error: number; closed: number; agents: number }
export interface Capabilities {
  // Capabilities describe the installed backend. Windows automatic appends currently report false.
  createWindow: boolean; addTab: boolean; focusWindow: boolean;
  activateTab: boolean; splitPane: false; attachExisting: false; closeTerminal: boolean;
  commandExitStatus: false; processTracking: boolean; explorerContextMenu: boolean;
  embeddedTerminal?: boolean; terminalLifetime?: 'app-owned' | 'external-legacy'; shellSurvival?: boolean;
}
export interface TabDto {
  id: Id; sessionId: Id; title: string; cwd: string; ordinal: number;
  createdAt: Timestamp; lifecycle: TabLifecycle; status: TabStatus; agents: number;
  monitoringReason: string | null; error: AppError | null;
  generation?: string; terminalKind?: 'embedded' | 'external-legacy'; profileId?: string | null; exitCode?: number | null;
}
export interface SessionWindowDto {
  state: 'alive' | 'closed' | 'unknown' | 'opening' | 'launch-uncertain' | 'unsupported';
  canReopen: boolean; canRegister: boolean; reason: string;
}
export interface RegistrationGuideDto { command: string; expiresAt: Timestamp; titleMarker: string; instructions: string }
export interface EnvVar { name: string; value: string }
export interface CliIntegrationDto { supported: boolean; installed: boolean; command: string; reason: string | null }
export interface SessionDto {
  id: Id; title: string; cwd: string; adapterId: AdapterId; shellId: ShellId;
  createdAt: Timestamp; updatedAt: Timestamp; settledAt: Timestamp | null;
  status: Status; activityStatus: TabStatus; counts: Counts; tabs: TabDto[]; env: EnvVar[];
  /** Pinned sessions stay at the top and are never automatically deleted. */
  pinnedAt: Timestamp | null;
  canFocus: boolean; canAddTab: boolean; controlReason: string | null; error: AppError | null;
  window?: SessionWindowDto;
  terminalLifetime?: 'app-owned' | 'external-legacy'; shellSurvival?: boolean;
}
export interface ProcessRule {
  id: Id; label: string; enabled: boolean; executableBasenames: string[];
  executablePaths: string[]; scriptPathSuffixes: string[];
  /** Trusted names/titles for bundled agents, separate from runtime script launchers. */
  processNames?: string[];
}
export interface SettingsDto {
  version: 1; pythonPath?: string | null; accentColor: string; backgroundColor: string; adapterId: AdapterId; shellId: ShellId;
  shellExecutable: string | null; processRules: ProcessRule[]; historyPageSize: number;
  sessionSettleHours: number; sessionDeleteHours: number;
  /** Hours the host keeps finished terminal uploads; 0 keeps them. Hosts omit the default, 24. */
  uploadDeleteHours?: number;
  autoUpdate: boolean;
  terminalProfileId?: string | null;
  /** New terminals inherit these values; session variables override them. */
  terminalEnv: EnvVar[];
}
/** Omitting terminalEnv preserves the host's latest global environment. */
export type SaveSettingsInput = Omit<SettingsDto, 'terminalEnv'> & { terminalEnv?: EnvVar[] };
export interface ShellOption { id: ShellId; executable: string; available: boolean; reason: string | null }
export interface NativeProbe {
  platform: string; arch: string; adapterId: AdapterId; available: boolean;
  python?: { detected: string | null; usable: boolean; reason: string | null };
  terminalVersion: string | null; capabilities: Capabilities; shells: ShellOption[]; reasons: string[];
}
export interface ExplorerIntegrationDto {
  supported: boolean; installed: boolean; folderItemInstalled: boolean;
  backgroundInstalled: boolean; reason: string | null;
}
export interface ManagerSnapshot {
  revision: number; sessions: SessionDto[]; settings: SettingsDto; probe: NativeProbe; explorer: ExplorerIntegrationDto; cli: CliIntegrationDto;
}
export interface ChangedEvent { revision: number; reason: 'sessions' | 'settings' | 'native'; selectSessionId?: Id }
export interface KeepAwakeState { active: boolean }
export interface CloseConfirmation { id: Id; kind: 'quit' | 'update'; terminalCount: number }
export interface CloseConfirmationResponse { id: Id; approved: boolean }
export interface CloseConfirmationApi {
  getCloseConfirmation(): Promise<Result<CloseConfirmation | null>>;
  respondCloseConfirmation(input: CloseConfirmationResponse): Promise<Result<{ accepted: true }>>;
  subscribeCloseConfirmation(listener: (confirmation: CloseConfirmation | null) => void): () => void;
}
export interface TerminalProfileDto {
  id: string; label: string; environment: 'local' | 'wsl'; executable: string;
  args: string[]; distro: string | null; available: boolean;
  unavailableReason?: string | null; canTerminateDescendants?: boolean;
  /** Explicit tab choice only. Never an automatic/default shell. */
  elevation?: 'administrator';
}
export interface TerminalProfilesDto {
  profiles: TerminalProfileDto[]; defaultProfileId: string | null; lifetime: 'app-owned'; shellSurvival: false;
}
export interface TerminalDataEvent { type: 'data'; tabId: Id; generation: Id; sequence: number; data: string }
export type TerminalBackendEvent = TerminalDataEvent
  | { type: 'activity'; tabId: Id; busy: boolean }
  | { type: 'exit'; tabId: Id; generation: Id; exitCode: number | null; signal: number | null; lastSequence: number }
  | { type: 'error'; tabId: Id; generation: Id; error: AppError };
export type TerminalEvent = { type: 'settlement'; tabId: Id; generation: Id; settledAt: string | null }
  | Extract<TerminalBackendEvent, { type: 'activity' }>
  | (Exclude<TerminalBackendEvent, { type: 'activity' }> & { controlEpoch: number })
  | { type: 'control'; tabId: Id; generation: Id; control: 'owned' | 'blocked'; controlEpoch: number };
export interface TerminalSnapshotDto {
  tabId: Id; sessionId: Id; generation: Id; firstSequence: number; lastSequence: number;
  /** With `snapshot`, the leading chunks are a serialized screen (history, visible rows, modes) at `cols` x `rows`, not raw PTY output. */
  chunks: TerminalDataEvent[]; truncated: boolean; snapshot?: boolean; state: 'open' | 'closed'; exitCode: number | null;
  cols: number; rows: number; lifetime: 'app-owned';
  /** Host settlement observed by this view, captured before queuing user input. */
  settledAt?: string | null;
}
export type OwnedTerminalAttachmentDto = TerminalSnapshotDto & { control: 'owned'; controlEpoch: number };
export interface BlockedTerminalAttachmentDto { tabId: Id; sessionId: Id; generation: Id; control: 'blocked'; controlEpoch: number }
export type TerminalAttachmentDto = OwnedTerminalAttachmentDto | BlockedTerminalAttachmentDto;
export interface TerminalControlIdentity { tabId: Id; generation: Id; controlEpoch: number }
export interface TerminalApi {
  getTerminalProfiles(): Promise<Result<TerminalProfilesDto>>;
  attachTerminal(input: { tabId: Id; afterSequence?: number; generation?: Id }): Promise<Result<TerminalAttachmentDto>>;
  takeTerminalControl(input: { tabId: Id; generation: Id }): Promise<Result<{ taken: true }>>;
  /** Parser-generated device replies set userInitiated=false; omitted means user input. */
  writeTerminal(input: TerminalControlIdentity & { data: string; userInitiated?: boolean; settledAt?: string | null }): Promise<Result<{ written: true }>>;
  resizeTerminal(input: TerminalControlIdentity & { cols: number; rows: number }): Promise<Result<{ resized: true }>>;
  closeTab(input: { tabId: Id; generation: Id }): Promise<Result<SessionDto>>;
  acknowledgeTerminal(input: TerminalControlIdentity & { sequence: number }): Promise<Result<{ acknowledged: true }>>;
  detachTerminal(input: { tabId: Id; generation: Id }): Promise<Result<{ detached: true }>>;
  subscribeTerminal(listener: (event: TerminalEvent) => void): () => void;
  /** Clipboard bridge for terminal Ctrl+Shift+C / Ctrl+Shift+V. Optional for legacy injected clients. */
  copyText?(input: { text: string }): Promise<Result<{ copied: true }>>;
  readClipboardText?(): Promise<Result<{ text: string }>>;
  /** Opens an http(s) URL clicked in a terminal in the system browser. */
  openExternal?(input: { url: string }): Promise<Result<{ opened: true }>>;
}
// Optional only for legacy injected clients. The production preload exposes every terminal method.
export interface UpdateStatusDto {
  current: string; latest: string | null; available: boolean; command: 'shellfox update'; url: string;
  phase?: 'idle' | 'downloading' | 'ready' | 'installing' | 'error';
  supported?: boolean; reason?: string | null; received?: number; total?: number | null; error?: string | null;
}
/** Saved SSH connection. Passwords never leave the main process; the renderer only sees hasPassword. */
export interface SshProfileDto {
  id: Id; name: string; host: string; port: number; user: string;
  hasPassword: boolean; keyFile: string | null; remoteCwd: string | null; source: 'manual' | 'putty';
}
/** Upsert by id (new id = add). password: undefined keeps the saved one, null clears it, string replaces it. */
export interface SshProfileInput {
  id: Id; name: string; host: string; port: number; user: string;
  password?: string | null; keyFile: string | null; remoteCwd: string | null;
}
export interface SshImportResultDto { profiles: SshProfileDto[]; added: number; updated: number; found: number }
export interface ManagerApi extends Partial<TerminalApi>, Partial<CloseConfirmationApi> {
  files?: FileApi;
  desktopFiles?: DesktopFilesApi;
  getSnapshot(): Promise<Result<ManagerSnapshot>>;
  getSessionStats?(input: { sessionId?: Id }): Promise<Result<SessionStatsDto>>;
  /** Renderer viewport rows plus the displayed terminal session. Empty while the document is hidden. */
  setVisibleSessions(input: { sessionIds: string[] }): Promise<Result<{ configured: true }>>;
  activateSession(input: { sessionId: Id }): Promise<Result<SessionDto>>;
  refreshSessionMembership(input: { sessionId: Id }): Promise<Result<SessionDto>>;
  prepareSessionRegistration(input: { sessionId: Id; shellId: ShellId }): Promise<Result<RegistrationGuideDto>>;
  createSession(input: { title?: string; cwd: string; requestId: Id }): Promise<Result<SessionDto>>;
  addTab(input: { sessionId: Id; title?: string; profileId?: string; cwd?: string }): Promise<Result<SessionDto>>;
  focusSession(input: { sessionId: Id }): Promise<Result<{ focused: true }>>;
  renameSession(input: { sessionId: Id; title: string }): Promise<Result<SessionDto>>;
  renameTab(input: { sessionId: Id; tabId: Id; title: string }): Promise<Result<SessionDto>>;
  /** Complete saved tab permutation, including closed tabs. */
  reorderTabs(input: { sessionId: Id; tabIds: Id[] }): Promise<Result<SessionDto>>;
  setSessionPinned(input: { sessionId: Id; pinned: boolean }): Promise<Result<SessionDto>>;
  settleSession(input: { sessionId: Id; confirmActive: boolean }): Promise<Result<SessionDto>>;
  unsettleSession(input: { sessionId: Id }): Promise<Result<SessionDto>>;
  deleteSession(input: { sessionId: Id }): Promise<Result<{ deleted: true }>>;
  clearSessionError(input: { sessionId: Id }): Promise<Result<SessionDto>>;
  retryTab(input: { tabId: Id; confirmPossibleDuplicate: boolean }): Promise<Result<SessionDto>>;
  saveSettings(input: SaveSettingsInput): Promise<Result<SettingsDto>>;
  setExplorerIntegration(input: { installed: true }): Promise<Result<ExplorerIntegrationDto>>;
  copyText(input: { text: string }): Promise<Result<{ copied: true }>>;
  readClipboardText?(): Promise<Result<{ text: string }>>;
  openSessionFolder(input: { sessionId: Id }): Promise<Result<{ opened: true }>>;
  openFileExplorer?(input: FileLocation): Promise<Result<null>>;
  /** Prevent system and display sleep while Shellfox runs. Not persisted. */
  getKeepAwake?(): Promise<Result<KeepAwakeState>>;
  setKeepAwake?(input: { active: boolean }): Promise<Result<KeepAwakeState>>;
  subscribeKeepAwake?(listener: (state: KeepAwakeState) => void): () => void;
  setSessionEnv(input: { sessionId: Id; env: EnvVar[] }): Promise<Result<SessionDto>>;
  setTerminalEnv(input: { env: EnvVar[] }): Promise<Result<SettingsDto>>;
  setCliIntegration(input: { installed: true }): Promise<Result<CliIntegrationDto>>;
  chooseDirectory(): Promise<Result<{ cwd: string } | null>>;
  listSshProfiles(): Promise<Result<SshProfileDto[]>>;
  /** Names are unique case-insensitively; a clash fails with VALIDATION. Returns the full sorted list. */
  saveSshProfile(input: SshProfileInput): Promise<Result<SshProfileDto[]>>;
  deleteSshProfile(input: { id: Id }): Promise<Result<SshProfileDto[]>>;
  /** Same name (case-insensitive) updates host/port/user/keyFile of the existing profile; new names are added. */
  importPuttySessions(): Promise<Result<SshImportResultDto>>;
  /** Native open-file dialog for a private key (.ppk, OpenSSH). null when cancelled. */
  chooseSshKeyFile(): Promise<Result<{ path: string } | null>>;
  getHomeDirectory(): Promise<Result<{ cwd: string }>>;
  resolveDirectory(input: { path: string }): Promise<Result<{ cwd: string }>>;
  createDirectory?(input: FileLocation): Promise<Result<{ cwd: string }>>;
  completeDirectory(input: { path: string }): Promise<Result<{ matches: string[] }>>;
  getUpdateStatus?(): Promise<Result<UpdateStatusDto>>;
  downloadUpdate?(): Promise<Result<UpdateStatusDto>>;
  installUpdate?(input: { confirmCloseTerminals: true }): Promise<Result<UpdateStatusDto>>;
  subscribe(listener: (event: ChangedEvent) => void): () => void;
}
export const success = <T>(value: T): Result<T> => ({ ok: true, value });
export const failure = (code: ErrorCode, message: string, retryable = false): Result<never> =>
  ({ ok: false, error: { code, message: message.slice(0, 1000), retryable } });
