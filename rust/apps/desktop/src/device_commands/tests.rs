use super::*;

mod app_list;
mod apps;
mod apps_change;
mod format;
mod groups;
mod outputs;
mod routes;
mod routes_in_use;
mod settings;
mod types;

use nf_devices::{sample_output, sample_process, DeviceBackend, FakeBackend};
use std::sync::atomic::{AtomicU64, Ordering};

thread_local! {
    /// The `survey_active` of the outputs at each `measuring_changed`.
    static MEASURING_NOTES: std::cell::RefCell<Vec<bool>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// What a window reads when it hears that a measurement started or ended.
pub(super) fn note_measuring() {
    let service = service_with(vec![sample_output("dev-a", "Main Output")], Vec::new());
    let config = crate::config::OutputsConfig::default();
    let state = build_outputs_state(&service, &mut DeviceSettings::default(), &config);
    let active = state.expect("state").survey_active;
    MEASURING_NOTES.with_borrow_mut(|notes| notes.push(active));
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nf-device-commands-{}-{unique}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

use nf_devices::sample_process_with_object;

fn service_with(devices: Vec<AudioDevice>, processes: Vec<AudioProcess>) -> DeviceService {
    let backend = FakeBackend::with_devices(devices);
    backend.set_processes(processes);
    DeviceService::new(Box::new(backend))
}

fn service_with_capability(
    devices: Vec<AudioDevice>,
    processes: Vec<AudioProcess>,
    capability: ProcessAudioCapability,
) -> DeviceService {
    let backend = FakeBackend::with_devices(devices).with_process_capability(capability);
    backend.set_processes(processes);
    DeviceService::new(Box::new(backend))
}

fn per_app_service(processes: Vec<AudioProcess>) -> DeviceService {
    service_with_capability(
        vec![sample_output("dev-a", "Main Output")],
        processes,
        ProcessAudioCapability::per_app("test taps"),
    )
}

fn spotify_level(level: u32) -> StoredAppLevel {
    StoredAppLevel {
        identifier: "com.spotify.client".to_string(),
        name: "Spotify".to_string(),
        level,
        muted: false,
        extra: BTreeMap::new(),
    }
}

fn route(id: &str, device: &str, left: u32, right: u32) -> StoredRoute {
    StoredRoute {
        id: id.to_string(),
        name: id.to_string(),
        device_id: device.to_string(),
        left_channel: left,
        right_channel: right,
        mode: "stereo".to_string(),
        trim_db: 0.0,
        balance: 0,
        extra: BTreeMap::new(),
    }
}

fn group_settings(routes: Vec<StoredRoute>) -> DeviceSettings {
    let mut settings = DeviceSettings::default();
    settings.groups.push(StoredGroup {
        id: "group-a".to_string(),
        name: "Pair".to_string(),
        sample_rate: 48_000.0,
        destinations: routes
            .iter()
            .map(|route| StoredDestination {
                route_id: route.id.clone(),
                muted: route.id == "near",
                trim_db: 3.0,
                extra: BTreeMap::new(),
            })
            .collect(),
        playing: false,
        notice: None,
        extra: BTreeMap::new(),
    });
    settings.routes = routes;
    settings
}

fn interface(uid: &str, channels: u32) -> AudioDevice {
    let mut device = sample_output(uid, uid);
    device.output_channels = channels;
    device
}

fn rebuilt(change: GroupChange) -> (Vec<String>, Option<String>) {
    match change {
        GroupChange::Rebuild { targets, notice } => (
            targets.into_iter().map(|target| target.route_id).collect(),
            notice,
        ),
        other => panic!("expected a rebuild, got {other:?}"),
    }
}
