import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { auditVersion } from './rust-package-security.mjs';

const workflowFiles = [
  ...readdirSync('.github/workflows').map(name => path.join('.github/workflows', name)),
  ...readdirSync('.github/actions').map(name => path.join('.github/actions', name, 'action.yml')),
];

test('release jobs pin Node with the Windows libuv fix', () => {
  const release = readFileSync('.github/workflows/release.yml', 'utf8');
  const versions = [...release.matchAll(/^\s+node-version:\s*([^\s]+)/gm)];
  assert.ok(versions.length > 0);
  for (const [, version] of versions) assert.equal(version, '24.22.1');
});

test('third-party actions are pinned to a commit with the release tag beside it', () => {
  for (const file of workflowFiles) {
    for (const [, reference] of readFileSync(file, 'utf8').matchAll(/^\s*(?:- )?uses: (\S+.*)$/gm)) {
      if (reference.startsWith('./')) continue;
      assert.match(reference, /^[\w.-]+\/[\w./-]+@[0-9a-f]{40} # v\d+(?:\.\d+)*$/, `${file}: ${reference}`);
    }
  }
});

test('workflows never pipe a downloaded script into a shell', () => {
  for (const file of workflowFiles) {
    assert.doesNotMatch(readFileSync(file, 'utf8'), /\b(?:curl|wget)\b[^\n|]*\|\s*(?:sudo\s+)?(?:ba|z)?sh\b/, file);
  }
  const installer = readFileSync('.github/scripts/install-rustup.sh', 'utf8');
  assert.match(installer, /sha256sum -c -/);
  assert.match(installer, /static\.rust-lang\.org\/rustup\/archive\/\$version\//);
});

test('release packaging runs the pinned RustSec gate before building', () => {
  const workflow = readFileSync('.github/workflows/release.yml', 'utf8');
  const job = /^ {2}package:\r?\n([\s\S]*?)(?=^ {2}release:)/m.exec(workflow)?.[1];
  assert.ok(job, 'Missing desktop package job');
  const steps = job.split(/^ {6}- /m);
  const tools = steps.findIndex(step => step.includes('bash .github/scripts/install-audit.sh') &&
    /node scripts\/rust-package-security\.mjs fetch-db/.test(step));
  const build = steps.findIndex(step => /^\s+run: node scripts\/package-rust\.mjs\s*$/m.test(step));
  assert.ok(tools >= 0 && tools < build, 'Install the audit tool and database before packaging');
  for (const index of [tools, build]) assert.doesNotMatch(steps[index], /^\s+(?:if|continue-on-error):/m);

  const script = readFileSync('scripts/package-rust.mjs', 'utf8');
  const audit = script.indexOf("auditSecurity({ packages: ['shellfox-desktop', 'shellfox-cli'], target");
  const cargoBuild = script.indexOf("run('cargo', ['build', '--locked', '--release'");
  assert.ok(audit >= 0 && audit < cargoBuild, 'package-rust.mjs must audit before it builds');
});

test('all packaging jobs verify pinned RustSec executables or build the locked tool', () => {
  const installer = readFileSync('.github/scripts/install-audit.sh', 'utf8');
  assert.equal(installer.match(/^version=(.*)$/m)?.[1], auditVersion);
  for (const name of ['release', 'rust-platforms', 'apple-platforms']) {
    const yaml = readFileSync('.github/workflows/' + name + '.yml', 'utf8');
    assert.match(yaml, /bash \.github\/scripts\/install-audit\.sh\s+bash \.github\/scripts\/retry-download\.sh node scripts\/rust-package-security\.mjs fetch-db/);
    for (const [, target] of yaml.matchAll(/target: ([\w-]+) \}/g)) {
      const rule = installer.split('\n').find(line => line.trimStart().startsWith(target + ')'));
      assert.ok(rule, target);
      if (target !== 'aarch64-pc-windows-msvc') assert.match(rule, /sha=[a-f0-9]{64} ;;/);
    }
  }
  const check = installer.indexOf('fileHash(process.argv[1]) !== process.argv[2]');
  assert.ok(check > 0 && check < installer.indexOf('tar -xzf') && check < installer.indexOf('System32/tar.exe" -xf'));
  assert.match(installer, /export CC=clang CXX=clang\+\+; fi\s+cargo install cargo-audit --locked --version "\$version"/);
});

test('automatic checks cancel obsolete revisions, but releases never cancel or reuse test binaries', () => {
  for (const file of workflowFiles) {
    const yaml = readFileSync(file, 'utf8');
    if (!/^  push:/m.test(yaml)) continue;
    if (file.endsWith('release.yml')) {
      assert.match(yaml, /cancel-in-progress: false/);
      assert.doesNotMatch(yaml, /Swatinem\/rust-cache/);
    } else {
      assert.match(yaml, /group: .*github\.workflow.*github\.ref/);
      assert.match(yaml, /cancel-in-progress: .*github\.event_name != 'workflow_dispatch'/);
    }
    for (const line of yaml.split('\n').filter(line => line.includes('retry-download.sh '))) {
      assert.match(line, /retry-download\.sh (?:rustup (?:show|toolchain install|target add)|cargo fetch|pnpm install|node scripts\/rust-package-security\.mjs fetch-db|sdkmanager)(?: |$)/);
    }
  }
});

test('release and pre-tag checks run the same contract suite', () => {
  for (const name of ['release', 'release-contracts']) {
    assert.match(readFileSync(`.github/workflows/${name}.yml`, 'utf8'), /node --run test:release/);
  }
});

test('stage the same Android image as the emulator before starting UI tests', () => {
  const yaml = readFileSync('.github/workflows/release.yml', 'utf8');
  const [before, smoke] = yaml.split('- name: Android emulator UI smoke');
  const [, api, target, arch] = smoke.match(/api-level: (\d+)\s+target: (\w+)\s+arch: (\w+)/);
  const image = `system-images;android-${api};${target};${arch}`;
  assert.ok(before.split('\n').some(line => line.includes('retry-download.sh sdkmanager') && line.includes(image)));
});

test('macOS runs workspace and Files checks on the same runner before packaging', () => {
  const mac = readFileSync('.github/workflows/apple-platforms.yml', 'utf8');
  const ios = readFileSync('.github/workflows/ios.yml', 'utf8');
  assert.ok(!mac.includes('mobile/**') && ios.includes('mobile/**'));
  assert.match(ios, /ConnectHardwareKeyboard -bool false\s+udid=\$\(node mobile\/ios\/scripts\/simulator\.mjs create iPad\)/);
  assert.match(ios, /node mobile\/ios\/scripts\/native-v1-simulator\.mjs/);
  assert.doesNotMatch(mac, /^  macos-p4:/m);
  assert.match(mac, /cargo test --locked --workspace --all-targets/);
  assert.match(mac, /cargo build .*shellfox-desktop\/test-macos-p4/);
  assert.match(mac, /node scripts\/macos-p4-files\.mjs/);
  assert.match(mac, /node scripts\/package-rust-smoke\.mjs/);
});
