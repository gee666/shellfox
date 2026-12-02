import path from 'node:path';
import { access, stat } from 'node:fs/promises';
import { spawn } from 'node:child_process';
import { z } from 'zod';
import { CliUsageError } from '../../cli/arguments';

export interface DesktopLaunchConfig { executable: string; args: string[]; env: Record<string, string> }
export function launchConfig(executable: string, args: string[], env: Record<string, string>): string {
  return Buffer.from(JSON.stringify({ executable, args, env } satisfies DesktopLaunchConfig)).toString('base64');
}
/** Launch only after the CLI has parsed globals. */
export async function dispatchDesktopLaunch(args: string[]): Promise<number | null> {
  if (process.env.SHELLFOX_HEADLESS === '1' || !process.env.SHELLFOX_CLI_LAUNCH) return null;
  const command = (args[0] ?? '').toLowerCase();
  if (args.slice(1).some(arg => ['--help', '-h', 'help'].includes(arg))) return null;
  if (!['start', 'add', 'new', 'create'].includes(command)) return null;
  const config = z.object({ executable: z.string().min(1), args: z.array(z.string()), env: z.record(z.string(), z.string()) }).strict()
    .parse(JSON.parse(Buffer.from(process.env.SHELLFOX_CLI_LAUNCH, 'base64').toString('utf8')));
  if (args.length > 2) throw new CliUsageError('Usage: shellfox start [path]');
  const folder = path.resolve(args[1] || '.');
  if (!(await stat(folder)).isDirectory()) throw new Error('Directory not found: ' + folder);
  await access(config.executable);
  const env = { ...process.env, ...config.env }; delete env.ELECTRON_RUN_AS_NODE;
  delete env.SHELLFOX_CLI_LAUNCH;
  return new Promise((resolve, reject) => {
    const child = spawn(config.executable, [...config.args, 'start', folder], { cwd: process.cwd(), env, detached: true, stdio: 'ignore', shell: false });
    child.once('error', reject);
    child.once('spawn', () => { child.unref(); process.stdout.write('Shellfox: started session in ' + JSON.stringify(folder) + '\n'); resolve(0); });
  });
}
