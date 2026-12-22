//! Loopback ports the harness hands out. A lease is a bound socket, so it holds on the whole host whatever temp directory a run uses, and ends with the process.
use crate::e2e::{HarnessError, harness_error};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const FIRST: u16 = 20_000;
const GROUP: u16 = 3;
const GROUPS: u32 = 4_000;
static NEXT: AtomicU32 = AtomicU32::new(0);

/// The port and the one after it are unused and stay reserved until the
/// lease drops. The port before them is the lease.
#[derive(Debug)]
pub struct PortLease {
    port: u16,
    _guard: std::net::TcpListener,
}

impl PortLease {
    pub fn port(&self) -> u16 {
        self.port
    }
}

pub fn reserve() -> Result<PortLease, HarnessError> {
    for _ in 0..GROUPS {
        let group = (std::process::id() % GROUPS + NEXT.fetch_add(1, Relaxed)) % GROUPS;
        let guard_port = u16::try_from(u32::from(FIRST) + group * u32::from(GROUP))
            .map_err(|_| harness_error("free port out of range"))?;
        // Take the lease before probing, so a probe never touches ports another run holds.
        let Ok(guard) = std::net::TcpListener::bind(("127.0.0.1", guard_port)) else {
            continue;
        };
        if available(guard_port + 1) {
            return Ok(PortLease {
                port: guard_port + 1,
                _guard: guard,
            });
        }
    }
    Err(harness_error(
        "no unreserved port below the ephemeral range",
    ))
}

fn available(port: u16) -> bool {
    if let Ok(_primary) = std::net::TcpListener::bind(("127.0.0.1", port)) {
        std::net::TcpListener::bind(("127.0.0.1", port + 1)).is_ok()
    } else {
        false
    }
}
