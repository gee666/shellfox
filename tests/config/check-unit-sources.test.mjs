import assert from 'node:assert/strict';
import { test } from 'node:test';
import { inspectUnitSource } from './check-unit-sources.mjs';

const file = 'mobile/src/sample.test.ts';
test('rejects live application launch routes and partial process mocks at parse time', () => {
  for (const snippet of [
    `import { spawn } from 'node:child_process';`,
    `await import('child_process');`,
    `vi.mock('node:child_process', async actual => ({ ...await actual(), spawn: vi.fn() }));`,
    `vi.mock('child_process', () => vi.importActual('child_process'));`,
    `vi.unmock('node:child_process');`,
    `const load = require('node:child_process');`,
    `import { createRequire as load } from 'module';`,
    `process['kill'](42, 0);`,
    `globalThis.process.getBuiltinModule('child_process');`,
    `import { spawn } from 'node-pty';`,
    `import { chromium } from '@playwright/test';`,
    `import './sample.e2e.test';`,
    `import './sample.os.test';`,
    `import './sample.native-fixture';`,
    `import './file-preview.browser.test';`,
  ]) assert.ok(inspectUnitSource(file, snippet).problems.length, snippet);
});

test('reviewed browser tests may import Playwright but not launch processes directly', () => {
  const browser = 'mobile/src/file-preview.browser.test.ts';
  assert.deepEqual(inspectUnitSource(browser, "import { chromium } from '@playwright/test';").problems, []);
  assert.ok(inspectUnitSource(browser, "import { spawn } from 'node:child_process';").problems.length);
});

test('admits a local process double, type-only bindings and in-process fixture children', () => {
  const result = inspectUnitSource(file, `
    import type { ChildProcess } from 'child_process';
    import { spawn } from 'node:child_process';
    vi.mock('node:child_process', () => ({ spawn: vi.fn() }));
    for (const process of fixtures) expect(process.kill).not.toHaveBeenCalled();
  `);
  assert.deepEqual(result.problems, []);
});
