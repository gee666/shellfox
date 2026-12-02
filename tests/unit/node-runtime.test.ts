import { expect, it } from 'vitest';
import { requireFixedLibuv } from '../config/node-runtime';

it('refuses Windows runtimes whose libuv crashes loopback connects', () => {
  expect(() => requireFixedLibuv('win32', '1.51.0', 'v24.15.0')).toThrow('Node v24.15.0 bundles libuv 1.51.0');
  expect(() => requireFixedLibuv('win32', '1.52.0', 'v24.15.9')).toThrow('libuv#5106');
  for (const uv of ['1.52.1', '1.53.0', '2.0.0']) expect(() => requireFixedLibuv('win32', uv, 'v24.22.1')).not.toThrow();
  expect(() => requireFixedLibuv('linux', '1.51.0', 'v24.15.0')).not.toThrow();
});
