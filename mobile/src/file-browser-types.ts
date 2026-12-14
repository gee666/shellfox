export type { FileApi, FileList as BrowserDirectory, FileRead as BrowserFile } from './shared/file-contracts';
export type { TerminalFileTarget as FileOpenRequest } from './shared/terminal-file-links';
export type FileViewMode = 'read' | 'edit' | 'code';
