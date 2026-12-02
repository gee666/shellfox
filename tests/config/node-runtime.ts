// libuv before 1.52.1 passes an uninitialized OSVERSIONINFOW to RtlGetVersion on Windows (libuv#5106).
// It overruns the stack in loopback TCP connects and kills Vitest workers with 0xC0000409
// ("Worker exited unexpectedly"). Node 24.16 ships the fix; CI and the headless package use 24.22.1.
export function requireFixedLibuv(platform = process.platform, uv = process.versions.uv, node = process.version) {
  if (platform !== 'win32') return;
  const [major = 0, minor = 0, patch = 0] = uv.split('.').map(Number);
  if (major > 1 || major === 1 && (minor > 52 || minor === 52 && patch >= 1)) return;
  throw new Error(`Node ${node} bundles libuv ${uv}, which randomly crashes test workers on Windows (libuv#5106). Use Node 24.16 or later.`);
}
