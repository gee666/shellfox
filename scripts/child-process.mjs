// node:child_process with windowsHide on by default, so scripts and tests
// never open console windows on Windows. Pass windowsHide: false for a
// process that must be seen. tests/unit/hidden-spawn-sites.test.ts keeps
// scripts and tests on this module.
import * as childProcess from 'node:child_process';
import { promisify } from 'node:util';

/** Sets windowsHide in the options argument, inserting one when absent. */
function hidden(rest) {
  const args = [...rest];
  // The options follow the argument list, or replace it when it is omitted.
  const at = Array.isArray(args[0]) || (args[0] == null && args.length > 1) ? 1 : 0;
  const options = args[at];
  if (options == null) args[at] = { windowsHide: true };
  else if (typeof options === 'object') args[at] = { windowsHide: true, ...options };
  else args.splice(at, 0, { windowsHide: true });
  return args;
}
const wrap = run => (file, ...rest) => run(file, ...hidden(rest));

export const spawn = wrap(childProcess.spawn);
export const spawnSync = wrap(childProcess.spawnSync);
export const execFileSync = wrap(childProcess.execFileSync);
export const exec = wrap(childProcess.exec);
export const execSync = wrap(childProcess.execSync);
export const execFile = Object.assign(wrap(childProcess.execFile), {
  [promisify.custom]: wrap(promisify(childProcess.execFile)),
});
