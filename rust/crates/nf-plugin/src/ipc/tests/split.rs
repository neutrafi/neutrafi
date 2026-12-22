//! A desktop that answers slowly.

use super::*;

/// Serves `parts` one read at a time, with a read timeout between them.
struct SlowDesktop {
    parts: std::collections::VecDeque<Vec<u8>>,
    timeout_next: bool,
}

impl Read for SlowDesktop {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if std::mem::take(&mut self.timeout_next) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let Some(part) = self.parts.pop_front() else {
            return Ok(0);
        };
        buffer[..part.len()].copy_from_slice(&part);
        self.timeout_next = true;
        Ok(part.len())
    }
}

#[test]
fn a_message_split_by_a_read_timeout_arrives_whole() {
    let parts = [
        &b"{\"type\":\"hello\",\"vers"[..],
        b"ion\":1,\"protocol\":\"neutrafi.plugin-ipc\"}\n",
        b"{\"type\":\"status\",\"systemwideCorr",
        b"ectionActive\":true,\"activeProfileId\":\"studio\"}\n",
    ];
    let (_sender, receiver) = mpsc::channel();
    let shared = Arc::new(Mutex::new(IpcSnapshot::default()));
    run_stream(
        SlowDesktop {
            parts: parts.map(<[u8]>::to_vec).into(),
            timeout_next: false,
        },
        Vec::new(),
        &shared,
        &receiver,
        &Arc::new(AtomicBool::new(false)),
    )
    .expect("a slow desktop is still a desktop");
    assert_eq!(
        shared
            .lock()
            .expect("snapshot")
            .systemwide_correction_active(),
        Some(true)
    );
}
