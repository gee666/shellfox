import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { createWriteStream, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';
import { fileHash, root, run, scratchRoot } from '../../../scripts/rust-package-common.mjs';
import { listenerStopped, requestListenerStop } from '../../../scripts/confirmed-network-outage.mjs';
import { saveAppLog, waitForBoot } from './simulator.mjs';

const execute = promisify(execFile);
const port = '42761';
const controlURL = `http://127.0.0.1:${port}`;
const build = path.join(scratchRoot, 'ios-fixture-derived');
const products = path.join(build, 'Build/Products');
const evidence = path.join(scratchRoot, 'ios-native-v1-results');
const result = path.join(evidence, 'native-v1.xcresult');
const work = path.join(scratchRoot, 'apple-ios');
const data = path.join(work, 'host');
const project = path.join(work, 'project');
const fixture = path.join(project, 'fixture.txt');
const sharedEnv = {
  TS_NO_LOGS_NO_SUPPORT: 'true', TS_DEBUG_ALWAYS_USE_DERP: 'true',
  TS_AUTH_KEY: '', TS_AUTHKEY: '', TS_CLIENT_SECRET: '', TS_CLIENT_ID: '',
};

/** `log` also keeps the process's stderr as a results file. */
let stallCaptured = false;
/** Main-thread stack of the app under test, and the busiest runner processes. */
function captureStall() {
  if (stallCaptured) return;
  stallCaptured = true;
  const save = (name, command, args) => {
    const out = createWriteStream(path.join(evidence, name));
    const proc = spawn(command, args, { stdio: ['ignore', 'pipe', 'pipe'] });
    proc.stdout.pipe(out); proc.stderr.pipe(out);
    proc.once('error', error => out.end(String(error)));
    setTimeout(() => proc.kill('SIGKILL'), 30_000).unref();
  };
  console.log('XCTest is retrying a UI query; sampling the app and the runner');
  save('stall-top.txt', '/usr/bin/top', ['-l', '2', '-o', 'cpu', '-n', '15', '-stats', 'pid,command,cpu,state,time']);
  save('stall-app-sample.txt', '/bin/sh', ['-c',
    'pid=$(pgrep -f "iosnativev1fixture.app/" | head -1); test -n "$pid" && /usr/bin/sample "$pid" 3']);
}

function child(command, args, log) {
  const proc = spawn(command, args, {
    cwd: root, env: { ...process.env, ...sharedEnv }, stdio: ['ignore', 'pipe', log ? 'pipe' : 'inherit'],
  });
  if (log) {
    const file = createWriteStream(log);
    proc.stderr.on('data', bytes => { file.write(bytes); process.stderr.write(bytes); });
    proc.once('close', () => file.end());
  }
  const state = { proc, output: '', finished: false, status: null, startedTest: false, observedOutage: false };
  proc.stdout.on('data', bytes => {
    state.output = (state.output + bytes).slice(-20_000);
    state.startedTest ||= state.output.includes("testNativeV1OnOwnedRustHost]' started.");
    state.observedOutage ||= state.output.includes("Added attachment named '04-native-host-offline'");
    // XCTest retries a query that the app did not answer. Record what the app
    // and the runner were doing while it is still stuck.
    if (/\(retry \d+\)|Timed out while evaluating UI query/.test(String(bytes))) captureStall();
    process.stdout.write(bytes);
  });
  proc.once('close', (code, signal) => { state.finished = true; state.status = code ?? signal; });
  proc.once('error', error => { state.finished = true; state.status = error.message; });
  return state;
}

async function until(label, ms, condition, interval = 400) {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    const value = await condition();
    if (value) return value;
    await delay(interval);
  }
  throw new Error(`Timed out waiting for ${label}`);
}

function live(process, label) {
  if (process.finished) throw new Error(`${label} exited: ${process.status}\n${process.output}`);
}

async function stop(process) {
  if (process && !process.finished) {
    process.proc.kill('SIGTERM');
    await until('owned fixture to stop', 5_000, () => process.finished).catch(() => process.proc.kill('SIGKILL'));
  }
}

function command(executable, args, options = {}) {
  return run(executable, args, { env: sharedEnv, timeout: 30_000, ...options });
}

