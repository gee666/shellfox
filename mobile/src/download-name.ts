// Host-supplied names can carry characters that reorder or hide text, so
// "evil\u202Egnp.exe" reads as "evilexe.png". Shown and saved names drop them.
const HIDDEN_CHARS = '\u061C\u180E\u200B-\u200F\u202A-\u202E\u2060-\u2069\uFEFF';
const HIDDEN = new RegExp(`[${HIDDEN_CHARS}]`, 'g');
const CONTROL = /[\x00-\x1f\x7f-\x9f]/g;
const UNSAFE = new RegExp(`[\\x00-\\x1f\\x7f-\\x9f/\\\\${HIDDEN_CHARS}]`);
const MAX_NAME_BYTES = 255;
const MAX_KEPT_EXTENSION = 32;
// Extensions whose MIME type MediaStore accepts without renaming the file.
const TYPES: Record<string, string> = {
  txt: 'text/plain', html: 'text/html', htm: 'text/html', css: 'text/css', csv: 'text/csv', json: 'application/json',
  pdf: 'application/pdf', zip: 'application/zip', png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg',
  gif: 'image/gif', webp: 'image/webp', mp3: 'audio/mpeg', mp4: 'video/mp4',
};

/** True for names the native download modules must refuse: separators, controls, hidden characters. */
export function unsafeDownloadName(name: string): boolean { return UNSAFE.test(name); }

export function remoteFileName(path: string): string { return path.split(/[\\/]/).at(-1) || 'download'; }

/** A host file name as shown in listings and titles. */
export function visibleFileName(name: string): string { return name.replace(HIDDEN, '').replace(CONTROL, ''); }

/** Refuses a transfer reply that names a different file than the one the user tapped. */
export function checkDownloadReply(requested: string, replied: string): void {
  const want = remoteFileName(requested), got = remoteFileName(replied);
  if (want !== got && want.toLowerCase() !== got.toLowerCase()) {
    throw new Error(`The host returned a different file (${visibleFileName(got)}) than the one requested.`);
  }
}

/** The saved name: from the tapped path, without hidden characters, at most 255 UTF-8 bytes. */
export function downloadFileName(path: string): string {
  const name = remoteFileName(path).replace(HIDDEN, '').replace(CONTROL, '_').replace(/[/\\]/g, '_')
    .replace(/^[. ]+|[. ]+$/g, '');
  return shorten(name || 'download');
}

/** MIME type from the saved name's extension, never from the host. */
export function downloadMimeType(fileName: string): string {
  const dot = fileName.lastIndexOf('.');
  return (dot > 0 && TYPES[fileName.slice(dot + 1).toLowerCase()]) || 'application/octet-stream';
}

function utf8Bytes(value: string): number {
  let bytes = 0;
  for (const ch of value) { const code = ch.codePointAt(0) ?? 0; bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4; }
  return bytes;
}

function shorten(name: string): string {
  if (utf8Bytes(name) <= MAX_NAME_BYTES) return name;
  const dot = name.lastIndexOf('.');
  const extension = dot > 0 && utf8Bytes(name.slice(dot)) <= MAX_KEPT_EXTENSION ? name.slice(dot) : '';
  let stem = '', budget = MAX_NAME_BYTES - utf8Bytes(extension);
  for (const ch of extension ? name.slice(0, dot) : name) {
    budget -= utf8Bytes(ch);
    if (budget < 0) break;
    stem += ch;
  }
  return stem.replace(/[. ]+$/, '') + extension;
}
