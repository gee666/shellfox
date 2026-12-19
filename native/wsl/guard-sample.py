import base64
import errno
import os

# The resource guard's view of a WSL guest: the VM's memory and pressure, the
# root filesystem, and this account's processes that carry
# SHELLFOX_TERMINAL_MARKER. Nothing is passed in. Format: a header, M, P and D
# lines, one R line per process, "E" for a process that could not be read, and
# "END". Text fields are base64, "-" for an unreadable executable.
FIELD = 65536
ENVIRON = 1048576
MARKER = b'SHELLFOX_TERMINAL_MARKER='


def read(path, limit):
    with open(path, 'rb') as file:
        data = file.read(limit + 1)
    if len(data) > limit:
        raise OverflowError(path)
    return data


def stat(directory):
    data = read(directory + '/stat', FIELD)
    fields = data[data.rfind(b')') + 2:].split()
    return fields[0], int(fields[1]), int(fields[19]), data[data.find(b'(') + 1:data.rfind(b')')]


def field(lines, label):
    return next(line.split()[1:] for line in lines if line.startswith(label))


def pressure():
    try:
        lines = read('/proc/pressure/memory', 4096).decode('ascii').splitlines()
        values = [float(field(lines, kind)[0].split('=')[1]) for kind in ('some ', 'full ')]
        return 'P %.2f %.2f' % tuple(values)
    except (OSError, OverflowError, ValueError, IndexError, StopIteration):
        return 'P - -'


def encode(data):
    return base64.b64encode(data).decode('ascii')


uid = os.getuid()
if uid != os.geteuid():
    raise SystemExit(3)
memory = read('/proc/meminfo', FIELD).decode('ascii').splitlines()
disk = os.statvfs('/')
lines = [
    'SHELLFOX_GUARD_1',
    'M %d %d' % (int(field(memory, 'MemTotal:')[0]), int(field(memory, 'MemAvailable:')[0])),
    pressure(),
    'D %d %d' % (disk.f_blocks * disk.f_frsize, disk.f_bavail * disk.f_frsize),
]
pids = [name for name in os.listdir('/proc') if name.isdigit()]
if len(pids) > 20000:
    raise SystemExit(4)
for pid in pids:
    directory = '/proc/' + pid
    try:
        state, parent, ticks, name = stat(directory)
        status = read(directory + '/status', FIELD).splitlines()
        users = field(status, b'Uid:')[0:2]
    except OSError as error:
        if error.errno not in (errno.ENOENT, errno.ESRCH):
            lines.append('E')
        continue
    except (OverflowError, ValueError, IndexError, StopIteration):
        lines.append('E')
        continue
    if state in (b'Z', b'X', b'x') or not all(int(user) == uid for user in users):
        continue
    try:
        environ = read(directory + '/environ', ENVIRON).split(b'\0')
    except OverflowError:
        lines.append('E')
        continue
    except OSError:
        continue
    markers = b'\0'.join(entry for entry in environ if entry.startswith(MARKER))
    if not markers:
        continue
    try:
        rss = int(field(status, b'VmRSS:')[0]) * 1024
    except (ValueError, IndexError, StopIteration):
        rss = 0
    try:
        io = read(directory + '/io', 4096).splitlines()
        written = str(int(field(io, b'write_bytes:')[0]))
    except (OSError, OverflowError, ValueError, IndexError, StopIteration):
        written = '-'
    try:
        executable = os.readlink(os.fsencode(directory + '/exe'))
        if executable.endswith(b' (deleted)'):
            executable = executable[:-10]
        executable = encode(executable)
    except OSError:
        executable = '-'
    try:
        with open(directory + '/cmdline', 'rb') as file:
            argv = file.read(FIELD)
        after = stat(directory)
    except (OSError, OverflowError, ValueError, IndexError):
        continue
    if after[0] in (b'Z', b'X', b'x') or after[2] != ticks:
        continue
    lines.append('\t'.join(['R', pid, str(parent), str(ticks), str(rss), written,
                            encode(markers), encode(name), executable, encode(argv)]))
lines.append('END')
print('\n'.join(lines))
