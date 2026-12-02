// Console processes started by Shellfox, its scripts and its tests must not
// open windows on Windows (docs/testing.md). Rust goes through hidden_command,
// Node through scripts/child-process.mjs. A direct start needs an entry below.
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';

const root = fileURLToPath(new URL('../..', import.meta.url));

function files(directory: string, pattern: RegExp, skip: RegExp): string[] {
  return readdirSync(path.join(root, directory), { recursive: true, encoding: 'utf8' })
    .map(file => `${directory}/${file.split(path.sep).join('/')}`)
    .filter(file => pattern.test(file) && !skip.test(file));
}

/** Files that call `Command::new` directly, each with its exact count. */
const rustAllowed: Record<string, [number, string]> = {
  'crates/shellfox-terminal/src/process.rs': [1, 'hidden_command for app code'],
  'crates/shellfox-test-support/src/lib.rs': [1, 'hidden_command for tests'],
  'crates/product_version.rs': [1, 'build scripts have no shellfox dependency; sets CREATE_NO_WINDOW itself'],
  'crates/ghostty-vt-sys/build-support/install.rs': [2, 'build script; sets CREATE_NO_WINDOW itself'],
  'crates/shellfox-terminal/build.rs': [1, 'build script; sets CREATE_NO_WINDOW itself'],
  'crates/shellfox-desktop/build.rs': [1, 'build script; sets CREATE_NO_WINDOW itself'],
  'crates/shellfox-ssh/src/process.rs': [1, 'sets CREATE_NO_WINDOW itself; no shellfox-terminal dependency'],
  'crates/shellfox-transport/src/process.rs': [1, 'sets CREATE_NO_WINDOW itself; no shellfox-terminal dependency'],
  'crates/shellfox-transport/src/offline_scope.rs': [1, 'sets CREATE_NO_WINDOW itself; no shellfox-terminal dependency'],
  'crates/shellfox-desktop/src/settings/device_colors.rs': [1, 'sets CREATE_NO_WINDOW itself'],
  'crates/shellfox-terminal/src/elevated/interactive.rs': [1, 'StdioIo::spawn hides every elevated helper'],
  'crates/shellfox-terminal/src/elevated/fixture.rs': [1, 'StdioIo::spawn hides every elevated helper'],
  'crates/shellfox-terminal/src/raw_process_command.rs': [1, 'never started; only validates environment keys'],
  'crates/shellfox-terminal/src/supervisor.rs': [1, "the tab's shell must inherit the tab's ConPTY"],
  'crates/shellfox-terminal/tests/support/helper.rs': [1, 'PTY fixture; its child inherits the pseudoconsole'],
  'crates/shellfox-terminal/tests/support/elevated_helper.rs': [2, 'fixture children inherit its hidden console'],
  'crates/shellfox-terminal/tests/support/raw_process_fixture.rs': [3, 'fixture children inherit its hidden console'],
  'crates/shellfox-runtime/src/bin/fixture.rs': [1, 'fixture child inherits the fixture console'],
  'crates/shellfox-cli/src/custom_scripts.rs': [5, "foreground scripts share the caller's console so Ctrl+C reaches them"],
  'crates/shellfox-cli/src/headless_layout.rs': [1, "forwards to the activated CLI in the caller's console"],
  'crates/shellfox-cli/src/desktop_handoff.rs': [2, 'starts the GUI desktop, detached or on this console'],
  'crates/shellfox-cli/src/desktop_host.rs': [1, "relaunches the user's desktop window"],
  'crates/shellfox-desktop/src/host_lost.rs': [1, "restarts the user's desktop window"],
  'crates/shellfox-desktop/src/update/after_update.rs': [1, "starts the user's previous desktop after a failed update"],
  'crates/shellfox-cli/src/desktop_host/notice.rs': [2, 'Linux notifiers'],
  'crates/shellfox-cli/src/ssh_auth.rs': [1, 'Unix only: wslpath inside WSL'],
  'crates/shellfox-desktop/src/cli_launcher.rs': [1, 'Unix exec into shellfox-cli'],
  'crates/shellfox-desktop/src/host_process/platform.rs': [1, 'Unix host with its own session'],
  'crates/shellfox-desktop/src/native_dialog.rs': [1, 'Linux dialog tools'],
  'crates/shellfox-desktop/src/update/platform.rs': [1, 'Unix only'],
  'crates/shellfox-desktop/src/update/platform/handoff/foreground.rs': [1, 'Linux sudo or pkexec in the foreground'],
  'crates/shellfox-service/src/system/opener.rs': [1, 'Linux and macOS opener'],
  'crates/shellfox-service/src/system/tests/menu_script_tests.rs': [1, 'Unix only'],
};
// Unix-only paths and absolute POSIX programs never run on Windows.
const unixPath = /(?:^|[/_])(?:unix|linux|darwin|macos|x11)(?:[/_.]|$)/;
const directStart = /\bCommand::new\((?!"\/)/g;

/** Files that import node:child_process for more than types. */
const nodeAllowed: Record<string, string> = {
  'scripts/child-process.mjs': 'the helper',
  'scripts/pipe-run.test.mjs': 'the require is inside a fixture script string',
  'forge.config.cjs': 'Linux-only dpkg-deb in Electron packaging',
};
// Unit tests run against a child_process model (tests/unit/setup-app-boundary.ts).
// iOS scripts run only on macOS.
const nodeSkip = /^(?:tests\/(?:unit|config)\/|mobile\/ios\/)|\/node_modules\//;
// Each scan reads every source file. The default 5 s budget is meant for in-memory
// tests; a disk scan under parallel load can exceed it without being wrong.
const SCAN_TIMEOUT = 60_000;
const childProcess = /(?:^|\n)\s*import\s+(?!type\b)[^;]*?from\s+['"](?:node:)?child_process['"]|require\(\s*['"](?:node:)?child_process['"]\s*\)/;

it('starts Rust console processes through hidden_command', () => {
  const found: Record<string, number> = {};
  for (const file of files('crates', /\.rs$/, /\/target\//)) {
    const count = readFileSync(path.join(root, file), 'utf8').match(directStart)?.length ?? 0;
    if (count && !unixPath.test(file.slice('crates/'.length))) found[file] = count;
  }
  const expected = Object.fromEntries(Object.entries(rustAllowed).map(([file, [count]]) => [file, count]));
  expect(found).toEqual(expected);
}, SCAN_TIMEOUT);

it('starts Node processes through scripts/child-process.mjs', () => {
  const sources = ['scripts', 'tests', 'mobile/e2e'].flatMap(directory => files(directory, /\.(?:[cm]?js|ts)$/, nodeSkip));
  const found = ['forge.config.cjs', ...sources]
    .filter(file => childProcess.test(readFileSync(path.join(root, file), 'utf8')))
    .sort();
  expect(found).toEqual(Object.keys(nodeAllowed).sort());
}, SCAN_TIMEOUT);
