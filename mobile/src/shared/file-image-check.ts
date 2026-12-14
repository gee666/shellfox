// A host chooses the MIME type it declares for a preview. The viewer checks it
// against the file's signature and reads the pixel size from the header, so a
// small file cannot ask the image decoder for gigabytes.
export const PREVIEW_IMAGE_MAX_SIDE = 16384;
/** 64 MiB once decoded to RGBA, below Android's bitmap draw limit. */
export const PREVIEW_IMAGE_MAX_PIXELS = 16 * 1024 * 1024;
const HEADER_SCAN = 64 * 1024;

type Size = { width: number; height: number };
const ascii = (bytes: Uint8Array, at: number, text: string) =>
  bytes.length >= at + text.length && [...text].every((char, index) => bytes[at + index] === char.charCodeAt(0));
const be16 = (b: Uint8Array, at: number) => (b[at]! << 8) | b[at + 1]!;
const be32 = (b: Uint8Array, at: number) => (b[at]! * 0x1000000) + (b[at + 1]! << 16) + (b[at + 2]! << 8) + b[at + 3]!;
const le16 = (b: Uint8Array, at: number) => b[at]! | (b[at + 1]! << 8);
const le24 = (b: Uint8Array, at: number) => le16(b, at) | (b[at + 2]! << 16);
const le32 = (b: Uint8Array, at: number) => le24(b, at) + b[at + 3]! * 0x1000000;

function png(b: Uint8Array): Size | null {
  const signature = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  if (b.length < 24 || signature.some((value, index) => b[index] !== value) || !ascii(b, 12, 'IHDR')) return null;
  return { width: be32(b, 16), height: be32(b, 20) };
}
function jpeg(b: Uint8Array): Size | null {
  if (b[0] !== 0xff || b[1] !== 0xd8 || b[2] !== 0xff) return null;
  let at = 2;
  while (at + 9 < b.length) {
    if (b[at] !== 0xff) return null;
    const marker = b[at + 1]!;
    if (marker === 0xff) { at += 1; continue; }
    if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8)) { at += 2; continue; }
    // Start of frame, excluding DHT (C4), JPG (C8) and DAC (CC).
    if (marker >= 0xc0 && marker <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(marker)) return { height: be16(b, at + 5), width: be16(b, at + 7) };
    at += 2 + be16(b, at + 2);
  }
  return null;
}
function gif(b: Uint8Array): Size | null {
  return (ascii(b, 0, 'GIF87a') || ascii(b, 0, 'GIF89a')) && b.length >= 10 ? { width: le16(b, 6), height: le16(b, 8) } : null;
}
function webp(b: Uint8Array): Size | null {
  if (!ascii(b, 0, 'RIFF') || !ascii(b, 8, 'WEBP') || b.length < 30) return null;
  if (ascii(b, 12, 'VP8 ')) return { width: le16(b, 26) & 0x3fff, height: le16(b, 28) & 0x3fff };
  if (ascii(b, 12, 'VP8L')) return { width: 1 + (le16(b, 21) & 0x3fff), height: 1 + ((le32(b, 21) >>> 14) & 0x3fff) };
  if (ascii(b, 12, 'VP8X')) return { width: 1 + le24(b, 24), height: 1 + le24(b, 27) };
  return null;
}
/** The largest entry; an entry may embed a PNG larger than the 256 px the directory allows. */
function ico(b: Uint8Array): Size | null {
  if (b.length < 6 || le16(b, 0) !== 0 || le16(b, 2) !== 1) return null;
  const count = le16(b, 4);
  if (!count || b.length < 6 + count * 16) return null;
  let size: Size = { width: 0, height: 0 };
  for (let entry = 6; entry < 6 + count * 16; entry += 16) {
    const offset = le32(b, entry + 12), image = b.subarray(offset);
    const embedded = png(image) ?? (image.length >= 12 ? { width: Math.abs(le32(image, 4) | 0), height: Math.abs(le32(image, 8) | 0) / 2 } : null);
    if (!embedded) return null;
    size = { width: Math.max(size.width, embedded.width), height: Math.max(size.height, embedded.height) };
  }
  return size;
}
/** Every image spatial extent ('ispe') in the header; the largest one counts. */
function avif(b: Uint8Array): Size | null {
  if (!ascii(b, 4, 'ftyp')) return null;
  const end = Math.min(b.length, be32(b, 0));
  let brand = false;
  for (let at = 8; at + 4 <= end; at += 4) if (ascii(b, at, 'avif') || ascii(b, at, 'avis')) brand = true;
  if (!brand) return null;
  let width = 0, height = 0;
  const limit = Math.min(b.length, HEADER_SCAN) - 16;
  for (let at = 4; at <= limit; at++) {
    if (!ascii(b, at, 'ispe')) continue;
    width = Math.max(width, be32(b, at + 8)); height = Math.max(height, be32(b, at + 12));
  }
  return width && height ? { width, height } : null;
}
const READERS: Record<string, (bytes: Uint8Array) => Size | null> = {
  'image/png': png, 'image/jpeg': jpeg, 'image/gif': gif, 'image/webp': webp, 'image/x-icon': ico, 'image/avif': avif,
};

/** Why these bytes may not be shown as `mimeType`, or null when they may. */
export function previewImageProblem(mimeType: string, bytes: Uint8Array): string | null {
  const read = READERS[mimeType];
  if (!read) return 'This image type cannot be previewed.';
  const size = read(bytes);
  if (!size?.width || !size.height) return 'The image does not match its declared type.';
  const { width, height } = size;
  if (width > PREVIEW_IMAGE_MAX_SIDE || height > PREVIEW_IMAGE_MAX_SIDE || width * height > PREVIEW_IMAGE_MAX_PIXELS) {
    return 'This image is too large to preview. Use Download.';
  }
  return null;
}
