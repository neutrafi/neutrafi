use super::*;
use crate::usb_volume::tests::MockTransport;

/// Builds a valid response packet.
pub fn reply(cmd: u32, seq: u16, payload: &[u8]) -> Vec<u8> {
    encode(cmd, seq, payload)
}

#[test]
fn worked_example_monitor_left_minus_20_db() {
    let payload = set_data_payload(LINE_OUT_VOLUME, &(-20_i16).to_le_bytes());
    assert_eq!(payload, [0x34, 0, 0, 0, 0x02, 0, 0, 0, 0xec, 0xff]);
    let seq = 7;
    let packet = encode(CMD_SET_DATA, seq, &payload);
    assert_eq!(
        &packet[..HEADER_LEN],
        &[0x01, 0x00, 0x80, 0x00, 0x0a, 0x00, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(&packet[HEADER_LEN..], &payload[..]);
    let activate = encode(CMD_DATA_CMD, seq + 1, &1_u32.to_le_bytes());
    assert_eq!(
        activate,
        [0x02, 0x00, 0x80, 0x00, 0x04, 0x00, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]
    );
}

#[test]
fn validator_accepts_echo_and_rejects_each_fault() {
    let ok = reply(CMD_GET_DATA, 5, &[1, 2]);
    assert_eq!(validate(&ok, CMD_GET_DATA, 5, 2), Ok(&[1_u8, 2][..]));
    assert_eq!(
        validate(&ok[..17], CMD_GET_DATA, 5, 2),
        Err(PacketError::Short)
    );
    assert_eq!(
        validate(&ok, CMD_SET_DATA, 5, 2),
        Err(PacketError::Mismatch)
    );
    assert_eq!(
        validate(&ok, CMD_GET_DATA, 6, 2),
        Err(PacketError::Mismatch)
    );
    assert_eq!(validate(&ok, CMD_GET_DATA, 5, 1), Err(PacketError::Size));
    let mut error = ok.clone();
    error[8] = 9;
    assert_eq!(
        validate(&error, CMD_GET_DATA, 5, 2),
        Err(PacketError::Device(9))
    );
    let mut pad = ok.clone();
    pad[12] = 1;
    assert_eq!(
        validate(&pad, CMD_GET_DATA, 5, 2),
        Err(PacketError::Device(1))
    );
    // Init: a seq-1 request may come back as seq 0, but only seq 1.
    let zero = reply(CMD_INIT_1, 0, &[]);
    assert!(validate(&zero, CMD_INIT_1, 1, 0).is_ok());
    assert_eq!(
        validate(&zero, CMD_INIT_1, 2, 0),
        Err(PacketError::Mismatch)
    );
    assert!(PacketError::Mismatch.retryable() && PacketError::Short.retryable());
    assert!(!PacketError::Size.retryable() && !PacketError::Device(1).retryable());
}

#[test]
fn level_db_tapers_over_integer_db() {
    assert_eq!(level_db(0.0), -127);
    assert_eq!(level_db(1.0), 0);
    assert_eq!(level_db(7.0), 0);
    assert_eq!(db_level(-127), 0.0);
    assert_eq!(db_level(0), 1.0);
    for db in -127..=0 {
        assert_eq!(level_db(db_level(db)), db);
    }
}

/// Simulated Scarlett2 config memory behind the mock transport.
pub struct Sim {
    pub memory: Vec<u8>,
    pub pending: Option<Vec<u8>>,
    /// Number of RX attempts that return a stale packet before the real one.
    pub stale: usize,
    pub sticky_hw: bool,
    pub commands: Vec<(u32, Vec<u8>)>,
}

impl Sim {
    pub fn new() -> Self {
        Self {
            memory: vec![0; 0x100],
            pending: None,
            stale: 0,
            sticky_hw: false,
            commands: Vec::new(),
        }
    }

    pub fn handle(
        &mut self,
        request: &ControlRequest,
        data: &mut [u8],
    ) -> Result<usize, DeviceError> {
        match (request.bm_request_type, request.b_request) {
            (0xA1, 0) => Ok(data.len()),
            (0x21, 2) => {
                let cmd = u32::from_le_bytes(data[0..4].try_into().unwrap());
                let seq = u16::from_le_bytes([data[6], data[7]]);
                let payload = data[HEADER_LEN..].to_vec();
                self.commands.push((cmd, payload.clone()));
                let body = match cmd {
                    CMD_INIT_2 => vec![0; INIT_2_RESPONSE],
                    CMD_GET_DATA => {
                        let offset = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
                        let size = u32::from_le_bytes(payload[4..8].try_into().unwrap()) as usize;
                        self.memory[offset..offset + size].to_vec()
                    }
                    CMD_SET_DATA => {
                        let offset = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
                        let bytes = &payload[8..];
                        let locked = self.sticky_hw && offset == SW_HW_SWITCH as usize;
                        if !locked {
                            self.memory[offset..offset + bytes.len()].copy_from_slice(bytes);
                        }
                        Vec::new()
                    }
                    _ => Vec::new(),
                };
                let reply_seq = if cmd == CMD_INIT_1 { 0 } else { seq };
                self.pending = Some(reply(cmd, reply_seq, &body));
                Ok(data.len())
            }
            (0xA1, 3) => {
                if self.stale > 0 {
                    self.stale -= 1;
                    let stale = reply(0xdead, 0, &vec![0; data.len() - HEADER_LEN]);
                    data.copy_from_slice(&stale);
                    return Ok(data.len());
                }
                let pending = self.pending.take().expect("RX without TX");
                data[..pending.len()].copy_from_slice(&pending);
                Ok(pending.len())
            }
            other => panic!("unexpected request {other:?}"),
        }
    }
}

fn sim_transport(sim: Sim) -> MockTransport<Sim> {
    MockTransport::new(sim, |sim, request, data| sim.handle(request, data))
}

fn set_offsets(sim: &Sim) -> Vec<u32> {
    sim.commands
        .iter()
        .filter(|(cmd, _)| *cmd == CMD_SET_DATA)
        .map(|(_, payload)| u32::from_le_bytes(payload[0..4].try_into().unwrap()))
        .collect()
}

#[test]
fn init_sends_step0_pause_init1_init2_with_seq_one() {
    let mut transport = sim_transport(Sim::new());
    let mut device = Device::new(3, find_model(0x8203).unwrap());
    device.init(&mut transport).unwrap();
    let requests = &transport.requests;
    assert_eq!(
        (
            requests[0].bm_request_type,
            requests[0].b_request,
            requests[0].w_length
        ),
        (0xA1, 0, 24)
    );
    assert!(requests.iter().all(|r| r.w_index == 3 && r.w_value == 0));
    assert_eq!(transport.sleeps[0], Duration::from_millis(20));
    // INIT_1 and INIT_2 both go out with seq 1.
    let tx = requests.iter().filter(|r| r.b_request == 2).count();
    assert_eq!(tx, 2);
    assert_eq!(transport.payloads[1][6], 1);
    assert_eq!(transport.payloads[3][6], 1);
    assert_eq!(transport.payloads[3][0], 0x02);
    // RX wLength = header + expected reply (84 for INIT_2).
    assert_eq!(requests[4].w_length, 16 + 84);
    // A second init is a no-op.
    let count = transport.requests.len();
    device.init(&mut transport).unwrap();
    assert_eq!(transport.requests.len(), count);
}

#[test]
fn rx_retries_on_stale_reply_with_backoff() {
    let mut sim = Sim::new();
    sim.memory[0x34..0x36].copy_from_slice(&(-30_i16).to_le_bytes());
    let mut transport = sim_transport(sim);
    let mut device = Device::new(0, find_model(0x8203).unwrap());
    device.init(&mut transport).unwrap();
    transport.state.stale = 3;
    transport.sleeps.clear();
    assert_eq!(device.read_db(&mut transport).unwrap(), -30);
    assert_eq!(
        transport.sleeps,
        vec![
            Duration::from_millis(5),
            Duration::from_millis(10),
            Duration::from_millis(20)
        ]
    );
}

#[test]
fn rx_gives_up_after_the_backoff_budget() {
    let mut transport = sim_transport(Sim::new());
    let mut device = Device::new(0, find_model(0x8203).unwrap());
    device.init(&mut transport).unwrap();
    transport.state.stale = 100;
    transport.sleeps.clear();
    assert!(device.read_db(&mut transport).is_err());
    let total: Duration = transport.sleeps.iter().sum();
    assert!(total <= Duration::from_millis(500), "{total:?}");
    assert_eq!(transport.sleeps.len(), RX_BACKOFF_MS.len());
}

#[test]
fn rx_device_error_is_final() {
    let mut transport = MockTransport::new(Sim::new(), |sim, request, data| {
        let length = sim.handle(request, data)?;
        if request.b_request == 3 {
            data[8] = 1; // error field
        }
        Ok(length)
    });
    let mut device = Device::new(0, find_model(0x8203).unwrap());
    assert!(device.init(&mut transport).is_err());
    assert!(transport.sleeps.len() == 1, "only the 20 ms init pause");
}

#[test]
fn no_switch_model_reads_and_writes_line_out_only() {
    let mut sim = Sim::new();
    sim.memory[0x34..0x36].copy_from_slice(&(-10_i16).to_le_bytes());
    let mut transport = sim_transport(sim);
    let mut device = Device::new(0, find_model(0x8212).unwrap());
    assert_eq!(device.read_db(&mut transport).unwrap(), -10);
    device.write_db(&mut transport, -20).unwrap();
    assert_eq!(set_offsets(&transport.state), vec![0x34, 0x36]);
    assert_eq!(
        &transport.state.memory[0x34..0x38],
        &[0xec, 0xff, 0xec, 0xff]
    );
    // Index 2 untouched.
    assert_eq!(&transport.state.memory[0x38..0x3a], &[0, 0]);
    // Each SET_DATA is followed by DATA_CMD activate 1.
    let data_cmds: Vec<&Vec<u8>> = transport
        .state
        .commands
        .iter()
        .filter(|(cmd, _)| *cmd == CMD_DATA_CMD)
        .map(|(_, p)| p)
        .collect();
    assert_eq!(data_cmds, vec![&vec![1, 0, 0, 0], &vec![1, 0, 0, 0]]);
    assert_eq!(device.read_db(&mut transport).unwrap(), -20);
}

#[test]
fn hw_mode_reads_master_and_switches_to_sw_without_a_jump() {
    let mut sim = Sim::new();
    let n = 10;
    sim.memory[0x66..0x66 + n].fill(1); // all outputs on the knob
    sim.memory[0x76..0x78].copy_from_slice(&(-25_i16).to_le_bytes());
    sim.memory[0x31] = 1; // mute button pressed
    sim.memory[0x32] = 0; // dim off
    sim.memory[0x34..0x36].copy_from_slice(&(-60_i16).to_le_bytes());
    let mut transport = sim_transport(sim);
    let mut device = Device::new(0, find_model(0x8215).unwrap());
    assert_eq!(device.read_db(&mut transport).unwrap(), -25);
    device.write_db(&mut transport, -12).unwrap();
    let state = &transport.state;
    // Line out 0 = master first (no jump), mute kept, switch to SW, then index 1, then levels.
    assert_eq!(
        set_offsets(state),
        vec![0x34, 0x5c, 0x66, 0x36, 0x5d, 0x67, 0x34, 0x36]
    );
    let activates: Vec<u8> = state
        .commands
        .iter()
        .filter(|(cmd, _)| *cmd == CMD_DATA_CMD)
        .map(|(_, p)| p[0])
        .collect();
    assert_eq!(activates, vec![1, 1, 3, 1, 1, 3, 1, 1]);
    let first_volume = state
        .commands
        .iter()
        .find(|(cmd, _)| *cmd == CMD_SET_DATA)
        .map(|(_, p)| i16::from_le_bytes([p[8], p[9]]));
    assert_eq!(first_volume, Some(-25));
    assert_eq!(
        &state.memory[0x5c..0x5e],
        &[1, 1],
        "mute follows the mute button"
    );
    assert_eq!(&state.memory[0x66..0x68], &[0, 0]);
    assert_eq!(state.memory[0x68], 1, "output 3 stays on HW");
    assert!(set_offsets(state).iter().all(|offset| *offset < 0x90));
    assert_eq!(device.read_db(&mut transport).unwrap(), -12);
}

#[test]
fn locked_hw_switch_errors_before_writing_a_level() {
    let mut sim = Sim::new();
    sim.memory[0x66..0x68].fill(1);
    sim.sticky_hw = true;
    let mut transport = sim_transport(sim);
    let mut device = Device::new(0, find_model(0x8214).unwrap());
    let error = device.write_db(&mut transport, -6).unwrap_err();
    assert!(error.to_string().contains("Focusrite Control"), "{error}");
    // Only the no-jump switch writes went out; the -6 dB level was not written.
    let has_minus_six = transport
        .state
        .commands
        .iter()
        .filter(|(cmd, p)| *cmd == CMD_SET_DATA && p[0] == 0x34)
        .any(|(_, p)| i16::from_le_bytes([p[8], p[9]]) == -6);
    assert!(!has_minus_six);
}

#[test]
fn speaker_switching_on_blocks_the_switch_without_any_write() {
    let mut sim = Sim::new();
    sim.memory[0x66..0x68].fill(1);
    sim.memory[0xa0] = 1;
    let mut transport = sim_transport(sim);
    let mut device = Device::new(0, find_model(0x8215).unwrap());
    assert!(device.write_db(&mut transport, -6).is_err());
    assert!(set_offsets(&transport.state).is_empty());
    // Models without speaker switching never read 0xa0.
    let mut sim = Sim::new();
    sim.memory[0x66..0x68].fill(1);
    sim.memory[0xa0] = 1;
    let mut transport = sim_transport(sim);
    let mut device = Device::new(0, find_model(0x8201).unwrap());
    device.write_db(&mut transport, -6).unwrap();
}

#[test]
fn gen4_4i4_is_read_only() {
    let mut sim = Sim::new();
    sim.memory[0x32..0x34].copy_from_slice(&(-40_i16).to_le_bytes());
    let mut transport = sim_transport(sim);
    let mut device = Device::new(0, find_model(0x821a).unwrap());
    assert_eq!(device.read_db(&mut transport).unwrap(), -40);
    assert!(device.write_db(&mut transport, -10).is_err());
    assert!(set_offsets(&transport.state).is_empty());
}

#[test]
fn writes_above_the_volume_block_are_refused() {
    let mut transport = sim_transport(Sim::new());
    let mut device = Device::new(0, find_model(0x8201).unwrap());
    device.init(&mut transport).unwrap();
    assert!(device.set(&mut transport, 0x9c, &[1], 1).is_err());
    assert!(device.set(&mut transport, 0x8f, &[0, 0], 1).is_err());
    assert!(set_offsets(&transport.state).is_empty());
}
