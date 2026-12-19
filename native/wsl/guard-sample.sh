# The fallback for guard-sample.py when Python fails, with the same output.
# GNU grep -z reads NUL-separated environment entries, so a newline inside a
# value can't fake a marker.
export LC_ALL=C PATH=/usr/bin:/bin
for tool in cat id readlink base64 grep head wc df; do
  command -v "$tool" >/dev/null 2>&1 || exit 69
done
printf 'x\000' | grep -az '^x$' >/dev/null || exit 69
uid=$(id -u) || exit 69
[ "$uid" = "$(id -ru)" ] || exit 69
stat_fields() {
  rest=${1##*) }
  set -f; set -- $rest; set +f
  [ "$#" -ge 20 ] || return 1
  state=$1; parent=$2; shift 19; ticks=$1
  case "$parent:$ticks" in *[!0-9:]*|:*|*:) return 1;; esac
}
total=''; available=''
while read -r label value rest; do
  case "$label" in MemTotal:) total=$value;; MemAvailable:) available=$value;; esac
done < /proc/meminfo
case "$total:$available" in *[!0-9:]*|:*|*:) exit 70;; esac
some=-; full=-
if [ -r /proc/pressure/memory ]; then
  while read -r kind avg rest; do
    case "$kind" in some) some=${avg#avg10=};; full) full=${avg#avg10=};; esac
  done < /proc/pressure/memory
fi
case "$some:$full" in *[!0-9.:]*|:*|*:) some=-; full=-;; esac
disk=$(df -Pk / 2>/dev/null | { read -r header; read -r fs blocks used free rest; printf '%s %s' "$blocks" "$free"; }) || exit 70
set -f; set -- $disk; set +f
case "$1:$2" in *[!0-9:]*|:*|*:) exit 70;; esac
printf 'SHELLFOX_GUARD_1\nM %s %s\nP %s %s\nD %s %s\n' "$total" "$available" "$some" "$full" $(($1 * 1024)) $(($2 * 1024))
n=0
for d in /proc/[0-9]*; do
  n=$((n+1)); [ "$n" -le 20000 ] || exit 70
  pid=${d#/proc/}
  before=$(cat "$d/stat" 2>/dev/null) || { [ ! -d "$d" ] || printf 'E\n'; continue; }
  stat_fields "$before" || { printf 'E\n'; continue; }
  case "$state" in Z|X|x) continue;; esac
  pp=$parent; start=$ticks
  real=''; effective=''; rss=0
  while read -r label a b rest; do
    case "$label" in Uid:) real=$a; effective=$b;; VmRSS:) rss=$a;; esac
  done 2>/dev/null < "$d/status"
  [ "$real" = "$uid" ] && [ "$effective" = "$uid" ] || continue
  case "$rss" in ''|*[!0-9]*) rss=0;; esac
  [ -r "$d/environ" ] || continue
  size=$(head -c 1048577 "$d/environ" 2>/dev/null | wc -c) || continue
  [ "$size" -le 1048576 ] || { printf 'E\n'; continue; }
  marker=$(head -c 1048576 "$d/environ" 2>/dev/null | grep -az '^SHELLFOX_TERMINAL_MARKER=' | base64 -w0)
  [ -n "$marker" ] || continue
  written=-
  while read -r label value rest; do
    [ "$label" = 'write_bytes:' ] && written=$value
  done 2>/dev/null < "$d/io"
  case "$written" in ''|*[!0-9]*) written=-;; esac
  path=$(readlink "$d/exe" 2>/dev/null) && exe=$(printf '%s' "${path% (deleted)}" | base64 -w0) || exe=-
  args=$(head -c 65536 "$d/cmdline" 2>/dev/null | base64 -w0)
  name=${before#*(}; name=${name%)*}; name=$(printf '%s' "$name" | base64 -w0)
  after=$(cat "$d/stat" 2>/dev/null) || continue
  stat_fields "$after" || continue
  case "$state" in Z|X|x) continue;; esac
  [ "$start" = "$ticks" ] || continue
  printf 'R\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$pid" "$pp" "$start" $((rss * 1024)) "$written" "$marker" "$name" "$exe" "$args"
done
printf 'END\n'
