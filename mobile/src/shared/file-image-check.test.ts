import { describe, expect, it } from 'vitest';
import { PREVIEW_IMAGE_MAX_SIDE, previewImageProblem } from './file-image-check';

const bytes = (...parts: (number[] | string)[]) => Uint8Array.from(parts.flatMap(part => typeof part === 'string' ? [...part].map(char => char.charCodeAt(0)) : part));
const be32 = (value: number) => [value >>> 24, (value >>> 16) & 255, (value >>> 8) & 255, value & 255];
const le16 = (value: number) => [value & 255, value >>> 8];
const le24 = (value: number) => [value & 255, (value >>> 8) & 255, value >>> 16];
const png = (width: number, height: number) => bytes([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], be32(13), 'IHDR', be32(width), be32(height), [8, 6, 0, 0, 0]);
const jpeg = (width: number, height: number) => bytes([0xff, 0xd8, 0xff, 0xe0], [0, 4, 0, 0], [0xff, 0xc0, 0, 11, 8], [height >>> 8, height & 255, width >>> 8, width & 255], [3, 0, 0]);
const gif = (width: number, height: number) => bytes('GIF89a', le16(width), le16(height), [0, 0, 0]);
const webp = (fourcc: string, size: number[]) => bytes('RIFF', [0, 0, 0, 0], 'WEBP', fourcc, [0, 0, 0, 0], size, new Array(16).fill(0));
const ico = (embedded: Uint8Array) => bytes([0, 0, 1, 0, 1, 0], [0, 0, 0, 0, 1, 0, 32, 0], [embedded.length, 0, 0, 0], [22, 0, 0, 0], [...embedded]);
const avif = (width: number, height: number) => bytes(be32(20), 'ftypavif', [0, 0, 0, 0], 'mif1', be32(20), 'ispe', [0, 0, 0, 0], be32(width), be32(height));

describe('preview image check', () => {
  it('accepts each allowed type whose content matches', () => {
    expect(previewImageProblem('image/png', png(640, 480))).toBeNull();
    expect(previewImageProblem('image/jpeg', jpeg(640, 480))).toBeNull();
    expect(previewImageProblem('image/gif', gif(64, 64))).toBeNull();
    expect(previewImageProblem('image/webp', webp('VP8X', [0, 0, 0, 0, ...le24(639), ...le24(479)]))).toBeNull();
    expect(previewImageProblem('image/webp', webp('VP8L', []))).toBeNull();
    expect(previewImageProblem('image/x-icon', ico(png(32, 32)))).toBeNull();
    expect(previewImageProblem('image/avif', avif(640, 480))).toBeNull();
  });
  it('refuses a declared type that the content does not match, and SVG', () => {
    expect(previewImageProblem('image/png', jpeg(10, 10))).toMatch('declared type');
    expect(previewImageProblem('image/jpeg', bytes('<svg xmlns="http://www.w3.org/2000/svg"/>'))).toMatch('declared type');
    expect(previewImageProblem('image/svg+xml', bytes('<svg/>'))).toMatch('cannot be previewed');
    expect(previewImageProblem('image/bmp', bytes('BM'))).toMatch('cannot be previewed');
    expect(previewImageProblem('image/png', png(0, 10))).toMatch('declared type');
    expect(previewImageProblem('image/avif', bytes(be32(16), 'ftypheic', [0, 0, 0, 0]))).toMatch('declared type');
  });
  it('refuses images whose header asks for too many pixels', () => {
    expect(previewImageProblem('image/png', png(PREVIEW_IMAGE_MAX_SIDE + 1, 1))).toMatch('too large');
    expect(previewImageProblem('image/png', png(8000, 8000))).toMatch('too large');
    expect(previewImageProblem('image/jpeg', jpeg(65535, 65535))).toMatch('too large');
    expect(previewImageProblem('image/gif', gif(65535, 65535))).toMatch('too large');
    expect(previewImageProblem('image/webp', webp('VP8X', [0, 0, 0, 0, ...le24(30000), ...le24(30000)]))).toMatch('too large');
    // The ICO directory caps entries at 256 px; an embedded PNG can claim more.
    expect(previewImageProblem('image/x-icon', ico(png(40000, 40000)))).toMatch('too large');
    expect(previewImageProblem('image/avif', avif(20000, 20000))).toMatch('too large');
  });
});
