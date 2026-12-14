import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { test } from 'node:test';
const root = fileURLToPath(new URL('../', import.meta.url));
const read = relative => readFileSync(path.join(root, relative), 'utf8');

test('native fox retains the original artwork', () => {
  const native = read('crates/shellfox-desktop/src/brand.rs').split('const FOX: &str = r#"')[1].split('"#;')[0];
  assert.equal(createHash('sha256').update(native.replaceAll('\r\n', '\n')).digest('hex'),
    '4120cfd7715d46f34257322510141f227037313a850af97e1b05aae4b75030f5');
});

test('native app icons have distinct paths and consistent stroke geometry', () => {
  const paths = new Set();
  for (const name of ['plus', 'settings', 'close', 'chevron', 'eye', 'eye-off', 'folder', 'folder-terminal', 'pin', 'copy', 'settle', 'unsettle', 'monitor', 'server', 'more', 'edit', 'connect', 'disconnect', 'check', 'shield']) {
    const svg = read(`crates/shellfox-desktop/assets/icons/${name}.svg`);
    const geometry = /<path d="([^"]+)"/.exec(svg)?.[1];
    assert.ok(geometry && !paths.has(geometry), name);
    paths.add(geometry);
    assert.ok(svg.includes('viewBox="0 0 16 16"'), name);
    assert.ok(svg.includes('stroke-width="1.25"'), name);
    assert.ok(svg.includes('stroke-linecap="round"'), name);
    assert.ok(svg.includes('stroke-linejoin="round"'), name);
  }
});
