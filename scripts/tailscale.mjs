import assert from 'node:assert/strict';
import { spawnSync } from './child-process.mjs';
import { createHash } from 'node:crypto';
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { env } from './common.mjs';
import { runGoTests } from './go-test.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
export const helperProtocolVersion = 2;
export const tailscaleVersion = '1.104.2';
export const goVersion = '1.27.5';
const platforms = { win32: 'windows', darwin: 'darwin', linux: 'linux' };
const architectures = { x64: 'amd64', arm64: 'arm64' };
const source = path.join(root, 'native/tailscale');

export function helperTarget(platform = process.platform, arch = process.arch) {
  if (!Object.hasOwn(platforms, platform) || !Object.hasOwn(architectures, arch)) throw new Error('Tailscale helper requires Windows, macOS or Linux x64/arm64.');
  return { goos: platforms[platform], goarch: architectures[arch], basename: 'shellfox-tailscale' + (platform === 'win32' ? '.exe' : ''),
    directory: path.join(root, 'tmp/tailscale', `${platform}-${arch}`) };
}

function goEnvironment(target) {
  const scratch = path.join(root, 'tmp');
  for (const directory of ['go-cache', 'go-mod', 'go-work']) mkdirSync(path.join(scratch, directory), { recursive: true });
  return { ...env, TEMP: scratch, TMP: scratch, TMPDIR: scratch,
    CGO_ENABLED: '0', GOTOOLCHAIN: 'local', GOENV: 'off', GOFLAGS: '', GOWORK: 'off',
    GOOS: target.goos, GOARCH: target.goarch, GOCACHE: path.join(scratch, 'go-cache'),
    GOMODCACHE: path.join(scratch, 'go-mod'), GOTMPDIR: path.join(scratch, 'go-work') };
}

function go(args, target, capture = false) {
  const command = process.env.SHELLFOX_GO || 'go';
  const result = spawnSync(command, args, { cwd: source, env: goEnvironment(target), timeout: (args[0] === 'build' ? 20 : 10) * 60_000, windowsHide: true,
    encoding: 'utf8', stdio: capture ? 'pipe' : 'inherit', maxBuffer: 32 * 1024 * 1024 });
  if (result.error || result.status !== 0) throw new Error(`Go helper command failed: ${args[0]}. Install Go ${goVersion}+ or set SHELLFOX_GO to its executable. ${result.error?.message ?? result.stderr ?? ''}`);
  return result.stdout;
}

function notices(target) {
  // Only modules in this target's compiled package graph belong in its notices.
  const modules = new Map();
  const rows = go(['list', '-mod=readonly', '-deps', '-f', '{{with .Module}}{{.Path}}\t{{.Version}}\t{{.Dir}}{{end}}', '.'], target, true);
  for (const row of rows.split(/\r?\n/)) {
    const [name, version, directory] = row.split('\t');
    if (name && version && directory) modules.set(name, { version, directory });
  }
  let text = `Shellfox embedded Tailscale helper\nTailscale v${tailscaleVersion}, https://github.com/tailscale/tailscale\n\n`;
  const missing = [];
  for (const [name, { version, directory }] of [...modules].sort(([a], [b]) => a.localeCompare(b))) {
    text += `\n===== ${name} ${version} =====\n`;
    const files = readdirSync(directory, { withFileTypes: true }).filter(entry => entry.isFile() && /^(licen[sc]e|copying|notice|copyright)([._-].*)?$/i.test(entry.name));
    if (!files.length) { missing.push(name); text += 'No module-root license file found. See NOTICE-AUDIT.md.\n'; }
    for (const entry of files) text += `\n--- ${entry.name} ---\n${readFileSync(path.join(directory, entry.name), 'utf8')}\n`;
  }
  const goroot = go(['env', 'GOROOT'], target, true).trim();
  text += `\n===== Go standard library =====\n${readFileSync(path.join(goroot, 'LICENSE'), 'utf8')}\n`;
  writeFileSync(path.join(target.directory, 'THIRD-PARTY-NOTICES.txt'), text);
  copyFileSync(path.join(source, 'TAILSCALE-LICENSE'), path.join(target.directory, 'TAILSCALE-LICENSE'));
  copyFileSync(path.join(source, 'NOTICE-AUDIT.md'), path.join(target.directory, 'NOTICE-AUDIT.md'));
  writeFileSync(path.join(target.directory, 'modules.json'), JSON.stringify({ tailscaleVersion, modules: [...modules].map(([name, { version }]) => ({ name, version })), missingModuleRootLicenses: missing }, null, 2) + '\n');
}

