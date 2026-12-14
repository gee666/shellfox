import assert from 'node:assert/strict';
import { appendFileSync } from 'node:fs';
import { mkdir, mkdtemp, realpath, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { run, scratchRoot } from './rust-package-common.mjs';
import { createFiles, startContainmentProbe } from './macos-p4-fixture.mjs';
import { runRust } from './macos-p4-rust.mjs';

assert.equal(process.platform, 'darwin');
assert.equal(process.env.GITHUB_ACTIONS, 'true', 'Run only on an isolated macOS CI desktop');
const { values: args } = parseArgs({ options: {
  rust: { type: 'string' }, cli: { type: 'string' }, helper: { type: 'string' },
  artifacts: { type: 'string' }, probe: { type: 'string' }, testcontrol: { type: 'string' },
} });
for (const key of ['rust', 'cli', 'helper', 'artifacts', 'probe', 'testcontrol']) {
  assert.ok(args[key], `Missing --${key}`);
}
const work = await realpath(path.join(scratchRoot, 'apple/p4'));
assert.equal(await realpath(args.artifacts), work);
assert.equal(await realpath(args.probe), path.join(work, 'window-probe'));
assert.equal(await realpath(path.join(work, 'preflight.png')), path.join(work, 'preflight.png'));
run(args.probe, ['verify-display'], { timeout: 12_000 });
const [rust, cli, helper, testcontrol] = await Promise.all(
  [args.rust, args.cli, args.helper, args.testcontrol].map(file => realpath(file)));
assert.equal(rust, path.join(scratchRoot, 'apple/target/debug/shellfox'));
assert.equal(cli, path.join(scratchRoot, 'apple/target/debug/shellfox-cli'));
assert.equal(testcontrol, path.join(work, 'testcontrol'));
assert.equal(helper, path.join(scratchRoot, 'dev-helper/shellfox-tailscale'));
const dir = await mkdtemp(path.join(work, 'files-'));
console.log(`P4 macOS evidence: ${dir}`);

function window(pid, executable, flag, data, action, ...values) {
  assert.ok(Number.isSafeInteger(pid) && pid > 1);
  assert.ok(data.startsWith(dir + path.sep));
  const command = run('/bin/ps', ['-ww', '-p', String(pid), '-o', 'command='], { timeout: 4_000 }).trim();
  assert.ok(command.startsWith(`${executable} `) && ` ${command} `.includes(` ${flag} ${data} `),
    `PID ${pid} is not the owned fixture: ${command}`);
  const probe = [String(pid), action, ...values.map(String)];
  // ScreenCaptureKit can take well over 12 s on a loaded Intel runner. A
  // capture has no side effects, so a timed-out one is retried.
  const capture = action === 'capture';
  for (let attempt = 1; ; attempt += 1) {
    const started = Date.now();
    try {
      const output = run(args.probe, probe, { timeout: capture ? 30_000 : 12_000 });
      return output ? JSON.parse(output) : undefined;
    } catch (error) {
      appendFileSync(path.join(dir, 'probe-failures.log'), `${new Date().toISOString()} ${action} attempt ${attempt} ` +
        `after ${Date.now() - started} ms: ${String(error.message).trim()}\n`);
      if (!capture || attempt === 3 || !/ETIMEDOUT|SIGTERM/.test(String(error))) throw error;
    }
  }
}

async function environment(parent, runtime) {
  const home = path.join(parent, 'home');
  const env = { PATH: process.env.PATH, HOME: home, USERPROFILE: home, TMPDIR: runtime,
    XDG_CONFIG_HOME: path.join(home, 'config'), XDG_DATA_HOME: path.join(home, 'data'),
    XDG_CACHE_HOME: path.join(home, 'cache'), XDG_STATE_HOME: path.join(home, 'state'),
    TS_NO_LOGS_NO_SUPPORT: 'true' };
  await Promise.all(Object.values(env).slice(1, -1).map(folder => mkdir(folder, { recursive: true, mode: 0o700 })));
  return env;
}

const probe = await startContainmentProbe();
const failed = [];
const setup = async section => {
  const target = path.join(dir, section, 'rust');
  // The Darwin session supervisor needs room for its private Unix socket name.
  const env = await environment(target, path.join(dir, `${section[0]}-r-tmp`));
  const project = await createFiles(target, probe.url);
  return { dir: target, env, project, window, section, async checkNetwork(label) {
    await delay(1_000);
    assert.deepEqual(probe.requests, [], `${label} contacted the loopback server`);
  } };
};
try {
  // A shortcut or picker failure must not hide a separate preview or transfer defect.
  for (const section of ['shortcuts', 'workspace', 'preview', 'transfers']) {
    await mkdir(path.join(dir, section), { mode: 0o700 });
    try {
      await runRust({ ...await setup(section), binary: rust, cli, helper, testcontrol });
      console.log(`P4 ${section} passed`);
    } catch (error) {
      failed.push(error);
      console.error(`P4 ${section} failed`, error);
    } finally {
      await writeFile(path.join(dir, section, 'rust-loopback.json'), JSON.stringify(probe.requests.splice(0)));
    }
  }
} finally {
  await probe.close();
}
if (failed.length) throw new AggregateError(failed, `Mac Files runtime failed; evidence: ${dir}`);
console.log('Shellfox for macOS passed Files, editor, native preview and peer transfers.');
