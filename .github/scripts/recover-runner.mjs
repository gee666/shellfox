async function request(path, method = 'GET') {
  const url = `${process.env.GITHUB_API_URL}/repos/${process.env.GITHUB_REPOSITORY}/${path}`;
  const response = await fetch(url, {
    method,
    headers: { Authorization: `Bearer ${process.env.GH_TOKEN}`, Accept: 'application/vnd.github+json' },
    redirect: 'error',
    signal: AbortSignal.timeout(30000),
  });
  if (!response.ok) throw new Error(`${method} ${path}: HTTP ${response.status}`);
  if (method === 'GET') return response.json();
}

export async function recoverRunner(run, api = request) {
  if (run.event !== 'push' || run.run_attempt !== 1 || !Number.isSafeInteger(run.id)) return;
  const release = run.path === '.github/workflows/release.yml';
  if (release ? !/^v\d+\.\d+\.\d+(?:-(?:alpha|beta|rc)\.\d+)?$/.test(run.head_branch) : run.head_branch !== 'main') return;

  const path = `actions/runs/${run.id}`;
  const { jobs, total_count } = await api(`${path}/attempts/1/jobs?per_page=100`);
  if (jobs.length !== total_count) return;
  const incomplete = jobs.filter(job => !['success', 'skipped'].includes(job.conclusion));
  if (incomplete.length !== 1) return;
  const [job] = incomplete;
  if (job.conclusion !== 'cancelled' || job.runner_id !== 0 || job.steps.length || !Number.isSafeInteger(job.id)) return;

  const annotations = await api(`check-runs/${job.id}/annotations`);
  const failures = annotations.filter(note => note.annotation_level === 'failure');
  if (failures.length !== 1 || failures[0].message !== 'The job was not acquired by Runner of type hosted even after multiple attempts') return;

  // Don't revive a superseded push or race a manual rerun.
  const ref = release ? `tags/${run.head_branch}` : 'heads/main';
  const head = await api(`commits/${ref}`);
  if (head.sha !== run.head_sha) return;
  const current = await api(path);
  if (current.run_attempt !== 1 || current.status !== 'completed') return;
  console.log(`GitHub never assigned job ${job.id}. Requeueing it and its dependents once.`);
  await api(`actions/jobs/${job.id}/rerun`, 'POST');
}