export function probeHelper(executable, platform = process.platform, arch = process.arch) {
  const target = helperTarget(platform, arch);
  const result = spawnSync(executable, ['--probe'], { env, timeout: 10000, windowsHide: true, encoding: 'utf8' });
  assert.equal(result.error, undefined, 'Cannot execute embedded Tailscale helper');
  assert.equal(result.status, 0, result.stderr);
  const probe = JSON.parse(result.stdout);
  assert.equal(probe.protocolVersion, helperProtocolVersion,
    `Incompatible Tailscale helper protocol: expected ${helperProtocolVersion}, found ${Number.isInteger(probe.protocolVersion) ? probe.protocolVersion : 'unknown'}.`);
  assert.deepEqual(probe, { arch: target.goarch, platform: target.goos, protocolVersion: helperProtocolVersion, tailscaleVersion });
  return probe;
}

export function buildHelperWithAnchor(platform = process.platform, arch = process.arch, { directory, probe = true } = {}) {
  const target = helperTarget(platform, arch);
  if (directory) target.directory = directory;
  mkdirSync(target.directory, { recursive: true });
  const executable = path.join(target.directory, target.basename), partial = executable + '.part';
  rmSync(partial, { force: true });
  let sha256;
  try {
    go(['build', '-mod=readonly', '-trimpath', '-buildvcs=false', '-ldflags=-s -w', '-o', partial, '.'], target);
    chmodSync(partial, 0o755);
    if (probe && platform === process.platform && arch === process.arch) probeHelper(partial, platform, arch);
    notices(target);
    // Capture the freshly linked build output, not a mutable runtime/cache target.
    sha256 = createHash('sha256').update(readFileSync(partial)).digest('hex');
    renameSync(partial, executable);
  } finally { rmSync(partial, { force: true }); }
  console.log(`[tailscale] ${platform}-${arch}: ${executable}`);
  return { executable, sha256 };
}

function developmentTarget() {
  return { ...helperTarget(), directory: path.join(root, 'tmp/dev-helper') };
}

export function developmentHelperPath() {
  const { directory, basename } = developmentTarget();
  return path.join(directory, basename);
}

export function buildDevelopmentHelper() {
  const target = developmentTarget();
  const executable = developmentHelperPath();
  mkdirSync(target.directory, { recursive: true });
  go(['build', '-mod=readonly', '-trimpath', '-buildvcs=false', '-ldflags=-s -w', '-o', executable, '.'], target);
  probeHelper(executable);
  return { executable, sha256: createHash('sha256').update(readFileSync(executable)).digest('hex') };
}

function sourcesNewerThan(directory, timestamp) {
  return readdirSync(directory, { withFileTypes: true }).some(entry => {
    const file = path.join(directory, entry.name);
    return entry.isDirectory() ? sourcesNewerThan(file, timestamp)
      : entry.isFile() && /(?:\.go$|^go\.(?:mod|sum)$)/.test(entry.name) && statSync(file).mtimeMs > timestamp;
  });
}

export function ensureDevelopmentHelper({
  sourceDirectory = source,
  target = developmentTarget(),
  probe = probeHelper,
  build = buildDevelopmentHelper,
} = {}) {
  const executable = path.join(target.directory, target.basename);
  let reason;
  if (!existsSync(executable)) reason = 'helper is missing';
  else if (sourcesNewerThan(sourceDirectory, statSync(executable).mtimeMs)) reason = 'Go sources changed';
  else {
    try { probe(executable); }
    catch (error) { reason = error.message; }
  }
  if (reason) {
    console.error(`[tailscale] Rebuilding: ${reason}`);
    return build();
  }
  return { executable, sha256: createHash('sha256').update(readFileSync(executable)).digest('hex') };
}

