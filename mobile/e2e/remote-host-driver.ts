// Launched by the Rust mobile_files_qa test with an isolated owner and filesystem.
import { randomBytes } from 'node:crypto';
import { readFile, stat, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { populateRemoteHost, remoteHostSnapshot } from './remote-host-fixtures';
import { startQaRemoteRelay, type QaRequest, type QaRemoteConfiguration } from './remote-host-relay';

async function main(): Promise<void> {
  const { SHELLFOX_TEST_ADDR: address, SHELLFOX_TEST_SECRET: hmacSecret, SHELLFOX_TEST_CWD: root,
    SHELLFOX_TEST_CONTROL: controlDir, SHELLFOX_QA_RUN_DIR: runDirectory } = process.env;
  if (process.platform !== 'win32' || !address || !/^127\.0\.0\.1:\d+$/.test(address) || !hmacSecret || !root || !controlDir || !runDirectory) {
    throw new Error('Run this adapter through the isolated Windows Rust QA host.');
  }
  await populateRemoteHost(root);
  const configuration: QaRemoteConfiguration = {
    protocol: 1, hostId: 'windows-real-host-qa', clientPeer: { id: 'n-mobile-loopback', hostname: 'loopback-phone' },
    hmacSecret, root, files: ['code.ts', 'README.md', 'index.html', 'local.js', 'style.css', 'image.png', 'transfer.bin', 'host-subfolder/nested.txt'],
  };
  const audit: QaRequest[] = [], controlToken = randomBytes(32).toString('hex');
  const marker = async (name: string) => {
    try { return (await stat(path.join(controlDir, name))).isFile(); }
    catch (error) {
      if (error instanceof Error && 'code' in error && error.code === 'ENOENT') return false;
      throw error;
    }
  };
  const status = async () => {
    const code = path.join(root, 'code.ts'), size = (await stat(code)).size;
    return { hostPid: process.ppid, hostPlatform: process.platform, root,
      approved: await marker('approved') ? [configuration.clientPeer.id] : [],
      pending: await marker('pending') ? [configuration.clientPeer] : [], files: await remoteHostSnapshot(root),
      codeText: size <= 65536 ? await readFile(code, 'utf8') : '<larger than QA text status limit>', requests: [...audit] };
  };
  const relay = await startQaRemoteRelay({
    port: 41973, backendUrl: `http://${address}`, configuration, controlToken, status,
    record: request => { audit.push(request); if (audit.length > 8192) audit.shift(); },
    control: async action => {
      if (action === 'shutdown') { setImmediate(() => { void stop(); }); return; }
      await writeFile(path.join(controlDir, action), '', { flag: 'wx' });
      const deadline = Date.now() + 10000;
      while (await marker(action)) {
        if (Date.now() >= deadline) throw new Error(`Rust QA host did not acknowledge ${action}.`);
        await delay(25);
      }
    },
  });
  let stopped = false;
  const stop = async () => {
    if (stopped) return;
    stopped = true;
    await relay.close();
    await writeFile(path.join(runDirectory, 'host-final-state.json'), JSON.stringify(await remoteHostSnapshot(root), null, 2));
  };
  process.once('SIGINT', () => { void stop(); }); process.once('SIGTERM', () => { void stop(); });
  const ready = { hostPid: process.ppid, hostPlatform: process.platform, baseUrl: relay.url, androidBaseUrl: 'http://10.0.2.2:41973',
    root, controlToken, configuration, initialFiles: await remoteHostSnapshot(root),
    coverage: 'Windows Rust host with HMAC, approvals and chunk transfers; QA loopback bypasses TSNet enrollment and dialing.' };
  await writeFile(path.join(runDirectory, 'ready.json'), JSON.stringify(ready), { mode: 0o600, flag: 'wx' });
}
void main().catch(error => { console.error(error); process.exit(1); });
