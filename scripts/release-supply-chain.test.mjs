import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import test from 'node:test';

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
  const tools = steps.findIndex(step => /cargo install cargo-audit --locked --version 0\.22\.2/.test(step) &&
    /node scripts\/rust-package-security\.mjs fetch-db/.test(step));
  const build = steps.findIndex(step => /^\s+run: node scripts\/package-rust\.mjs\s*$/m.test(step));
  assert.ok(tools >= 0 && tools < build, 'Install the audit tool and database before packaging');
  for (const index of [tools, build]) assert.doesNotMatch(steps[index], /^\s+(?:if|continue-on-error):/m);

  for (const name of ['release', 'rust-platforms']) {
    const yaml = readFileSync(`.github/workflows/${name}.yml`, 'utf8');
    assert.match(yaml, /if \[\[ "\$RUNNER_OS" == "Linux" \]\]; then export CC=clang CXX=clang\+\+; fi\s+cargo install cargo-audit/);
  }

  const script = readFileSync('scripts/package-rust.mjs', 'utf8');
  const audit = script.indexOf("auditSecurity({ packages: ['shellfox-desktop', 'shellfox-cli'], target");
  const cargoBuild = script.indexOf("run('cargo', ['build', '--locked', '--release'");
  assert.ok(audit >= 0 && audit < cargoBuild, 'package-rust.mjs must audit before it builds');
});
