# Kills the resource guard's chosen processes. Each argument is
# pid:start-ticks:marker. A process is killed only while its start ticks match
# and its environment holds exactly that SHELLFOX_TERMINAL_MARKER. Prints a
# header, "K <pid>" per process signalled, and "END".
export LC_ALL=C PATH=/usr/bin:/bin
for tool in cat grep head wc tr; do
  command -v "$tool" >/dev/null 2>&1 || exit 69
done
printf 'x\000' | grep -az '^x$' >/dev/null || exit 69
started() {
  stat=$(cat "/proc/$1/stat" 2>/dev/null) || return 1
  rest=${stat##*) }
  set -f; set -- $rest; set +f
  [ "$#" -ge 20 ] || return 1
  case "$1" in Z|X|x) return 1;; esac
  shift 19; ticks=$1
}
printf 'SHELLFOX_GUARD_KILL_1\n'
for target in "$@"; do
  pid=${target%%:*}; rest=${target#*:}; start=${rest%%:*}; marker=${rest#*:}
  case "$pid:$start" in *[!0-9:]*|:*|*:|*:*:*) continue;; esac
  started "$pid" && [ "$ticks" = "$start" ] || continue
  size=$(head -c 1048577 "/proc/$pid/environ" 2>/dev/null | wc -c) || continue
  [ "$size" -le 1048576 ] || continue
  entries=$(head -c 1048576 "/proc/$pid/environ" 2>/dev/null | grep -az '^SHELLFOX_TERMINAL_MARKER=' | tr '\000' '\n')
  [ "$entries" = "SHELLFOX_TERMINAL_MARKER=$marker" ] || continue
  # Checked again so that only the gap between this check and kill(1) is
  # left for a PID reuse; sh has no pidfd.
  started "$pid" && [ "$ticks" = "$start" ] || continue
  kill -KILL "$pid" 2>/dev/null && printf 'K %s\n' "$pid"
done
printf 'END\n'
