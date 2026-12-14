import { defineConfig } from 'vitest/config';
import { requireFixedLibuv } from './tests/config/node-runtime';

requireFixedLibuv();

export default defineConfig({
  cacheDir: 'tmp/build-cache/vitest',
  test: {
    include: ['tests/unit/**/*.test.ts', 'mobile/src/**/*.test.{ts,tsx}'],
    setupFiles: ['tests/unit/setup-app-boundary.ts'],
    environment: 'node',
    maxWorkers: 2,
    server: { deps: { external: ['react-native'] } },
  },
});
