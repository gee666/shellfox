import { afterEach, describe, expect, it, vi } from 'vitest';
import { progressMessage, updateFailureMessage, watchProgress } from './status';

afterEach(() => { vi.useRealTimers(); });

describe('update status text', () => {
  it.each([
    ['OFFLINE', 'continues where it left off'],
    ['DISK_FULL', 'Not enough storage'],
    ['VERIFICATION', 'did not match the release'],
    ['INSTALLER_UNAVAILABLE', 'No Android package installer'],
    ['INSTALL_PERMISSION', 'Allow installation'],
  ])('explains %s', (code, text) => {
    expect(updateFailureMessage(Object.assign(new Error('native'), { code }), 'fallback')).toContain(text);
  });
  it('falls back for unknown or uncoded failures', () => {
    expect(updateFailureMessage(new Error('x'), 'fallback')).toBe('fallback');
    expect(updateFailureMessage({ code: 'UPDATE' }, 'fallback')).toBe('fallback');
    expect(updateFailureMessage(null, 'fallback')).toBe('fallback');
  });
  it('shows download percentage, then verification', () => {
    expect(progressMessage(null)).toBe('Downloading and verifying APK...');
    expect(progressMessage({ received: 41, size: 100 })).toBe('Downloading APK... 41%');
    expect(progressMessage({ received: 100, size: 100 })).toBe('Verifying APK...');
  });
  it('reports progress until stopped and ignores a late answer', async () => {
    vi.useFakeTimers();
    let answer!: (value: { received: number; size: number }) => void;
    const client = { progress: vi.fn(() => new Promise<{ received: number; size: number }>(resolve => { answer = resolve; })) };
    const report = vi.fn();
    const stop = watchProgress(client, report, 100);
    await vi.advanceTimersByTimeAsync(100);
    answer({ received: 50, size: 100 });
    await vi.advanceTimersByTimeAsync(100);
    expect(report).toHaveBeenCalledWith('Downloading APK... 50%');
    stop();
    answer({ received: 60, size: 100 });
    await vi.advanceTimersByTimeAsync(500);
    expect(report).toHaveBeenCalledTimes(1);
    expect(client.progress).toHaveBeenCalledTimes(2);
  });
});
