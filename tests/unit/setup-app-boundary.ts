import { afterAll, afterEach, vi } from 'vitest';
import { takeBlockedProcesses } from './app-process-model';

// Vitest's application module graph only. No global process, loader or worker patch.
vi.mock('node:child_process', async () => (await import('./app-process-model')).unitChildProcess);
vi.mock('child_process', async () => (await import('./app-process-model')).unitChildProcess);
vi.mock('node:module', async () => (await import('./app-process-model')).unitModule);
vi.mock('module', async () => (await import('./app-process-model')).unitModule);

function assertNoUnexpectedAttempt() {
  const unexpected = takeBlockedProcesses();
  if (unexpected.length) throw new Error('Unexpected application process attempt in unit fixture: ' + unexpected.join(', '));
}
afterEach(assertNoUnexpectedAttempt);
afterAll(assertNoUnexpectedAttempt);