if (process.platform !== 'darwin' || process.env.GITHUB_ACTIONS !== 'true') {
  throw new Error('The native v1 UI fixture requires an owned macOS GitHub Actions runner.');
}
const cargoTarget = process.env.CARGO_TARGET_DIR;
assert.equal(cargoTarget, path.join(work, 'target'));
const cli = path.join(cargoTarget, 'debug/shellfox-cli');
const helper = path.join(scratchRoot, 'dev-helper/shellfox-tailscale');
const flags = ['--data-dir', data, '--helper', helper, '--helper-sha256', fileHash(helper),
  '--remote-control-url', controlURL, '--remote-hostname', 'shellfox-ios-ci'];
const local = async (...args) => JSON.parse((await execute(cli, [...flags, ...args], {
  cwd: root, env: { ...process.env, ...sharedEnv, TMPDIR: work }, timeout: 30_000, maxBuffer: 2 * 1024 * 1024,
})).stdout);
// User commands follow the 0.9 CLI grammar: JSON only with --json, as {ok, value}.
const records = async (...args) => {
  const reply = await local(...args, '--json');
  assert.equal(reply.ok, true, JSON.stringify(reply));
  return reply.value;
};

mkdirSync(evidence, { recursive: true });
mkdirSync(data, { recursive: true, mode: 0o700 });
mkdirSync(project, { recursive: true, mode: 0o700 });
writeFileSync(fixture, 'initial fixture text\n', { flag: 'wx' });
// XCTest taps real software keys. Keep each command short, and source it in
// the existing login shell so the retained token proves PTY continuity.
const commands = {
  p: "SFX_CI_TOKEN=retained; printf 'SF_IOS_PORTRAIT:'; stty size\n",
  l: "printf 'SF_IOS_LANDSCAPE:'; stty size; sleep 5; printf ready > .ios-outage-ready\n",
  r: "printf 'SF_IOS_RECONNECTED:%s\\n' \"$SFX_CI_TOKEN\"\n",
  f: "printf 'SF_IOS_RESUMED:%s\\n' \"$SFX_CI_TOKEN\"\n",
};
for (const [name, source] of Object.entries(commands)) {
  writeFileSync(path.join(project, `.${name}`), source, { flag: 'wx', mode: 0o600 });
}
const sim = (...args) => command('xcrun', ['simctl', ...args]);
let control, host, tests, testsStarted;
// The workflow creates this iPad at the start of the job and deletes it at
// the end; the native contracts step uses it first. Rotation needs an iPad.
const simulator = process.env.SHELLFOX_IOS_SIMULATOR;
assert.ok(simulator, 'SHELLFOX_IOS_SIMULATOR must name the shared iPad simulator');
let failure;
try {
  control = child(path.join(work, 'testcontrol'), [port]);
  await until('loopback Tailscale control plane HTTP readiness', 30_000, async () => {
    live(control, 'Control plane');
    try {
      const ready = await fetch(`${controlURL}/_shellfox_ci_ready`, { redirect: 'error', signal: AbortSignal.timeout(750) });
      return ready.status === 204 && ready.headers.get('X-Shellfox-Fixture') === 'testcontrol';
    } catch { return false; }
  });
  console.log('Starting isolated Rust host');
  host = child(cli, [...flags, 'host', 'serve'], path.join(evidence, 'host.log'));
  const endpoint = path.join(data, 'rust-service-v1', 'endpoint.json');
  await until('the Rust host endpoint', 30_000, () => {
    live(host, 'Rust host');
    return existsSync(endpoint);
  });
  assert.deepEqual(await records('session', 'list'), []);
  console.log('Creating the fixture session and starting its PTY through a local tty');
  await records('session', 'create', project, '--title', 'iOS native CI');
  const [session] = await records('session', 'list');
  const [tab] = await records('terminals', 'list', session.id);
  // Session creation records metadata only. A local attach starts the shell,
  // verifies echo, and detaches without leaving a controller behind.
  command('python3', [path.join(root, 'scripts/rust-package-pty-smoke.py'), cli, ...flags, 'terminals', 'attach', tab.id],
    { timeout: 60_000, stdio: 'inherit' });
  await waitForBoot(simulator);
  console.log(`The shared iPad simulator ${simulator} is ready`);
  const plans = readdirSync(products).filter(name => name.startsWith('ShellfoxNativeV1UI') && name.endsWith('.xctestrun'));
  assert.equal(plans.length, 1, `Expected one built UI test plan, found ${plans.join(', ')}`);
  console.log('Starting XCTest on the owned iPad');
  testsStarted = Date.now();
  tests = child('xcodebuild', ['test-without-building', '-xctestrun', path.join(products, plans[0]),
    '-destination', `platform=iOS Simulator,id=${simulator},arch=arm64`,
    '-resultBundlePath', result, '-parallel-testing-enabled', 'NO']);
  // Simulator install and XCTest startup can take minutes. Do not compete for
  // runner resources by launching CLI status queries before the test is running.
  await until('XCTest to start the simulator scenario', 10 * 60_000, () => {
    live(tests, 'Native v1 UI test');
    return tests.startedTest;
  }, 1_000);
  // Publish the listener once the test starts. Simulator installation can take
  // several minutes; the test should discover a fresh listener, not an idle one.
  console.log('Publishing the isolated Rust listener for iPad discovery');
  assert.equal((await local('host', 'network', 'on', '--hostname', 'shellfox-ios-ci')).enabled, true);
  let lastNetworkStatus;
  const pending = await until('the simulator pairing request', 180_000, async () => {
    live(tests, 'Native v1 UI test');
    live(host, 'Rust host');
    live(control, 'Control plane');
    let state;
    try { state = await local('host', 'network', 'status'); }
    catch (error) {
      if (!error.killed || error.signal !== 'SIGTERM') throw error;
      console.warn('Host status read timed out while XCTest was running; retrying the read');
      return undefined;
    }
    const summary = JSON.stringify({ status: state.status, enabled: state.enabled,
      peers: state.peers.map(peer => ({ hostname: peer.hostname, online: peer.online })), pending: state.pending.length });
    if (summary !== lastNetworkStatus) {
      console.log(`iPad discovery: ${summary}`);
      lastNetworkStatus = summary;
    }
    assert.ok(state.pending.length <= 1, 'Multiple peers in a private test tailnet');
    return state.pending[0];
  }, 1_000);
  console.log('Simulator requested pairing');
  // Leave the waiting-for-approval UI on screen before approving the exact pending peer.
  await delay(3_000);
  await local('host', 'network', 'peer', pending.id, 'approve');
  await until('the active PTY outage marker', 240_000, () => {
    live(tests, 'Native v1 UI test');
    return existsSync(path.join(project, '.ios-outage-ready'));
  });
  // Withdraw the real embedded host listener while the simulator is attached.
  // The local host and its PTY stay running throughout the outage.
  await delay(750);
  await requestListenerStop(local);
  await until('the original listener helper to exit', 30_000, async () => {
    live(tests, 'Native v1 UI test');
    return listenerStopped(await local('host', 'network', 'status'));
  }, 1_000);
  console.log('The original Rust listener helper has exited');
  await until('the iPad UI to observe the confirmed listener outage', 70_000, () => {
    live(tests, 'Native v1 UI test');
    return tests.observedOutage;
  });
  assert.equal((await local('host', 'network', 'on', '--hostname', 'shellfox-ios-ci')).enabled, true);
  console.log('Rust host accepted listener restore');
  await until('native v1 UI tests to finish', 12 * 60_000, () => tests.finished);
  assert.equal(tests.status, 0, tests.output);
  assert.match(readFileSync(fixture, 'utf8'), /saved-from-ios/, 'Rust host did not commit the simulator file save');
  console.log('Native v1 simulator connected, paired, attached, echoed, resized, recovered from a real outage, reattached after backgrounding, and saved to the isolated Rust host.');
} catch (error) {
  failure = error;
  try {
    const bytes = readFileSync(fixture);
    console.error(`iPad fixture file at failure: ${bytes.length} bytes, save marker ${bytes.includes('saved-from-ios') ? 'present' : 'absent'}`);
  } catch { console.error('iPad fixture file was unavailable at failure'); }
  throw error;
} finally {
  try { sim('io', simulator, 'screenshot', path.join(evidence, 'last-screen.png')); } catch { /* Best effort. */ }
  // The app logs why its client dropped a connection; host.log has the host's side.
  if (testsStarted) saveAppLog(path.join(evidence, 'simulator.log'), simulator, 'ShellfoxMobile',
    'com.shellfox.mobile.iosnativev1fixture', testsStarted);
  await stop(tests);
  try {
    if (host && !host.finished) {
      try {
        await execute(cli, [...flags, 'host', 'stop', '--yes'], { cwd: root, env: { ...process.env, ...sharedEnv, TMPDIR: work }, timeout: 30_000 });
        await until('graceful host exit', 10_000, () => host.finished);
        assert.equal(host.status, 0, host.output);
      } finally {
        await stop(host);
      }
    }
  } catch (error) {
    if (!failure) throw error;
    console.error('Host cleanup also failed:', error);
  } finally {
    await stop(control);
  }
}
