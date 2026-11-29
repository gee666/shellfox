import { z } from 'zod';
import type { UpdateClient, UpdateProgress } from './client';

// Codes rejected by ShellfoxUpdatesModule.kt.
const failures: Record<string, string> = {
  OFFLINE: 'The update download stopped. It continues where it left off.',
  DISK_FULL: 'Not enough storage for the update. Free some space and retry.',
  STORAGE: 'Shellfox cannot save the update. Retry.',
  VERIFICATION: 'The download did not match the release and was discarded. Retry to download it again.',
  DOWNLOAD: 'GitHub did not send the update. Try again later.',
  INSTALLER_UNAVAILABLE: 'No Android package installer is available on this device.',
  INSTALL_PERMISSION: 'Allow installation from Shellfox, then retry.',
  INSTALL: 'Open Shellfox, then retry the update.',
};
const coded = z.object({ code: z.string() });

export function updateFailureCode(cause: unknown): string | null {
  const parsed = coded.safeParse(cause);
  return parsed.success ? parsed.data.code : null;
}

export function updateFailureMessage(cause: unknown, fallback: string): string {
  const code = updateFailureCode(cause);
  return (code !== null && failures[code]) || fallback;
}

export function progressMessage(progress: UpdateProgress | null): string {
  if (!progress) return 'Downloading and verifying APK...';
  if (progress.received >= progress.size) return 'Verifying APK...';
  return `Downloading APK... ${Math.floor((progress.received / progress.size) * 100)}%`;
}

/** Reports download progress until the returned function stops it. */
export function watchProgress(client: Pick<UpdateClient, 'progress'>, report: (message: string) => void, intervalMs = 500): () => void {
  let stopped = false;
  const timer = setInterval(() => {
    client.progress().then(progress => { if (!stopped && progress) report(progressMessage(progress)); }, () => {});
  }, intervalMs);
  return () => { stopped = true; clearInterval(timer); };
}