export function buildHelper(platform = process.platform, arch = process.arch) {
  return buildHelperWithAnchor(platform, arch).executable;
}

function testHelper() {
  const target = helperTarget();
  runGoTests({ go: process.env.SHELLFOX_GO || 'go', cwd: source, env: goEnvironment(target), packages: ['./...'] });
  // A running desktop may hold the development helper open on Windows.
  const { executable } = buildHelperWithAnchor(process.platform, process.arch, {
    directory: path.join(root, 'tmp/dev-helper/gotest'),
  });
  // Exercise framing with an invalid startup configuration, never a real enrollment.
  // Build only synthetic marker values; never put live or revoked credentials in fixtures.
  const input = [
    { id: 1, method: 'status' },
    { id: 'invalid', method: 'start', payload: { authKey: ['tskey', 'auth', 'DO-NOT-ECHO'].join('-') } },
    { id: 2, method: 'stop' },
  ].map(message => JSON.stringify(message)).join('\n') + '\n';
  const result = spawnSync(executable, [], { input, env, timeout: 10000, encoding: 'utf8', windowsHide: true });
  assert.equal(result.status, 0, result.stderr);
  assert.ok(!result.stdout.includes('DO-NOT-ECHO') && !result.stderr.includes('DO-NOT-ECHO'));
  const responses = result.stdout.trim().split(/\r?\n/).map(line => JSON.parse(line));
  assert.deepEqual(responses.map(({ id, ok }) => ({ id, ok })), [{ id: 1, ok: false }, { id: 'invalid', ok: false }, { id: 2, ok: true }]);
  assert.deepEqual(responses[2].value, { stopped: true });
  privatePermissionsSmoke(executable);
}

function privatePermissionsSmoke(executable) {
  const directory = mkdtempSync(path.join(root, 'tmp/private-permissions-smoke-'));
  const run = (args, status, reply) => {
    const result = spawnSync(executable, ['--private-permissions', ...args], {
      env, input: 'not a tsnet request\n', timeout: 8000, windowsHide: true, encoding: 'utf8',
    });
    assert.equal(result.error, undefined);
    assert.equal(result.status, status, result.stderr);
    assert.equal(result.stdout, JSON.stringify(reply) + '\n');
    assert.equal(result.stderr, '');
  };
  try {
    run([], 2, { error: 'Invalid private permissions arguments' });
    run(['relative', 'file', 'check'], 2, { error: 'Invalid private permissions arguments' });
    run([path.join(directory, 'missing'), 'file', 'check'], 1, { error: 'Unsafe private permissions' });
    if (process.platform !== 'win32') {
      run([directory, 'directory', 'check'], 1, { error: 'Unsafe private permissions' });
      return;
    }
    const file = path.join(directory, "endpoint ' 界.json");
    writeFileSync(file, '{}');
    for (const [target, kind] of [[directory, 'directory'], [file, 'file']]) {
      for (const mode of ['protect', 'check']) run([target, kind, mode], 0, { ok: true });
    }
    run([directory, 'file', 'protect'], 1, { error: 'Unsafe private permissions' });
    run([file, 'directory', 'check'], 1, { error: 'Unsafe private permissions' });
  } finally { rmSync(directory, { recursive: true, force: true }); }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [command = 'build', ...args] = process.argv.slice(2);
  const options = Object.fromEntries(args.map(arg => {
    const match = /^--(platform|arch|executable)=(.+)$/.exec(arg);
    if (!match) throw new Error('Unknown helper option: ' + arg);
    return [match[1], match[2]];
  }));
  if (command === 'build') {
    if (options.platform || options.arch) buildHelper(options.platform, options.arch);
    else console.log(`[tailscale] ${buildDevelopmentHelper().executable}`);
  } else if (command === 'test' && !args.length) testHelper();
  else if (command === 'probe' && options.executable && existsSync(options.executable)) probeHelper(path.resolve(options.executable), options.platform, options.arch);
  else throw new Error('Usage: node scripts/tailscale.mjs build [--platform=win32|linux|darwin] [--arch=x64|arm64], test, or probe --executable=PATH');
}
