import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { recoverRunner } from '../.github/scripts/recover-runner.mjs';

const release = {
  id: 42, event: 'push', path: '.github/workflows/release.yml', run_attempt: 1,
  head_branch: 'v0.11.2', head_sha: 'abc',
};
const cancelled = { id: 7, runner_id: 0, steps: [], conclusion: 'cancelled' };
const capacity = {
  annotation_level: 'failure',
  message: 'The job was not acquired by Runner of type hosted even after multiple attempts',
};

async function simulate({ run = release, job = cancelled, sibling = 'success', notes = [capacity],
  sha = 'abc', attempt = 1, count = 3 } = {}) {
  const posts = [];
  const responses = {
    'actions/runs/42/attempts/1/jobs?per_page=100': {
      total_count: count, jobs: [job, { conclusion: sibling }, { conclusion: 'skipped' }],
    },
    'check-runs/7/annotations': notes,
    'commits/tags/v0.11.2': { sha },
    'commits/heads/main': { sha },
    'actions/runs/42': { status: 'completed', run_attempt: attempt },
  };
  await recoverRunner(run, async (path, method) => {
    if (method === 'POST') return posts.push(path);
    assert.ok(Object.hasOwn(responses, path), path);
    return responses[path];
  });
  return posts;
}

test('only requeue the unassigned job, leaving successful packages alone', async () => {
  const expected = ['actions/jobs/7/rerun'];
  assert.deepEqual(await simulate({ notes: [capacity, { annotation_level: 'notice' }] }), expected);
  const run = { ...release, path: '.github/workflows/ios.yml', head_branch: 'main' };
  assert.deepEqual(await simulate({ run }), expected);
});

test('never rerun tests, manual cancellations, stale pushes or previous reruns', async () => {
  for (const input of [
    { job: { ...cancelled, runner_id: 123 } }, { job: { ...cancelled, steps: [{}] } },
    { job: { ...cancelled, conclusion: 'failure' } }, { sibling: 'failure' }, { sibling: 'cancelled' },
    { notes: [] }, { notes: [{ ...capacity, message: 'The run was canceled by @user.' }] },
    { sha: 'newer' }, { count: 4 }, { attempt: 2 }, { run: { ...release, run_attempt: 2 } },
    { run: { ...release, event: 'pull_request' } }, { run: { ...release, head_branch: 'main' } },
  ]) assert.deepEqual(await simulate(input), [], JSON.stringify(input));
});

test('recovery runs trusted default branch code only, including for a failed release with a cancelled job', () => {
  const yaml = readFileSync('.github/workflows/recover-runner.yml', 'utf8');
  assert.match(yaml, /head_repository.full_name == github.repository/);
  assert.match(yaml, /ref: \$\{\{ github.sha \}\}/);
  assert.match(yaml, /"failure", "cancelled"/);
  assert.doesNotMatch(yaml, /head_sha|download-artifact|contents: write/);
});
