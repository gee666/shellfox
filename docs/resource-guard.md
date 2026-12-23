# Resource guard

Coding agents in several tabs can use up a machine's memory or disk until it stops answering. The resource guard watches both. When they run short it types a warning into the agents' terminals. When they get critical it kills one process or container the agents started, tells the agent that owned it, and checks again.

It is off by default. Turn it on in Settings > Agents > Resource guard, or with `shellfox settings update --input '{"resourceGuard":{"enabled":true}}'`. While it is off the host starts no thread and reads nothing. `shellfox host resource-guard` prints the levels, the last 50 actions and any held messages. The desktop shows a dot in the sidebar toolbar, yellow at warn and red at critical. Clicking the dot opens the log.

## Config

The YAML under the switch is the whole config. Save checks it and names the line of the first problem. Reset to defaults restores the copy that ships in `crates/shellfox-core/resources/resource-guard.yaml`. A field left out keeps its default, so a config saved now still works after an update adds fields. `resourceGuard.config` is null while the shipped default is in use.

A saved change applies to the running guard within a second or two; nothing needs a restart. The guard keeps its levels and whom it warned. If the warning's text changed during a shortage, working agents hear it again in the new words. New thresholds judge the current level afresh, so a shortage they end sends its all-clear. Messages still waiting use the new text.

Memory counts available memory, not used memory: MemAvailable on Linux, `ullAvailPhys` on Windows, and free, inactive and purgeable pages on macOS. Linux memory pressure (PSI `full avg10` of 10% or more) and macOS's warn pressure level raise a warning before the thresholds do. A threshold is a percentage of the total or a size such as `2GB`. Where both apply, the stricter one wins, so `min_available: 2GB` lifts a 5% kill threshold on a small machine. A level only returns to normal at `clear_above_*`, so a value hovering at the warning line doesn't flap.

Disk thresholds default to sizes: a warning below 10 GB free, a kill below 2 GB, normal again above 20 GB. A percentage would call a terabyte disk with 100 GB free low. `disk.paths: auto` covers the system drive, the home folder, Shellfox's data folder and every tab's folder. On Windows it adds the drives holding WSL's virtual disks. `warn_minutes_to_full` warns early when free space would run out within that many minutes at the rate it fell over the last five.

## Who hears what

The guard types only into working agent tabs: an enabled Settings > Agents rule matches a running process and the tab's dot flashes green. Idle agents are left alone, since a message would wake them and cost a turn. A tab whose shell has the foreground never gets text, because the text would run as a command.

- A warning goes to every working agent, asking it to clean up what it no longer needs and keep working. Any of them may find something to free. Each agent hears a level once: when the resource turns low, and again only if it turns critical. A value creeping from 90% to 91% sends nothing. An agent that starts working mid-shortage hears the current level once.
- "Killed" goes to the tab that started the victim. A container that no tab can be tied to is announced to every working agent.
- The all-clear goes to the tabs that were warned or lost a process, if they are working.

No message asks an agent to wait for the all-clear: an agent that stops to wait goes idle and would never hear it.

A message still queued when its tab goes idle is dropped.

The host types the text and then, 200 ms later, Enter. It needs no controller lease, so the desktop, phone or CLI that holds the tab keeps control. Messages start with `messages.prefix` and fit on one line.

If the user's last keystroke in a tab was anything but Enter, Ctrl+C or Ctrl+U, the agent's input probably holds a half-typed draft. Typed text would join it. The message waits instead: the tab shows a yellow dot and, when active, a banner with the text. It goes out once the user submits or clears the draft, after a check that started later still finds the agent, and only while the agent works. An all-clear cancels a warning still waiting for the same resource.

## What gets killed

Only processes inside a tab's ownership boundary (the Windows Job, the Linux cgroup or session, the macOS session), processes in WSL that carry a tab's marker, and containers. The guard never kills a tab's shell, a process an agent rule matches, anything in `kill.never`, Shellfox, container engines and their VMs, WSL's own processes or the desktop session. It also spares every process above one of those in its tab, because a kill takes the victim's whole subtree. Processes outside Shellfox count toward the totals but are never killed. The log says so when they hold most of the memory.

For memory the victim is whatever grew most over `growth_window_seconds`, if it grew by at least 64 MB and 1% of the machine. Without such growth, `first` entries go first in list order, then unknown processes (`kill.unknown`), then `later` entries in list order. Within a group the largest goes first, then the newest. Databases sit at the end of `later`: Shellfox can't tell whether one holds data someone needs, but a crash would take it down anyway. For disk the victim is the fastest writer. One victim dies per check, and the next waits `wait_after_kill_seconds`. A kill that fails isn't retried until the next shortage.

Entries match a process name with or without `.exe`, or whole words in its command line, ignoring case. A container matches by name, image and command.

## WSL

On Windows all WSL2 distributions share one VM with its own memory limit, so the guard treats the VM as a second machine with the same thresholds. It measures inside the guest: `/proc/meminfo`, PSI and the guest's root filesystem, plus the Windows drive that holds each distribution's `ext4.vhdx`. Guest processes are tied to tabs by the `SHELLFOX_TERMINAL_MARKER` they inherit, and they die through the guest with `kill`, never by killing `wsl.exe`. Host shortages reach WSL tabs too, since the VM's memory comes out of the host's. WSL shortages reach only WSL tabs and Windows tabs running `wsl`. `wsl.enabled: false` turns this off. See [native/wsl/README.md](../native/wsl/README.md) for the guest scripts.

## Containers

Containers escape process trees: on Linux their parent is containerd-shim, and Docker Desktop on Windows and macOS runs them in a VM. The guard reads the Docker Engine API on its local socket or named pipe: `DOCKER_HOST` when it names one, the usual Docker paths, then Podman's Docker-compatible socket. It gets the same per-container memory as `docker stats`. If no engine answers, the log says so once and the guard retries every minute.

- Docker Desktop and podman machine VMs count as a third machine. Their memory is the VM's total minus what the containers use.
- With Docker Desktop's WSL2 backend the containers belong to the WSL VM, whose memory the guard already measures, so nothing counts twice.
- On Linux the containers' memory is already part of the host's.

A container belongs to a tab when a `docker`, `docker-compose`, `podman`, `podman-compose` or `nerdctl` process ran in exactly one tab when the container was created, or when its Compose working folder is exactly one tab's folder or a parent of it. A killed container gets `docker stop` with 3 seconds' grace, then `docker kill` if it still runs.

## Limits

- SSH tabs and tabs of other machines are skipped. Their processes live elsewhere.
- A Docker Engine running inside a WSL distribution (not Docker Desktop) isn't reachable from Windows. Its containers still count toward the WSL VM's memory but can't be killed.
- macOS has no pidfd, so a PID reused in the instant between the guard's last check and its kill could be hit. The same gap exists in WSL's `guard-kill.sh`.
