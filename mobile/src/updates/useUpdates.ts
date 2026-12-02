import { useEffect, useRef, useState } from 'react';
import { AppState, Platform } from 'react-native';
import { updates } from './native';
import { progressMessage, updateFailureCode, updateFailureMessage, watchProgress } from './status';

export const UPDATE_INTERVAL_MS = 60 * 60 * 1000;
/** A download stopped by a lost connection continues this soon. */
export const RESUME_RETRY_MS = 60 * 1000;
export interface MobileUpdateStatus { version: string | null; message: string | null }
export const updateConstraint = (platform: string) => platform === 'android'
  ? 'Downloads automatically while Shellfox is open. Android requires your permission and installer confirmation. Updates cannot install silently or on quit.'
  : 'iOS manages updates through your distribution channel. Shellfox cannot download or install its own app updates. Enable automatic updates in that channel.';

export function useUpdates(loaded: boolean, autoUpdate: boolean): MobileUpdateStatus {
  const [status, setStatus] = useState<MobileUpdateStatus>({ version: null, message: null });
  const enabled = useRef(autoUpdate);
  enabled.current = autoUpdate;
  useEffect(() => {
    if (!loaded || Platform.OS !== 'android') return;
    let active = true, busy = false;
    let retry: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      if (!active || busy || AppState.currentState !== 'active') return;
      busy = true;
      clearTimeout(retry);
      try {
        const update = await updates.check();
        if (!active) return;
        setStatus({ version: update?.version ?? null, message: null });
        if (update && enabled.current) {
          const report = (message: string) => { if (active) setStatus({ version: update.version, message }); };
          report(progressMessage(null));
          const stop = watchProgress(updates, report);
          const downloaded = await updates.download(() => active && enabled.current).finally(stop);
          if (active) setStatus({ version: downloaded?.version ?? update.version, message: downloaded ? 'Update downloaded. Confirm installation when ready.' : null });
        }
      } catch (cause) {
        if (!active) return;
        setStatus(current => ({ ...current, message: updateFailureMessage(cause, 'Could not download or check the update. Use the manual update buttons to retry.') }));
        if (updateFailureCode(cause) === 'OFFLINE') retry = setTimeout(() => { void poll(); }, RESUME_RETRY_MS);
      } finally { busy = false; }
    };
    void poll();
    const timer = setInterval(() => { void poll(); }, UPDATE_INTERVAL_MS);
    const subscription = AppState.addEventListener('change', state => { if (state === 'active') void poll(); });
    return () => { active = false; clearInterval(timer); clearTimeout(retry); subscription.remove(); };
  }, [loaded, autoUpdate]);
  return status;
}
