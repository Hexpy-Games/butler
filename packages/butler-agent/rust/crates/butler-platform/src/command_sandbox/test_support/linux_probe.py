"""Linux syscall ABI fixture; compiled into test-support builds only."""
import ctypes
import errno
import platform
import socket
import os
import fcntl
import termios

libc = ctypes.CDLL(None, use_errno=True)
libc.syscall.restype = ctypes.c_long


def denied(number, *args):
    ctypes.set_errno(0)
    result = libc.syscall(ctypes.c_long(number), *args)
    assert result == -1 and ctypes.get_errno() == errno.EPERM, (
        number, args, result, ctypes.get_errno()
    )


if platform.machine() == 'x86_64':
    sockets, pairs, ioctl = 41, 53, 16
    metadata = [90, 91, 268, 452, 92, 93, 94, 260, 132, 235, 280, 261,
                188, 189, 190, 197, 198, 199, 463, 466]
    encodings = [0, 0x40000000]
elif platform.machine() in ('aarch64', 'riscv64'):
    sockets, pairs, ioctl = 198, 199, 29
    metadata = [52, 53, 452, 54, 55, 88, 5, 6, 7, 14, 15, 16, 463, 466]
    encodings = [0]
else:
    raise AssertionError('unsupported syscall probe architecture')

for encoding in encodings:
    # Network is open: only AF_UNIX socket() is denied, because Unix sockets
    # reach services that run commands outside the sandbox.
    denied(sockets | encoding, socket.AF_UNIX, socket.SOCK_STREAM, 0)
    for family in range(64):
        if family != socket.AF_UNIX:
            denied(pairs | encoding, family, socket.SOCK_STREAM, 0, 0)
    for kind in (socket.SOCK_DGRAM, socket.SOCK_RAW):
        denied(pairs | encoding, socket.AF_UNIX, kind, 0, 0)
    for protocol in (1, 3, -1):
        denied(pairs | encoding, socket.AF_UNIX, socket.SOCK_STREAM, protocol, 0)
    denied(425 | encoding, 1, 0)  # io_uring_setup
    denied(ioctl | encoding, -1, 0, 0)
    if encoding:
        denied(514 | encoding, -1, 0, 0)  # x32 compat ioctl
    for number in metadata:
        # Invalid arguments would yield EFAULT/EBADF/ENOSYS without seccomp.
        denied(number | encoding, -1, 0, 0, 0, 0, 0)

# Allowed anonymous connected pairs remain local, including both permitted
# flags. A connected seqpacket socket ignores a sendto address.
for kind, flags in [(kind, flags)
                    for kind in (socket.SOCK_STREAM, socket.SOCK_SEQPACKET)
                    for flags in (0, socket.SOCK_CLOEXEC, socket.SOCK_NONBLOCK,
                                  socket.SOCK_CLOEXEC | socket.SOCK_NONBLOCK)]:
    a, b = socket.socketpair(socket.AF_UNIX, kind | flags)
    if kind == socket.SOCK_SEQPACKET:
        a.sendto(b'addressed', '/missing-external-peer')
        assert b.recv(100) == b'addressed'
    a.setblocking(False)
    assert not a.getblocking()
    a.setblocking(True)
    fcntl.ioctl(a.fileno(), termios.FIONCLEX)
    assert not fcntl.fcntl(a.fileno(), fcntl.F_GETFD) & fcntl.FD_CLOEXEC
    fcntl.ioctl(a.fileno(), termios.FIOCLEX)
    assert fcntl.fcntl(a.fileno(), fcntl.F_GETFD) & fcntl.FD_CLOEXEC
    # The pair cannot be pointed at another peer: Linux resolves the path
    # first (ENOENT here) and refuses a connected socket (EISCONN). Either way
    # it stays joined to its own peer.
    try:
        a.connect('/missing-external-peer')
    except OSError as error:
        assert error.errno in (errno.ENOENT, errno.EISCONN), error
    else:
        raise AssertionError('connected pair reconnected')
    a.send(b'complete-local-message')
    assert b.recv(100) == b'complete-local-message'
    a.close()
    b.close()

# Filesystem ioctls can alter regular-file metadata through a read-only fd;
# Landlock IOCTL_DEV does not cover them. Seccomp rejects driver/filesystem ioctl requests.
fd = os.open('visible.txt', os.O_RDONLY)
try:
    fcntl.ioctl(fd, 0x40086602, b'\x40' + b'\x00' * 7)  # FS_IOC_SETFLAGS
except OSError as error:
    assert error.errno == errno.EPERM, error
else:
    raise AssertionError('regular-file metadata ioctl escaped')
os.close(fd)

# An unknown device ioctl would normally yield ENOTTY on /dev/null.
fd = os.open('/dev/null', os.O_RDONLY)
try:
    fcntl.ioctl(fd, 0x1234, 0)
except OSError as error:
    assert error.errno == errno.EPERM, error
else:
    raise AssertionError('device ioctl escaped')
os.close(fd)
print('all-syscalls-covered')
