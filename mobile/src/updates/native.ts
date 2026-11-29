import { NativeModules, Platform } from 'react-native';
import { z } from 'zod';
import { createUpdateClient, type UpdatesBridge } from './client';

const progressSchema = z.object({ received: z.number().nonnegative(), size: z.number().positive() }).nullable();

function nativeModule(): UpdatesBridge {
  const modules: Record<string, unknown> = NativeModules;
  const value = modules.ShellfoxUpdates;
  if (typeof value !== 'object' || value === null ||
      !('getVersion' in value) || typeof value.getVersion !== 'function' ||
      !('download' in value) || typeof value.download !== 'function' ||
      !('install' in value) || typeof value.install !== 'function' ||
      !('progress' in value) || typeof value.progress !== 'function') {
    throw new Error('ShellfoxUpdates native module is unavailable.');
  }
  const getVersion = value.getVersion.bind(value), install = value.install.bind(value),
    download = value.download.bind(value), progress = value.progress.bind(value);
  return {
    async getVersion() { const version: unknown = await getVersion(); return z.string().parse(version); },
    async download(url, sha256, size) { await download(url, sha256, size); },
    async install(url, sha256, size) { await install(url, sha256, size); },
    async progress() { const current: unknown = await progress(); return progressSchema.parse(current ?? null); },
  };
}

// Resolve lazily so unsupported platforms can render without an APK module.
export const updates = createUpdateClient({
  platform: Platform.OS,
  fetch: (...args) => fetch(...args),
  bridge: {
    getVersion: () => nativeModule().getVersion(),
    download: (url, sha256, size) => nativeModule().download(url, sha256, size),
    install: (url, sha256, size) => nativeModule().install(url, sha256, size),
    progress: () => nativeModule().progress(),
  },
});
