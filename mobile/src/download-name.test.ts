import { expect, it } from 'vitest';
import { checkDownloadReply, downloadFileName, downloadMimeType, unsafeDownloadName, visibleFileName } from './download-name';

it('hides bidi, invisible and control characters in shown names', () => {
  expect(visibleFileName('evil\u202Egnp.exe')).toBe('evilgnp.exe');
  expect(visibleFileName('a\u2066b\u2069c\u200Bd\u200Fe\u061Cf\uFEFFg\x85h')).toBe('abcdefgh');
  expect(visibleFileName('日本語.md')).toBe('日本語.md');
});
it('names a download after the tapped path, never with hidden characters or leading dots', () => {
  expect(downloadFileName('/srv/notes.txt')).toBe('notes.txt');
  expect(downloadFileName('C:\\srv\\evil\u202Egnp.exe')).toBe('evilgnp.exe');
  expect(downloadFileName('/srv/.env')).toBe('env');
  expect(downloadFileName('/srv/...')).toBe('download');
  expect(downloadFileName('/srv/a\x85b')).toBe('a_b');
  expect(unsafeDownloadName(downloadFileName('/srv/x\u2066\u200B\u200E\u061C\uFEFFy'))).toBe(false);
});
it('caps the name at 255 UTF-8 bytes and keeps a short extension', () => {
  const long = downloadFileName(`/srv/${'é'.repeat(300)}.tar.gz`);
  expect(new TextEncoder().encode(long).length).toBeLessThanOrEqual(255);
  expect(long.endsWith('é.gz')).toBe(true);
  expect(downloadFileName(`/srv/${'a'.repeat(400)}`)).toHaveLength(255);
});
it('refuses a reply for another file but allows a case difference', () => {
  expect(() => checkDownloadReply('/srv/notes.txt', '/srv/NOTES.TXT')).not.toThrow();
  expect(() => checkDownloadReply('/srv/notes.txt', '/srv/notes.txt.lnk')).toThrow('different file');
  expect(() => checkDownloadReply('/srv/a.png', '/srv/a\u202Egnp.exe')).toThrow('different file');
});
it('takes the MIME type from the extension and falls back to a generic type', () => {
  expect(downloadMimeType('report.PDF')).toBe('application/pdf');
  expect(downloadMimeType('installer.apk')).toBe('application/octet-stream');
  expect(downloadMimeType('noext')).toBe('application/octet-stream');
  expect(unsafeDownloadName('a\u202Eb')).toBe(true);
  expect(unsafeDownloadName('a/b')).toBe(true);
  expect(unsafeDownloadName('plain.txt')).toBe(false);
});
