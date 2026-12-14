import { test } from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { existsSync, readFileSync, unlinkSync } from 'node:fs';
import { mkdir, mkdtemp, writeFile, rm, readFile, chmod, cp } from 'node:fs/promises';
import { execFile } from './child-process.mjs';
import { promisify } from 'node:util';
import { run } from './common.mjs';
import { darwinCompilerArgs, darwinHelpers } from './terminal-native-helpers.mjs';
const launcherShell = process.platform === 'win32' ? path.join(process.env.ProgramFiles ?? 'C:\\Program Files', 'Git', 'bin', 'bash.exe') : '/bin/sh';
test('the Rust Debian launcher runs the CLI, preserves its exit status and streams, and starts desktop launches in the background', { skip: !existsSync(launcherShell) }, async () => {
  await mkdir('tmp', { recursive: true });
  const prefix = await mkdtemp(path.resolve('tmp/rust package '));
  const posix = value => process.platform === 'win32' ? value.replace(/^([A-Za-z]):/, (_, drive) => '/' + drive.toLowerCase()).replaceAll('\\', '/') : value;
  try {
    const bin = path.join(prefix, 'usr/bin'), lib = path.join(prefix, 'usr/lib/shellfox');
    await mkdir(bin, { recursive: true }); await mkdir(lib, { recursive: true });
    const source = 'resources/linux/shellfox-rust-launcher';
    assert.doesNotMatch(await readFile(source, 'utf8'), /\/usr\/lib\/shellfox/);
    await cp(source, path.join(bin, 'shellfox')); await chmod(path.join(bin, 'shellfox'), 0o755);
    const desktopLog = path.join(prefix, 'desktop.log');
    await writeFile(path.join(lib, 'shellfox'), `#!/bin/sh\nprintf "desktop:%s %s\\n" "$1" "$2" > '${posix(desktopLog)}'\n`, { mode: 0o755 });
    await writeFile(path.join(lib, 'shellfox-cli'), '#!/bin/sh\nIFS= read -r data\nprintf "%s:%s\\n" "$1" "$data"\nprintf "%s\\n" "$2" >&2\nexit 7\n', { mode: 0o755 });
    const opts = { timeout: 5000, env: { ...process.env, FIXTURE_BIN: posix(bin) } };
    const command = args => promisify(execFile)(launcherShell, ['-c', 'export PATH="$FIXTURE_BIN:$PATH"; ' + args], opts);
    for (const [args, expected] of [['--new-session', 'desktop:--new-session '], ["start '/a b'", 'desktop:start /a b']]) {
      await rm(desktopLog, { force: true });
      assert.equal((await command(`shellfox ${args}`)).stdout, '');
      const deadline = Date.now() + 5000;
      while (!existsSync(desktopLog) && Date.now() < deadline) await new Promise(resolve => setTimeout(resolve, 20));
      assert.equal((await readFile(desktopLog, 'utf8')).trim(), expected.trim());
    }
    await assert.rejects(command(`printf 'in\\n' | shellfox session list`), error => {
      assert.equal(error.code, 7); assert.equal(error.stdout.trim(), 'session:in'); assert.equal(error.stderr.trim(), 'list');
      return true;
    });
    await assert.rejects(command(`printf 'stdin\\n' | shellfox ssh 'profile name'`), error => {
      assert.equal(error.code, 7); assert.equal(error.stdout.trim(), 'ssh:stdin'); assert.equal(error.stderr.trim(), 'profile name');
      return true;
    });
  } finally { await rm(prefix, { recursive: true, force: true }); }
});
test('Darwin compiler args use strict target-native SDK compilation into scratch', () => {
  for (const arch of ['x64', 'arm64']) for (const helper of darwinHelpers) {
    const args = darwinCompilerArgs(process.cwd(), arch, helper);
    assert.deepEqual(args.slice(0, 3), ['--sdk', 'macosx', 'clang']);
    assert.equal(args[args.indexOf('-arch') + 1], arch === 'x64' ? 'x86_64' : 'arm64');
    assert.ok(args.includes('-Werror'));
    assert.ok(args.includes('-lproc'));
    assert.equal(args[args.indexOf('-o') + 1], path.join(process.cwd(), 'tmp/terminal-native', 'darwin-' + arch, helper.basename));
  }
  assert.throws(() => darwinCompilerArgs(process.cwd(), 'ia32', darwinHelpers[0]));
});
test('child failure reports identify the script, exit code and diagnostics rather than just node.exe',()=>{
  assert.throws(()=>run(process.execPath,['-e','process.exit(7)'],10000),error=>{
    assert.match(error.message,/Child command failed:.*process.exit\(7\).*status=7 0x00000007.*diagnostics=/);
    const file=error.message.split('diagnostics=')[1];const details=JSON.parse(readFileSync(file,'utf8'));
    assert.equal(details.hex,'0x00000007');assert.equal(details.args[0],'-e');unlinkSync(file);return true;
  });
});
test('Windows native failure exit codes are diagnosed in hexadecimal', {skip:process.platform!=='win32'},()=>{
  assert.throws(()=>run(process.execPath,['-e','process.exit(0xC0000409)'],10000),error=>{
    assert.match(error.message,/0xC0000409.*native fail-fast/);unlinkSync(error.message.split('diagnostics=')[1]);return true;
  });
});
test('release smokes the Rust headless archive without a display and publishes it on tags', () => {
  const workflow = readFileSync('.github/workflows/release.yml', 'utf8');
  assert.ok(workflow.includes('env -u DISPLAY -u WAYLAND_DISPLAY node scripts/package-rust-headless.mjs'));
  assert.ok(workflow.includes('dist/**/*.tar.gz'));
  assert.ok(workflow.includes("if: startsWith(github.ref, 'refs/tags/v')"));
});

test('Rust desktop release smokes extracted installers on both Mac architectures before upload', () => {
  const workflow = readFileSync('.github/workflows/release.yml', 'utf8');
  const job = /^  package:\r?\n([\s\S]*?)(?=^  release:)/m.exec(workflow)?.[1];
  assert.ok(job, 'Missing desktop package job');
  assert.match(job, /platform: darwin, arch: arm64, target: aarch64-apple-darwin/);
  assert.match(job, /platform: darwin, arch: x64, target: x86_64-apple-darwin/);
  const steps = job.split(/^      - /m);
  const build = steps.findIndex(step => /^\s+run: node scripts\/package-rust\.mjs\s*$/m.test(step));
  const smoke = steps.findIndex(step => /^\s+run: node scripts\/package-rust-smoke\.mjs\s*$/m.test(step));
  const upload = steps.findIndex(step => /^uses: actions\/upload-artifact@/m.test(step));
  assert.ok(build >= 0 && build < smoke && smoke < upload, 'Build, smoke, then upload the Rust installers');
  assert.match(steps[upload], /^\s+path: tmp\/rust-installers\/\s*$/m);
  for (const index of [build, smoke, upload]) {
    assert.doesNotMatch(steps[index], /^\s+(?:if|continue-on-error):/m, 'Each step must run on every target and require the prior steps to pass');
  }
});
test('Darwin helper source contracts point to existing backend-owned sources', () => {
  for (const helper of darwinHelpers) {
    assert.ok(readFileSync(path.join('native/darwin', helper.sourceFile), 'utf8').length);
    assert.ok(/^shellfox-[a-z-]+$/.test(helper.basename));
  }
});
