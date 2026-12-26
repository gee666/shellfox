import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { failure, success } from '../shared/contracts';
import { FILE_TEXT_BYTES } from '../shared/file-schemas';
import { FILE_CHUNK_BYTES } from '../shared/file-transfer-schemas';
import { RemoteClient } from './client';
import { flush, ids, TestTransport } from './test-fixtures';

let transport: TestTransport;
let client: RemoteClient;
beforeEach(async () => {
  vi.useFakeTimers(); transport = new TestTransport();
  client = new RemoteClient('host-1', transport, { createClientId: () => ids.client });
  client.connect(); await flush();
});
afterEach(() => { client.stop(); vi.useRealTimers(); });
const location = { sessionId: ids.session, tabId: ids.tab, path: './test.txt' };
const revision = 'a'.repeat(64), transferId = '20000000-0000-4000-8000-000000000001';
it('streams mobile file previews and edits through the paired host with shared validation', async () => {
  let read = 'test', size = 0;
  transport.operation = async body => {
    const { method, payload } = JSON.parse(body);
    if (method === 'listFiles') return JSON.stringify(success({ path: '/work', parentPath: '/', entries: [], truncated: false }));
    if (method === 'beginFileRead') {
      read = payload.assetPath ? 'a' : 'test';
      return JSON.stringify(success({ transferId, path: '/work/test.txt', size: read.length, revision, kind: 'text', mimeType: payload.assetPath ? 'text/css' : 'text/plain', chunkBytes: FILE_CHUNK_BYTES }));
    }
    if (method === 'readFileChunk') return JSON.stringify(success({ offset: read.length, data: Buffer.from(read).toString('base64'), eof: true }));
    if (method === 'beginFileWrite') { size = payload.size; return JSON.stringify(success({ transferId, chunkBytes: FILE_CHUNK_BYTES })); }
    if (method === 'writeFileChunk') return JSON.stringify(success({ offset: payload.offset + Buffer.from(payload.data, 'base64').length }));
    if (method === 'finishFileWrite') return JSON.stringify(success({ path: '/work/test.txt', size, revision }));
    return JSON.stringify(success({ cancelled: true }));
  };
  expect(await client.files.list(location)).toMatchObject({ ok: true });
  expect(await client.files.read(location)).toMatchObject({ ok: true, value: { text: 'test' } });
  expect(await client.files.write({ ...location, text: 'saved', revision })).toMatchObject({ ok: true });
  expect(await client.files.readAsset({ ...location, assetPath: 'styles.css' })).toMatchObject({ ok: true });
  expect(await client.files.writeImage({ ...location, dataUrl: 'data:image/png;base64,YQ==', revision })).toMatchObject({ ok: true });
  const requests = transport.calls('/v1/request').map(body => JSON.parse(body));
  const methods = requests.map(({ method }) => method);
  expect(methods).toContain('beginFileRead'); expect(methods).toContain('writeFileChunk');
  expect(methods).not.toContain('readFile'); expect(methods).not.toContain('writeImageFile');
  const starts = requests.filter(({ method }) => ['listFiles', 'beginFileRead', 'beginFileWrite'].includes(method));
  expect(starts).toHaveLength(5);
  for (const { payload } of starts) expect(payload).toMatchObject(location);
});
it('keeps host conflicts visible and rejects oversized/invalid edits before sending', async () => {
  transport.operation = async () => JSON.stringify(failure('FILE_CONFLICT', 'Changed on host. Reload first.'));
  expect(await client.files.write({ ...location, text: 'saved', revision })).toMatchObject({ ok: false, error: { code: 'FILE_CONFLICT' } });
  expect(await client.files.write({ ...location, text: '\0', revision })).toMatchObject({ ok: false, error: { code: 'VALIDATION' } });
  expect(await client.files.write({ ...location, text: 'x'.repeat(FILE_TEXT_BYTES + 1), revision })).toMatchObject({ ok: false, error: { code: 'VALIDATION' } });
  expect(await client.files.read({ ...location, path: 'file:///etc/passwd' })).toMatchObject({ ok: false, error: { code: 'VALIDATION' } });
  expect(transport.calls('/v1/request')).toHaveLength(1);
  expect(client.getState().status).toBe('connected');
});
it('keeps its view after a guest file permission denial', async () => {
  transport.operation = async () => JSON.stringify(failure('ACCESS_DENIED', 'The path belongs to another distribution.'));
  expect(await client.files.list(location)).toMatchObject({ ok: false, error: { code: 'ACCESS_DENIED' } });
  expect(client.getState().status).toBe('connected');
  transport.operation = async () => JSON.stringify(success({ path: '/work', parentPath: '/', entries: [], truncated: false }));
  expect(await client.files.list({ ...location, path: '.' })).toMatchObject({ ok: true });
});
it('collects every page of a large folder from the resolved path', async () => {
  const entry = (name: string) => ({ name, path: `/work/${name}`, kind: 'file' });
  transport.operation = async body => {
    const { payload } = JSON.parse(body);
    // b moved up when a file appeared between the pages.
    return JSON.stringify(success({ path: '/work', parentPath: '/', entries: payload.offset ? [entry('b'), entry('c')] : [entry('a'), entry('b')], truncated: !payload.offset }));
  };
  const listed = await client.files.list({ ...location, path: '.' });
  expect(listed).toMatchObject({ ok: true, value: { truncated: false } });
  expect(listed.ok && listed.value.entries.map(({ name }) => name)).toEqual(['a', 'b', 'c']);
  expect(transport.calls('/v1/request').map(body => JSON.parse(body).payload)).toEqual([{ ...location, path: '.' }, { ...location, path: '/work', offset: 2 }]);
});
it('keeps the first page from a host without paging but reports other failures', async () => {
  let refusal = failure('VALIDATION', 'Invalid request.');
  transport.operation = async body => JSON.stringify(JSON.parse(body).payload.offset ? refusal
    : success({ path: '/work', parentPath: '/', entries: [{ name: 'a', path: '/work/a', kind: 'file' }], truncated: true }));
  expect(await client.files.list(location)).toMatchObject({ ok: true, value: { truncated: true, entries: [{ name: 'a' }] } });
  refusal = failure('NOT_FOUND', 'The folder is gone.');
  expect(await client.files.list(location)).toMatchObject({ ok: false, error: { code: 'NOT_FOUND' } });
});
it('resolves terminal links through the host and keeps its view when one is denied', async () => {
  const request = { ...location, path: 'audio.mp3', context: ['Directory: out/render/'] };
  transport.operation = async () => JSON.stringify(success({ kind: 'found', path: '/work/out/render/audio.mp3' }));
  expect(await client.files.resolveLink?.(request)).toEqual(success({ kind: 'found', path: '/work/out/render/audio.mp3' }));
  expect(JSON.parse(transport.calls('/v1/request')[0]!)).toMatchObject({ method: 'resolveFileLink', payload: request });
  transport.operation = async () => JSON.stringify(failure('ACCESS_DENIED', 'View only.'));
  expect(await client.files.resolveLink?.(request)).toMatchObject({ ok: false, error: { code: 'ACCESS_DENIED' } });
  expect(client.getState().status).toBe('connected');
});
it('opens the host home without a running session', async () => {
  transport.operation = async () => JSON.stringify(success({ path: '/home/host', parentPath: '/home', entries: [], truncated: false }));
  expect(await client.files.list({ path: '~' })).toMatchObject({ ok: true });
  expect(JSON.parse(transport.calls('/v1/request')[0]).payload).toEqual({ path: '~' });
});
it('refuses an image preview whose content is not the declared type or is too large', async () => {
  const pngHeader = (side: number) => Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13]), Buffer.from('IHDR'), Buffer.from([side >>> 24, (side >>> 16) & 255, (side >>> 8) & 255, side & 255]), Buffer.from([0, 0, 0, 1, 8, 6, 0, 0, 0])]);
  const replies: Array<{ mimeType: string; body: Buffer }> = [
    { mimeType: 'image/png', body: Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"><image href="file:///etc/passwd"/></svg>') },
    { mimeType: 'image/png', body: pngHeader(40000) },
    { mimeType: 'image/png', body: pngHeader(16) },
  ];
  let reply = replies[0]!;
  transport.operation = async body => {
    const { method } = JSON.parse(body);
    if (method === 'beginFileRead') return JSON.stringify(success({ transferId, path: '/work/a.png', size: reply.body.length, revision, kind: 'image', mimeType: reply.mimeType, chunkBytes: FILE_CHUNK_BYTES }));
    if (method === 'readFileChunk') return JSON.stringify(success({ offset: reply.body.length, data: reply.body.toString('base64'), eof: true }));
    return JSON.stringify(success({ cancelled: true }));
  };
  const image = { ...location, path: '/work/a.png' };
  expect(await client.files.read(image)).toMatchObject({ ok: false, error: { code: 'UNSUPPORTED', message: expect.stringContaining('declared type') } });
  reply = replies[1]!;
  expect(await client.files.read(image)).toMatchObject({ ok: false, error: { message: expect.stringContaining('too large') } });
  reply = replies[2]!;
  expect(await client.files.read(image)).toMatchObject({ ok: true, value: { kind: 'image', mimeType: 'image/png' } });
  reply = { mimeType: 'image/gif', body: pngHeader(16) };
  expect(await client.files.readAsset({ ...image, assetPath: 'b.gif' })).toMatchObject({ ok: false });
});
