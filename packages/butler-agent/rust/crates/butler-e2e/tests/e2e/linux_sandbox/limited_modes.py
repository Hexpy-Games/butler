"""Permission calls in a Tier L project command: ordinary modes pass seccomp, the rest do not."""
import ctypes
import errno
import platform

libc = ctypes.CDLL(None, use_errno=True)
libc.syscall.restype = ctypes.c_long


def refused(number, *args):
    ctypes.set_errno(0)
    result = libc.syscall(ctypes.c_long(number), *map(ctypes.c_long, args))
    return result == -1 and ctypes.get_errno() == errno.EPERM


# Each call's number and the position of its mode argument.
if platform.machine() == 'x86_64':
    modes = {90: 1, 91: 1, 268: 2, 452: 2}
    others = [92, 93, 94, 260, 188, 189, 190, 197, 198, 199, 463, 466]
    encodings = [0, 0x40000000]
elif platform.machine() in ('aarch64', 'riscv64'):
    modes = {52: 1, 53: 2, 452: 2}
    others = [54, 55, 5, 6, 7, 14, 15, 16, 463, 466]
    encodings = [0]
else:
    raise AssertionError('unsupported syscall probe architecture')

for encoding in encodings:
    for number, position in modes.items():
        for mode in (0o644, 0o755, 0o1777, 0o4755, 0o2755, 0o6000, 0o4755 | 1 << 32):
            # Invalid files: a call seccomp lets through fails with another error.
            args = [-1, 0, 0, 0]
            args[position] = mode
            special = bool(mode & 0o6000)
            assert refused(number | encoding, *args) == special, (number, encoding, oct(mode))
    for number in others:
        assert refused(number | encoding, -1, 0, 0, 0, 0, 0), (number, encoding)
