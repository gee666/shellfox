import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
test('icons exist with the expected PNG dimensions and container formats', () => {
  for (const size of [16, 24, 32, 48, 64, 128, 256, 512, 1024]) {
    const png = readFileSync(`resources/icon/${size === 1024 ? 'icon' : `icon-${size}`}.png`);
    assert.equal(png.subarray(1, 4).toString(), 'PNG');
    assert.equal(png.readUInt32BE(16), size);
    assert.equal(png.readUInt32BE(20), size);
    assert.equal(png[25], 6); // RGBA
  }
  const ico = readFileSync('resources/icon/icon.ico');
  assert.equal(ico.readUInt16LE(2), 1);
  assert.equal(ico.readUInt16LE(4), 7);
  const sizes = [];
  for (let i = 0; i < 7; i++) {
    const entry = 6 + i * 16;
    sizes.push(ico[entry] || 256);
    if (!ico[entry]) assert.equal(ico.subarray(ico.readUInt32LE(entry + 12) + 1, ico.readUInt32LE(entry + 12) + 4).toString(), 'PNG');
  }
  assert.deepEqual(sizes, [16, 24, 32, 48, 64, 128, 256]);
  const icns = readFileSync('resources/icon/icon.icns');
  assert.equal(icns.subarray(0, 4).toString(), 'icns');
  assert.equal(icns.readUInt32BE(4), icns.length);
  for (let offset = 8; offset < icns.length;) {
    const length = icns.readUInt32BE(offset + 4);
    assert.ok(length > 8 && offset + length <= icns.length);
    assert.equal(icns.subarray(offset + 9, offset + 12).toString(), 'PNG');
    offset += length;
  }
});
