import { z } from 'zod';
import { fileTransferRequestSchemas, fileTransferValueSchemas } from './file-transfer-schemas';
import { fileLocationSchema, fileWriteSchema, fileImageWriteSchema, fileAssetRequestSchema, fileListSchema, fileReadSchema, fileWriteResultSchema, fileAssetSchema } from './file-schemas';
import { sshProfileInputSchema, sshProfileDtoSchema } from './ssh-schemas';
import { parseWslUnc } from './wsl-path';
import { tabStatSchema } from './process-stats-schemas';
export const idSchema = z.string().uuid();
export const adapterSchema = z.enum(['windows-terminal', 'gnome-terminal', 'embedded-pty']);
export const shellIdSchema = z.enum(['pwsh', 'windows-powershell', 'bash', 'login-shell', 'wsl']);
export const profileIdSchema = z.string().min(1).max(200).refine(s => !/[\u0000-\u001f\u007f]/.test(s));
const utf8Size = (s: string) => new TextEncoder().encode(s).byteLength;
const isWebUrl = (s: string) => { try { const url = new URL(s); return (url.protocol === 'http:' || url.protocol === 'https:') && !!url.hostname; } catch { return false; } };
export const timestampSchema = z.iso.datetime({ offset: false });
const text = (max: number) => z.string().max(max).refine(s => !/[\u0000-\u001f\u007f]/.test(s), 'Control characters are not allowed');
export const titleSchema = text(200).min(1).refine(s => s.trim().length > 0);
export const isWslUncPath = (s: string) => parseWslUnc(s) !== null;
export const pathSchema = text(32767).min(1).refine(s => isWslUncPath(s) || (/^[A-Za-z]:[\\/]/.test(s) || /^\/(?!\/)/.test(s)) && !/^[/\\]{2}/.test(s) && !s.includes('://'), 'Expected an absolute local path');
export const statusSchema = z.enum(['waiting', 'error', 'running', 'unknown', 'settled']);
export const tabStatusSchema = z.enum(['waiting', 'error', 'running', 'unknown']);
export const lifecycleSchema = z.enum(['launching', 'open', 'closed', 'launch-uncertain']);
export const errorSchema = z.object({ code: z.enum(['VALIDATION', 'NOT_FOUND', 'UNSUPPORTED', 'DEPENDENCY_MISSING', 'LAUNCH_FAILED', 'REGISTRATION_TIMEOUT', 'TARGET_LOST', 'TARGET_AMBIGUOUS', 'FOCUS_DENIED', 'MONITOR_UNAVAILABLE', 'NATIVE_UNAVAILABLE', 'AUTH_FAILED', 'APPROVAL_REQUIRED', 'ACCESS_DENIED', 'TERMINAL_CONTROL_REQUIRED', 'SETTLE_CONFIRM_REQUIRED', 'RETRY_CONFIRM_REQUIRED', 'STORAGE_FAILED', 'FILE_CONFLICT', 'INTERNAL']), message: text(1000).min(1), retryable: z.boolean() }).strict();
export const resultSchema = <T extends z.ZodType>(value: T) => z.discriminatedUnion('ok', [z.object({ ok: z.literal(true), value }).strict(), z.object({ ok: z.literal(false), error: errorSchema }).strict()]);
const count = z.number().int().min(0).max(1000000);
export const capabilitiesSchema = z.object({ createWindow: z.boolean(), addTab: z.boolean(), focusWindow: z.boolean(), activateTab: z.boolean(), splitPane: z.literal(false), attachExisting: z.literal(false), closeTerminal: z.boolean(), commandExitStatus: z.literal(false), processTracking: z.boolean(), explorerContextMenu: z.boolean(), embeddedTerminal: z.boolean().optional(), terminalLifetime: z.enum(['app-owned', 'external-legacy']).optional(), shellSurvival: z.boolean().optional() }).strict();
const processRuleIdSchema = z.union([idSchema, z.string().max(120).regex(/^custom-[a-z0-9][a-z0-9-]*-[a-z0-9]+$/)]);
export const processRuleSchema = z.object({ id: processRuleIdSchema, label: titleSchema, enabled: z.boolean(), executableBasenames: z.array(text(260).min(1).refine(s => s.trim().length > 0 && !/[\\/:]/.test(s))).max(30), processNames: z.array(text(260).min(1).refine(s => s.trim().length > 0 && !/[\\/:]/.test(s))).max(30).optional(), executablePaths: z.array(pathSchema.max(32760)).max(30), scriptPathSuffixes: z.array(text(4096).min(1).refine(s => s.trim().length > 0 && !s.split(/[\\/]/).some(component => component === '.' || component === '..'), 'Script suffixes must contain path components, not traversal')).max(30) }).strict().refine(r => r.executableBasenames.length + r.executablePaths.length > 0);
export const probeSchema = z.object({ platform: text(100), arch: text(100), adapterId: adapterSchema, available: z.boolean(), python: z.object({ detected: pathSchema.nullable(), usable: z.boolean(), reason: text(1000).nullable() }).strict().optional(), terminalVersion: text(100).nullable(), capabilities: capabilitiesSchema, shells: z.array(z.object({ id: shellIdSchema, executable: pathSchema, available: z.boolean(), reason: text(1000).nullable() }).strict()).max(100), reasons: z.array(text(1000)).max(100) }).strict();
export const explorerSchema = z.object({ supported: z.boolean(), installed: z.boolean(), folderItemInstalled: z.boolean(), backgroundInstalled: z.boolean(), reason: text(1000).nullable() }).strict();
// Keep previously legal stored data readable so the editor can report and repair it.
// New writes and PTY/WSL transport use the stricter, single-line schema below.
export const storedEnvVarSchema = z.object({ name: z.string().trim().min(1).max(256).refine(s => !/[=\u0000]/.test(s)), value: z.string().max(32767).refine(s => !s.includes('\u0000')) }).strict();
export const envVarSchema = z.object({ name: z.string().trim().min(1).max(256).refine(s => !/[=:\/\s\u0000]/u.test(s), 'Names cannot contain whitespace, =, :, / or NUL'), value: z.string().max(32767).refine(s => !/[\r\n\u0000]/.test(s), 'Values must be single-line with no CR, LF or NUL') }).strict();
export const envVarsSchemaFor = (windows: boolean) => z.array(envVarSchema).max(200).refine(vars => new Set(vars.map(v => windows ? v.name.toLowerCase() : v.name)).size === vars.length, 'Duplicate environment variable names');
// Reads can describe another OS. Case-insensitive uniqueness belongs to host-side writes.
export const storedEnvVarsSchema = z.array(storedEnvVarSchema).max(200).refine(vars => new Set(vars.map(v => v.name)).size === vars.length, 'Duplicate environment variable names');
const runtimeProcess: unknown = Reflect.get(globalThis, 'process');
const windowsEnvironment = typeof runtimeProcess !== 'object' || runtimeProcess === null || Reflect.get(runtimeProcess, 'platform') === 'win32';
export const envVarsSchema = envVarsSchemaFor(windowsEnvironment);
// Settings may be read by a client on another OS. Only writes use the host case policy.
export const settingsSchema = z.object({ version: z.literal(1), terminalEnv: envVarsSchemaFor(false).default([]), autoUpdate: z.boolean().default(true), pythonPath: pathSchema.nullable().default(null), accentColor: z.string().regex(/^#[0-9a-fA-F]{6}$/), backgroundColor: z.string().regex(/^#[0-9a-fA-F]{6}$/).default('#111016'), adapterId: adapterSchema, shellId: shellIdSchema, shellExecutable: pathSchema.nullable(), terminalProfileId: profileIdSchema.nullable().optional(), processRules: z.array(processRuleSchema).max(100).refine(r => new Set(r.map(x => x.id)).size === r.length), historyPageSize: z.number().int().min(1).max(100).default(10), sessionSettleHours: z.number().min(1).max(87600).default(24), sessionDeleteHours: z.number().min(1).max(87600).default(720), uploadDeleteHours: z.number().int().min(0).max(720).default(24) }).strict();
export const cliIntegrationSchema = z.object({ supported: z.boolean(), installed: z.boolean(), command: z.enum(['shellfox', 'shellfox start <path>']), reason: text(1000).nullable() }).strict();
export const tabSchema = z.object({ id: idSchema, sessionId: idSchema, title: titleSchema, cwd: pathSchema, ordinal: count, createdAt: timestampSchema, lifecycle: lifecycleSchema, status: tabStatusSchema, agents: count, monitoringReason: text(1000).nullable(), error: errorSchema.nullable(), generation: idSchema.optional(), terminalKind: z.enum(['embedded', 'external-legacy']).optional(), profileId: profileIdSchema.nullable().optional(), exitCode: z.number().int().nullable().optional() }).strict();
export const sessionWindowSchema = z.object({ state: z.enum(['alive', 'closed', 'unknown', 'opening', 'launch-uncertain', 'unsupported']), canReopen: z.boolean(), canRegister: z.boolean(), reason: text(1000) }).strict();
export const registrationGuideSchema = z.object({ command: text(65536).min(1), expiresAt: timestampSchema, titleMarker: text(200), instructions: text(1000) }).strict();
export const sessionSchema = z.object({ id: idSchema, title: titleSchema, cwd: pathSchema, adapterId: adapterSchema, shellId: shellIdSchema, createdAt: timestampSchema, updatedAt: timestampSchema, settledAt: timestampSchema.nullable(), pinnedAt: timestampSchema.nullable(), status: statusSchema, activityStatus: tabStatusSchema, counts: z.object({ running: count, waiting: count, unknown: count, error: count, closed: count, agents: count }).strict(), tabs: z.array(tabSchema).max(1000), env: storedEnvVarsSchema.default([]), window: sessionWindowSchema.optional(), canFocus: z.boolean(), canAddTab: z.boolean(), controlReason: text(1000).nullable(), error: errorSchema.nullable(), terminalLifetime: z.enum(['app-owned', 'external-legacy']).optional(), shellSurvival: z.boolean().optional() }).strict();
export const snapshotSchema = z.object({ revision: z.number().int().min(0).max(Number.MAX_SAFE_INTEGER), sessions: z.array(sessionSchema).max(10000), settings: settingsSchema, probe: probeSchema, explorer: explorerSchema, cli: cliIntegrationSchema }).strict();
export const changedEventSchema = z.object({ revision: z.number().int().min(0).max(Number.MAX_SAFE_INTEGER), reason: z.enum(['sessions', 'settings', 'native']), selectSessionId: idSchema.optional() }).strict();
export const keepAwakeStateSchema = z.object({ active: z.boolean() }).strict();
export const processIdentitySchema = z.object({ pid: z.number().int().min(1).max(4294967295), startTime: z.string().regex(/^\d{1,80}$/) }).strict();
export const registrationSchema = z.object({ sessionId: idSchema, tabId: idSchema, operationId: idSchema, shell: processIdentitySchema, shellExecutable: pathSchema, cwd: pathSchema, registeredAt: timestampSchema }).strict();
export const windowTargetSchema = z.object({ kind: z.literal('windows-terminal'), windowName: text(100).min(1), hwnd: z.string().regex(/^\d{1,20}$/), owner: processIdentitySchema, sessionId: idSchema, markerPrefix: text(200).min(1), verification: z.literal('native-title') }).strict();
export const launchReceiptSchema = z.object({ operationId: idSchema, dispatch: z.literal('started'), target: windowTargetSchema.nullable() }).strict();
export const observationSchema = z.object({ sessionId: idSchema, tabId: idSchema, observedAt: timestampSchema, root: z.enum(['alive', 'exited', 'unavailable']), health: z.enum(['healthy', 'unknown']), agents: count, reason: text(1000).nullable() }).strict();
export const nativeEventSchema = z.discriminatedUnion('type', [z.object({ type: z.literal('registered'), registration: registrationSchema, target: windowTargetSchema.nullable() }).strict(), z.object({ type: z.literal('observations'), items: z.array(observationSchema).max(1000) }).strict(), z.object({ type: z.literal('target-lost'), sessionId: idSchema, reason: text(1000) }).strict(), z.object({ type: z.literal('operation-error'), sessionId: idSchema, tabId: idSchema, operationId: idSchema, error: errorSchema }).strict(), z.object({ type: z.literal('unavailable'), error: errorSchema }).strict()]);
export const terminalDataSchema = z.object({ type: z.literal('data'), tabId: idSchema, generation: idSchema, sequence: z.number().int().positive().max(Number.MAX_SAFE_INTEGER), data: z.string().min(1).max(16384).refine(s => utf8Size(s) <= 16384) }).strict();
export const terminalBackendEventSchema = z.discriminatedUnion('type', [
  z.object({ type: z.literal('activity'), tabId: idSchema, busy: z.boolean() }).strict(),
  terminalDataSchema,
  z.object({ type: z.literal('exit'), tabId: idSchema, generation: idSchema, exitCode: z.number().int().nullable(), signal: z.number().int().nullable(), lastSequence: z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER) }).strict(),
  z.object({ type: z.literal('error'), tabId: idSchema, generation: idSchema, error: errorSchema }).strict(),
]);
export const controlEpochSchema = z.number().int().positive().max(Number.MAX_SAFE_INTEGER);
export const terminalEventSchema = z.discriminatedUnion('type', [
  z.object({ type: z.literal('settlement'), tabId: idSchema, generation: idSchema, settledAt: timestampSchema.nullable() }).strict(),
  terminalBackendEventSchema.options[0],
  terminalDataSchema.extend({ controlEpoch: controlEpochSchema }),
  terminalBackendEventSchema.options[2].extend({ controlEpoch: controlEpochSchema }),
  terminalBackendEventSchema.options[3].extend({ controlEpoch: controlEpochSchema }),
  z.object({ type: z.literal('control'), tabId: idSchema, generation: idSchema, control: z.enum(['owned', 'blocked']), controlEpoch: controlEpochSchema }).strict(),
]);
export const terminalProfileSchema = z.object({ id: profileIdSchema, label: titleSchema, environment: z.enum(['local', 'wsl']), executable: pathSchema, args: z.array(z.string().max(4096)).max(30), distro: text(200).min(1).nullable(), available: z.boolean(), unavailableReason: text(1000).nullable().optional(), canTerminateDescendants: z.boolean().optional(), elevation: z.literal('administrator').optional() }).strict();
export const terminalProfilesSchema = z.object({ profiles: z.array(terminalProfileSchema).max(100), defaultProfileId: profileIdSchema.nullable(), lifetime: z.literal('app-owned'), shellSurvival: z.literal(false) }).strict();
export const terminalSnapshotSchema = z.object({ tabId: idSchema, sessionId: idSchema, generation: idSchema, firstSequence: z.number().int().positive().max(Number.MAX_SAFE_INTEGER), lastSequence: z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER), chunks: z.array(terminalDataSchema).max(8192), truncated: z.boolean(), snapshot: z.boolean().optional(), state: z.enum(['open', 'closed']), exitCode: z.number().int().nullable(), cols: z.number().int().min(2).max(500), rows: z.number().int().min(2).max(500), lifetime: z.literal('app-owned'), settledAt: timestampSchema.nullable().optional() }).strict().refine(a => a.chunks.reduce((sum, c) => sum + utf8Size(c.data), 0) <= 262144 && a.firstSequence <= a.lastSequence + 1 && a.chunks.every((c,i) => c.tabId === a.tabId && c.generation === a.generation && c.sequence >= a.firstSequence && c.sequence <= a.lastSequence && (!i || c.sequence > a.chunks[i-1].sequence)));
export const terminalAttachmentSchema = z.discriminatedUnion('control', [
  terminalSnapshotSchema.safeExtend({ control: z.literal('owned'), controlEpoch: controlEpochSchema }),
  z.object({ tabId: idSchema, sessionId: idSchema, generation: idSchema, control: z.literal('blocked'), controlEpoch: controlEpochSchema }).strict(),
]);
const terminalIdentity = { tabId: idSchema, generation: idSchema };
const terminalControlIdentity = { ...terminalIdentity, controlEpoch: controlEpochSchema };
const empty = z.object({}).strict();
// Prompt text is not a stored cwd: empty, relative and quoted paths are allowed.
export const directoryPromptPathSchema = text(32767);
export const DIRECTORY_COMPLETION_LIMIT = 100;
export const DIRECTORY_COMPLETION_BYTES = 65536;
const directoryPromptRequest = z.object({ path: directoryPromptPathSchema }).strict();
// Terminal selections can span scrollback; pasted text is bounded by the terminal input limit.
export const CLIPBOARD_COPY_BYTES = 1024 * 1024;
export const CLIPBOARD_PASTE_BYTES = 65536;
const sessionId = z.object({ sessionId: idSchema }).strict();
export const requestSchemas = {
  ...fileTransferRequestSchemas,
  listFiles: fileLocationSchema,
  readFile: fileLocationSchema,
  writeFile: fileWriteSchema,
  writeImageFile: fileImageWriteSchema,
  readFileAsset: fileAssetRequestSchema,
  listSshProfiles: empty,
  saveSshProfile: sshProfileInputSchema,
  deleteSshProfile: z.object({ id: idSchema }).strict(),
  importPuttySessions: empty,
  chooseSshKeyFile: empty,
  getSnapshot: empty,
  getSessionStats: z.object({ sessionId: idSchema.optional() }).strict(),
  setVisibleSessions: z.object({ sessionIds: z.array(idSchema).max(10000).refine(ids => new Set(ids).size === ids.length, 'Duplicate session IDs') }).strict(),
  getHomeDirectory: empty,
  resolveDirectory: directoryPromptRequest,
  createDirectory: directoryPromptRequest.extend({ sessionId: idSchema.optional(), tabId: idSchema.optional() }).refine(value => !value.tabId || !!value.sessionId, 'A tab requires its session identity.'),
  completeDirectory: directoryPromptRequest,
  copyText: z.object({ text: z.string().max(CLIPBOARD_COPY_BYTES).refine(s => utf8Size(s) <= CLIPBOARD_COPY_BYTES) }).strict(),
  readClipboardText: empty,
  getKeepAwake: empty,
  openExternal: z.object({ url: z.string().min(1).max(2048).refine(isWebUrl) }).strict(),
  setKeepAwake: z.object({ active: z.boolean() }).strict(),
  openSessionFolder: sessionId,
  openFileExplorer: fileLocationSchema,
  setSessionEnv: z.object({ sessionId: idSchema, env: envVarsSchema }).strict(),
  setTerminalEnv: z.object({ env: envVarsSchema }).strict(),
  setCliIntegration: z.object({ installed: z.literal(true) }).strict(),
  createSession: z.object({ title: titleSchema.optional(), cwd: pathSchema, requestId: idSchema }).strict(),
  addTab: z.object({ sessionId: idSchema, title: titleSchema.optional(), profileId: profileIdSchema.optional(), cwd: pathSchema.optional() }).strict(),
  getTerminalProfiles: empty,
  attachTerminal: z.object({ tabId: idSchema, afterSequence: z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER).optional(), generation: idSchema.optional() }).strict(),
  takeTerminalControl: z.object(terminalIdentity).strict(),
  // Ctrl+Space is NUL terminal data, not a C string terminator.
  writeTerminal: z.object({ ...terminalControlIdentity, data: z.string().min(1).max(65536).refine(s => utf8Size(s) <= 65536), userInitiated: z.boolean().optional(), settledAt: timestampSchema.nullable().optional() }).strict(),
  resizeTerminal: z.object({ ...terminalControlIdentity, cols: z.number().int().min(2).max(500), rows: z.number().int().min(2).max(500) }).strict(),
  closeTab: z.object(terminalIdentity).strict(),
  renameTab: z.object({ sessionId: idSchema, tabId: idSchema, title: titleSchema }).strict(),
  reorderTabs: z.object({ sessionId: idSchema, tabIds: z.array(idSchema).min(1).max(1000).refine(ids => new Set(ids).size === ids.length, 'Duplicate tab IDs') }).strict(),
  acknowledgeTerminal: z.object({ ...terminalControlIdentity, sequence: z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER) }).strict(),
  detachTerminal: z.object(terminalIdentity).strict(),
  focusSession: sessionId,
  activateSession: sessionId, refreshSessionMembership: sessionId,
  prepareSessionRegistration: z.object({ sessionId: idSchema, shellId: shellIdSchema }).strict(),
  renameSession: z.object({ sessionId: idSchema, title: titleSchema }).strict(),
  setSessionPinned: z.object({ sessionId: idSchema, pinned: z.boolean() }).strict(),
  settleSession: z.object({ sessionId: idSchema, confirmActive: z.boolean() }).strict(),
  unsettleSession: sessionId, deleteSession: sessionId, clearSessionError: sessionId,
  retryTab: z.object({ tabId: idSchema, confirmPossibleDuplicate: z.boolean() }).strict(),
  saveSettings: settingsSchema.extend({ terminalEnv: envVarsSchema.optional() }),
  setExplorerIntegration: z.object({ installed: z.literal(true) }).strict(), chooseDirectory: empty, getUpdateStatus: empty, downloadUpdate: empty,
  installUpdate: z.object({ confirmCloseTerminals: z.literal(true) }).strict(),
} as const;
export type ManagerMethod = keyof typeof requestSchemas;
export const requestEnvelopeSchema = z.object({ version: z.literal(1), method: z.enum(Object.keys(requestSchemas) as [ManagerMethod, ...ManagerMethod[]]), payload: z.unknown() }).strict();
export const updateStatusSchema = z.object({
  current: z.string().max(64), latest: z.string().max(64).nullable(), available: z.boolean(),
  command: z.literal('shellfox update'), url: z.literal('https://github.com/gee666/shellfox/releases'),
  phase: z.enum(['idle', 'downloading', 'ready', 'installing', 'error']).optional(),
  supported: z.boolean().optional(), reason: text(1000).nullable().optional(),
  received: z.number().int().nonnegative().max(768 * 1024 * 1024).optional(),
  total: z.number().int().positive().max(768 * 1024 * 1024).nullable().optional(), error: text(1000).nullable().optional(),
}).strict();
export const responseSchemas = {
  beginFileRead: resultSchema(fileTransferValueSchemas.beginFileRead),
  readFileChunk: resultSchema(fileTransferValueSchemas.readFileChunk),
  beginFileWrite: resultSchema(fileTransferValueSchemas.beginFileWrite),
  writeFileChunk: resultSchema(fileTransferValueSchemas.writeFileChunk),
  finishFileWrite: resultSchema(fileTransferValueSchemas.finishFileWrite),
  cancelFileTransfer: resultSchema(fileTransferValueSchemas.cancelFileTransfer),
  listFiles: resultSchema(fileListSchema),
  readFile: resultSchema(fileReadSchema),
  writeFile: resultSchema(fileWriteResultSchema),
  writeImageFile: resultSchema(fileWriteResultSchema),
  readFileAsset: resultSchema(fileAssetSchema),
  listSshProfiles: resultSchema(z.array(sshProfileDtoSchema)),
  saveSshProfile: resultSchema(z.array(sshProfileDtoSchema)),
  deleteSshProfile: resultSchema(z.array(sshProfileDtoSchema)),
  importPuttySessions: resultSchema(z.object({ profiles: z.array(sshProfileDtoSchema), added: count, updated: count, found: count }).strict()),
  chooseSshKeyFile: resultSchema(z.object({ path: pathSchema }).strict().nullable()),
  setVisibleSessions: resultSchema(z.object({ configured: z.literal(true) }).strict()),
  getHomeDirectory: resultSchema(z.object({ cwd: pathSchema }).strict()),
  resolveDirectory: resultSchema(z.object({ cwd: pathSchema }).strict()),
  createDirectory: resultSchema(z.object({ cwd: pathSchema }).strict()),
  completeDirectory: resultSchema(z.object({ matches: z.array(directoryPromptPathSchema.min(1)).max(DIRECTORY_COMPLETION_LIMIT).refine(matches => matches.reduce((sum, match) => sum + utf8Size(match), 0) <= DIRECTORY_COMPLETION_BYTES) }).strict()),
  copyText: resultSchema(z.object({ copied: z.literal(true) }).strict()),
  readClipboardText: resultSchema(z.object({ text: z.string().max(CLIPBOARD_PASTE_BYTES).refine(s => utf8Size(s) <= CLIPBOARD_PASTE_BYTES) }).strict()),
  openSessionFolder: resultSchema(z.object({ opened: z.literal(true) }).strict()),
  openFileExplorer: resultSchema(z.null()),
  openExternal: resultSchema(z.object({ opened: z.literal(true) }).strict()),
  getKeepAwake: resultSchema(keepAwakeStateSchema),
  setKeepAwake: resultSchema(keepAwakeStateSchema),
  setSessionEnv: resultSchema(sessionSchema),
  setTerminalEnv: resultSchema(settingsSchema),
  setCliIntegration: resultSchema(cliIntegrationSchema),
  getTerminalProfiles: resultSchema(terminalProfilesSchema), attachTerminal: resultSchema(terminalAttachmentSchema),
  takeTerminalControl: resultSchema(z.object({ taken: z.literal(true) }).strict()),
  acknowledgeTerminal: resultSchema(z.object({ acknowledged: z.literal(true) }).strict()), detachTerminal: resultSchema(z.object({ detached: z.literal(true) }).strict()),
  writeTerminal: resultSchema(z.object({ written: z.literal(true) }).strict()), resizeTerminal: resultSchema(z.object({ resized: z.literal(true) }).strict()), closeTab: resultSchema(sessionSchema),
  renameTab: resultSchema(sessionSchema), reorderTabs: resultSchema(sessionSchema),
  activateSession: resultSchema(sessionSchema), refreshSessionMembership: resultSchema(sessionSchema), prepareSessionRegistration: resultSchema(registrationGuideSchema),
  getSessionStats: resultSchema(z.object({ sessions: z.array(sessionSchema.extend({ env: storedEnvVarsSchema.length(0) })).max(10000), tabs: z.array(tabStatSchema).max(64) }).strict()),
  getSnapshot: resultSchema(snapshotSchema), createSession: resultSchema(sessionSchema), addTab: resultSchema(sessionSchema), focusSession: resultSchema(z.object({ focused: z.literal(true) }).strict()), renameSession: resultSchema(sessionSchema), setSessionPinned: resultSchema(sessionSchema), settleSession: resultSchema(sessionSchema), unsettleSession: resultSchema(sessionSchema), deleteSession: resultSchema(z.object({ deleted: z.literal(true) }).strict()), clearSessionError: resultSchema(sessionSchema), retryTab: resultSchema(sessionSchema), saveSettings: resultSchema(settingsSchema), setExplorerIntegration: resultSchema(explorerSchema), chooseDirectory: resultSchema(z.object({ cwd: pathSchema }).strict().nullable()),
  getUpdateStatus: resultSchema(updateStatusSchema),
  downloadUpdate: resultSchema(updateStatusSchema), installUpdate: resultSchema(updateStatusSchema),
} as const;
// Stable descriptive aliases for callers consuming native validation.
export const shellRegistrationSchema = registrationSchema;
export const nativeProbeSchema = probeSchema;
export const explorerIntegrationSchema = explorerSchema;
export const tabObservationSchema = observationSchema;
