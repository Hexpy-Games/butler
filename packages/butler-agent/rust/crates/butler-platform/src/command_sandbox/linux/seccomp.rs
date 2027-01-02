//! The Unix-socket deny and metadata mutations not mediated by Landlock.
use nix::libc;
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule,
};

use super::Error;

/// Metadata policy for chmod, chown and xattr calls. Landlock mediates none of them.
#[derive(Clone, Copy)]
pub(super) enum Metadata {
    /// Refuse all metadata changes for read-only commands, Tier M, and
    /// runs with an unmasked protected path.
    Denied,
    /// Allow ordinary permission bits for Tier L project commands. Without
    /// read-only mounts, this also reaches the user's own files outside the
    /// project, whose contents stay out of reach.
    Modes,
    /// Allow metadata calls on M+, where the VFS refuses them outside writable roots.
    Open,
}

fn socketpair_denials() -> Result<Vec<SeccompRule>, Error> {
    // Only anonymous connected AF_UNIX pairs: multiprocessing.Pipe and similar
    // local workers need duplex IPC, and Rust's process spawning (Cargo) passes
    // a pidfd over a SEQPACKET pair. Connected stream/seqpacket sockets ignore
    // a sendto address and cannot reconnect (EISCONN). Datagram
    // pairs can address an external peer, so those are deliberately excluded.
    let flags = [
        0,
        libc::SOCK_CLOEXEC,
        libc::SOCK_NONBLOCK,
        libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
    ];
    let types = [libc::SOCK_STREAM, libc::SOCK_SEQPACKET]
        .into_iter()
        .flat_map(|kind| flags.map(|flags| kind | flags))
        .map(|kind| -> Result<_, Error> {
            Ok(SeccompCondition::new(
                1,
                SeccompCmpArgLen::Dword,
                SeccompCmpOp::Ne,
                u64::try_from(kind)?,
            )?)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(vec![
        SeccompRule::new(vec![SeccompCondition::new(
            0,
            SeccompCmpArgLen::Dword,
            SeccompCmpOp::Ne,
            libc::AF_UNIX as u64,
        )?])?,
        SeccompRule::new(types)?,
        SeccompRule::new(vec![SeccompCondition::new(
            2,
            SeccompCmpArgLen::Dword,
            SeccompCmpOp::Ne,
            0,
        )?])?,
    ])
}

fn unix_socket_denial() -> Result<Vec<SeccompRule>, Error> {
    Ok(vec![SeccompRule::new(vec![SeccompCondition::new(
        0,
        SeccompCmpArgLen::Dword,
        SeccompCmpOp::Eq,
        libc::AF_UNIX as u64,
    )?])?])
}

fn ioctl_denials() -> Result<Vec<SeccompRule>, Error> {
    // These generic kernel requests change only the calling process's fd
    // close-on-exec/nonblocking flags, never file metadata or device state.
    // In particular, stream IPC needs FIONBIO to select blocking behavior.
    let conditions = [libc::FIOCLEX, libc::FIONCLEX, libc::FIONBIO]
        .into_iter()
        .map(|request| -> Result<_, Error> {
            Ok(SeccompCondition::new(
                1,
                SeccompCmpArgLen::Dword,
                SeccompCmpOp::Ne,
                u64::from(u32::try_from(request)?),
            )?)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(vec![SeccompRule::new(conditions)?])
}

fn special_mode_denial(argument: u8) -> Result<Vec<SeccompRule>, Error> {
    // Setuid and setgid bits would let other accounts run a file with the user's rights.
    [u64::from(libc::S_ISUID), u64::from(libc::S_ISGID)]
        .into_iter()
        .map(|bit| {
            Ok(SeccompRule::new(vec![SeccompCondition::new(
                argument,
                SeccompCmpArgLen::Dword,
                SeccompCmpOp::MaskedEq(bit),
                bit,
            )?])?)
        })
        .collect()
}

pub(super) fn filter(metadata: Metadata) -> Result<BpfProgram, Error> {
    let ioctl = ioctl_denials()?;
    let mut rules = Vec::new();
    if !matches!(metadata, Metadata::Open) {
        rules.extend(
            metadata_syscalls()
                .into_iter()
                .map(|number| (number, vec![])),
        );
        for (number, argument) in mode_syscalls() {
            let denial = if matches!(metadata, Metadata::Modes) {
                special_mode_denial(argument)?
            } else {
                vec![]
            };
            rules.push((number, denial));
        }
    }
    rules.extend([
        (libc::SYS_setsid, vec![]),
        (libc::SYS_setpgid, vec![]),
        (libc::SYS_unshare, vec![]),
        (libc::SYS_setns, vec![]),
        (libc::SYS_mount, vec![]),
        (libc::SYS_umount2, vec![]),
        (libc::SYS_move_mount, vec![]),
        (libc::SYS_open_tree, vec![]),
        (libc::SYS_fsopen, vec![]),
        (libc::SYS_fsconfig, vec![]),
        (libc::SYS_fspick, vec![]),
        (libc::SYS_fsmount, vec![]),
        (libc::SYS_mount_setattr, vec![]),
        (libc::SYS_pivot_root, vec![]),
        (libc::SYS_chroot, vec![]),
        (libc::SYS_clone, super::process::clone_denials()?),
        // Network is open; only Unix sockets stay closed: they reach services
        // that run commands outside the sandbox (systemd --user, Docker).
        // seccomp cannot see paths, so every AF_UNIX socket() is denied; no
        // other AF_UNIX socket exists but a connected pair, which cannot reconnect.
        (libc::SYS_socket, unix_socket_denial()?),
        (libc::SYS_io_uring_setup, vec![]),
        // Landlock's device right does not cover filesystem ioctls that alter
        // regular-file metadata. Deny driver/filesystem commands while
        // allowing only local descriptor flags needed by ordinary IPC.
        (libc::SYS_ioctl, ioctl.clone()),
    ]);
    rules.push((libc::SYS_socketpair, socketpair_denials()?));
    #[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
    {
        const X32_SYSCALL_BIT: i64 = 0x4000_0000;
        rules.extend(
            rules
                .clone()
                .into_iter()
                .map(|(number, conditions)| (number | X32_SYSCALL_BIT, conditions)),
        );
        // x32 ioctl has a distinct compat entry, beyond the common table.
        const X32_IOCTL: i64 = 514;
        rules.push((X32_IOCTL | X32_SYSCALL_BIT, ioctl));
    }
    Ok(SeccompFilter::new(
        rules.into_iter().collect(),
        SeccompAction::Allow,
        SeccompAction::Errno(libc::EPERM as u32),
        std::env::consts::ARCH.try_into()?,
    )?
    .try_into()?)
}

fn mode_syscalls() -> Vec<(i64, u8)> {
    const FCHMODAT2: i64 = 452;
    let calls = [
        (libc::SYS_fchmod, 1),
        (libc::SYS_fchmodat, 2),
        (FCHMODAT2, 2),
    ];
    #[cfg(target_arch = "x86_64")]
    let legacy = [(libc::SYS_chmod, 1)];
    #[cfg(not(target_arch = "x86_64"))]
    let legacy = [];
    calls.into_iter().chain(legacy).collect()
}

fn metadata_syscalls() -> Vec<i64> {
    // Linux's generic syscall table assigns these since 6.5/6.13; libc does not
    // yet expose them on all supported targets. Filter them on older hosts too.
    const SETXATTRAT: i64 = 463;
    const REMOVEXATTRAT: i64 = 466;
    let calls = [
        libc::SYS_fchown,
        libc::SYS_fchownat,
        libc::SYS_setxattr,
        libc::SYS_lsetxattr,
        libc::SYS_fsetxattr,
        libc::SYS_removexattr,
        libc::SYS_lremovexattr,
        libc::SYS_fremovexattr,
        SETXATTRAT,
        REMOVEXATTRAT,
    ];
    #[cfg(target_arch = "x86_64")]
    let legacy = [libc::SYS_chown, libc::SYS_lchown];
    #[cfg(not(target_arch = "x86_64"))]
    let legacy = [];
    calls.into_iter().chain(legacy).collect()
}

pub(super) fn apply(metadata: Metadata) -> Result<(), Error> {
    super::process::apply()?;
    seccompiler::apply_filter(&filter(metadata)?)?;
    Ok(())
}
