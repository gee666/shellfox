import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const native = vi.hoisted(() => ({ modules: {} as Record<string, unknown> }));
vi.mock('react-native', () => ({ NativeModules: native.modules, Platform: { OS: 'android' } }));
let updates: typeof import('./native').updates;

const url = 'https://github.com/gee666/shellfox/releases/download/v0.9.0/shellfox-mobile-0.9.0-android.apk';
const release = {
  tag_name: 'v0.9.0', draft: false, prerelease: false,
  assets: [{ name: 'shellfox-mobile-0.9.0-android.apk', size: 123, browser_download_url: url, digest: `sha256:${'ab'.repeat(32)}` }],
};
function module() {
  return {
    getVersion: vi.fn(async () => '0.8.0'), download: vi.fn(async () => null), install: vi.fn(async () => null),
    progress: vi.fn<() => Promise<unknown>>(async () => null),
  };
}

beforeEach(async () => {
  vi.resetModules();
  ({ updates } = await import('./native'));
  delete native.modules.ShellfoxUpdates;
  vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify(release))));
});

afterEach(() => { vi.unstubAllGlobals(); });

describe('ShellfoxUpdates bridge contract', () => {
  it('sends the URL, digest and size to the native module', async () => {
    const bridge = module();
    native.modules.ShellfoxUpdates = bridge;
    await updates.download();
    expect(bridge.download).toHaveBeenCalledExactlyOnceWith(url, 'ab'.repeat(32), 123);
    expect(await updates.install()).toBe(true);
    expect(bridge.install).toHaveBeenCalledExactlyOnceWith(url, 'ab'.repeat(32), 123);
  });
  it('validates progress reported by native code', async () => {
    const bridge = module();
    native.modules.ShellfoxUpdates = bridge;
    expect(await updates.progress()).toBeNull();
    bridge.progress.mockResolvedValueOnce({ received: 5, size: 123 });
    expect(await updates.progress()).toEqual({ received: 5, size: 123 });
    bridge.progress.mockResolvedValueOnce({ received: -1, size: 123 });
    await expect(updates.progress()).rejects.toThrow();
  });
  it('keeps the native rejection code for the UI', async () => {
    const bridge = module();
    bridge.download.mockRejectedValueOnce(Object.assign(new Error('Not enough storage for the update.'), { code: 'DISK_FULL' }));
    native.modules.ShellfoxUpdates = bridge;
    await expect(updates.download()).rejects.toMatchObject({ code: 'DISK_FULL' });
  });
  it('rejects a module without the progress method', async () => {
    const { progress: _, ...old } = module();
    native.modules.ShellfoxUpdates = old;
    await expect(updates.progress()).rejects.toThrow('native module is unavailable');
  });
});
