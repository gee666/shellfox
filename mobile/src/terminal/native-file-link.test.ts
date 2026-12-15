import { describe, expect, it } from 'vitest';
import { nativeFileLink } from './native-file-link';
import { FILE_LINK_CONTEXT_BYTES, FILE_LINK_CONTEXT_LINES } from '../shared/file-schemas';

describe('native terminal file links', () => {
  const parse = (text: string, terminalHandle = '1') => nativeFileLink({ text, terminalHandle }, '1');
  it('preserves source positions in resolved plaintext and OSC 8 targets', () => {
    expect(parse('C:\\work space\\notes.txt:20:3')).toEqual({ path: 'C:\\work space\\notes.txt', line: 20, column: 3, context: [] });
    expect(parse('file:///tmp/notes.txt#L4C3')).toEqual({ path: '/tmp/notes.txt', line: 4, column: 3, context: [] });
  });
  it('rejects remote file authorities, non-file schemes and stale views', () => {
    expect(parse('file://other/tmp/notes.txt')).toBeNull();
    expect(parse('https://example.org/notes.txt')).toBeNull();
    expect(parse('./notes.txt', '2')).toBeNull();
    expect(parse('a'.repeat(8193))).toBeNull();
    expect(parse('\nnotes.txt')).toBeNull();
  });
  it('sends the lines after the target as nearest-first context without blanks or control characters', () => {
    expect(parse('render/audio.mp3:3\r\nSaved audio.mp3   \n\n   \nDirectory: out/render/\tdone\x1b')).toEqual({
      path: 'render/audio.mp3', line: 3, context: ['Saved audio.mp3', 'Directory: out/render/ done'],
    });
  });
  it('keeps context within the host line and byte limits', () => {
    const lines = parse(['a.md', ...Array.from({ length: 100 }, (_, i) => `line ${i}`)].join('\n'))?.context;
    expect(lines).toHaveLength(FILE_LINK_CONTEXT_LINES); expect(lines?.[0]).toBe('line 0');
    const wide = '雪'.repeat(1000);
    const capped = parse(['a.md', wide, wide, wide].join('\n'))?.context ?? [];
    expect(capped).toEqual([wide, wide]); expect(new TextEncoder().encode(capped.join('')).byteLength).toBeLessThanOrEqual(FILE_LINK_CONTEXT_BYTES);
  });
});
