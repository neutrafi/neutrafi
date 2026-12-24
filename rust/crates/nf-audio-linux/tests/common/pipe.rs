//! Starts `pipewire`, a private session D-Bus and `wireplumber` on a private
//! socket in a temp folder, with two fake sinks, and kills them on drop, also
//! after a panic. WirePlumber 0.4 (Ubuntu 24.04) exits without a session bus.

use pipewire::types::ObjectType;
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The tests share this process's environment, so only one instance runs at a time.
static SERIAL: Mutex<()> = Mutex::new(());
static NEXT: AtomicU32 = AtomicU32::new(0);

pub struct Pipe {
    dir: PathBuf,
    children: Vec<(&'static str, Child)>,
    wp04: bool,
    _serial: MutexGuard<'static, ()>,
}

/// Starts a private instance. Returns `None` (after saying why) when the tools
/// are missing, unless `NF_PIPEWIRE_TESTS=require` makes that a failure.
pub fn start() -> Option<Pipe> {
    let serial = SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Err(why) = tools_present() {
        if std::env::var("NF_PIPEWIRE_TESTS").as_deref() == Ok("require") {
            panic!("NF_PIPEWIRE_TESTS=require: {why}");
        }
        eprintln!("skipping PipeWire test: {why}");
        return None;
    }
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nf-pipewire-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let runtime = dir.join("run");
    let state = dir.join("state");
    let config = dir.join("config");
    for folder in [&runtime, &state, &config] {
        fs::create_dir_all(folder).expect("create test folder");
    }
    set_private_env(&runtime, &state, &config);
    write_configs(&config);

    let mut pipe = Pipe {
        dir,
        children: Vec::new(),
        wp04: wireplumber_is_04(),
        _serial: serial,
    };
    pipe.start_pipewire();

    let bus = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--nopidfile", "--address"])
        .arg(format!("unix:path={}", runtime.join("bus").display()))
        .stdin(Stdio::null())
        .stdout(log_file(&pipe.dir, "dbus.log"))
        .stderr(log_file(&pipe.dir, "dbus.err"))
        .spawn()
        .expect("spawn dbus-daemon");
    pipe.children.push(("dbus-daemon", bus));
    wait_for(Duration::from_secs(10), || runtime.join("bus").exists()).expect("bus socket appears");

    pipe.start_wireplumber("wireplumber");
    Some(pipe)
}

impl Pipe {
    /// The temp folder holding the private instance's sockets and config.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Kills the private WirePlumber, as a crash would, and starts a new one on
    /// the same PipeWire. The graph loses its session manager until it is up.
    pub fn restart_wireplumber(&mut self) {
        self.kill("wireplumber");
        if self.wp04 {
            reset_node_ports();
        }
        self.start_wireplumber("wireplumber-2");
    }

    /// Kills the PipeWire daemon and the session manager, as a restart of the
    /// user's sound server does.
    pub fn kill_pipewire(&mut self) {
        self.kill("pipewire");
        self.kill("wireplumber");
        let _ = fs::remove_file(self.dir.join("run/pipewire-0"));
    }

    /// Kills one child, as a crash would.
    pub fn kill(&mut self, name: &str) {
        if let Some(index) = self.children.iter().position(|(child, _)| *child == name) {
            let (_, mut child) = self.children.remove(index);
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Stops one child with "STOP", so that it accepts and never answers, and
    /// lets it go on with "CONT".
    pub fn signal(&self, name: &str, signal: &str) {
        let child = self.children.iter().find(|(child, _)| *child == name);
        let pid = child.expect("the child runs").1.id();
        let sent = Command::new("sh")
            .args(["-c", &format!("kill -{signal} {pid}")])
            .status();
        assert!(sent.is_ok_and(|status| status.success()), "kill -{signal}");
    }

    pub fn start_pipewire(&mut self) {
        let config = self.dir.join("config/pipewire/neutrafi-test.conf");
        let child = self.spawn(Command::new("pipewire").arg("-c").arg(config), "pipewire");
        self.children.push(("pipewire", child));
        let socket = self.dir.join("run/pipewire-0");
        wait_for(Duration::from_secs(10), || socket.exists()).expect("pipewire socket appears");
    }

    pub fn start_wireplumber(&mut self, log: &str) {
        let child = self.spawn(&mut Command::new("wireplumber"), log);
        self.children.push(("wireplumber", child));
    }

    fn spawn(&self, command: &mut Command, log: &str) -> Child {
        let folder = |name: &str| self.dir.join(name);
        command
            .envs(private_env(
                &folder("run"),
                &folder("state"),
                &folder("config"),
            ))
            .stdin(Stdio::null())
            .stdout(log_file(&self.dir, &format!("{log}.log")))
            .stderr(log_file(&self.dir, &format!("{log}.err")))
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {log}: {error}"))
    }
}

/// WirePlumber 0.4 does not finish activating an item whose node already has
/// ports configured with the same format: the format request changes nothing,
/// so no ports-changed event arrives and the policy waits forever. Give every
/// existing audio node a different valid port configuration before the new
/// manager starts, so its configure request changes the ports again.
fn reset_node_ports() {
    use pipewire::spa::param::audio::{AudioFormat, AudioInfoRaw};
    use pipewire::spa::pod::{serialize::PodSerializer, Object, Pod, Property, Value};
    use pipewire::spa::utils::Id;
    let client = super::client::Client::connect();
    let found: Rc<RefCell<Vec<(pipewire::node::Node, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let (slot, registry) = (found.clone(), client.registry.clone());
    let listener = client
        .registry
        .add_listener_local()
        .global(move |global| {
            if global.type_ != ObjectType::Node {
                return;
            }
            let Some(props) = global.props else { return };
            let class = props.get("media.class").unwrap_or_default();
            if !class.starts_with("Stream/") && !class.starts_with("Audio/") {
                return;
            }
            if let Ok(node) = registry.bind::<pipewire::node::Node, _>(global) {
                slot.borrow_mut().push((node, class.to_owned()));
            }
        })
        .register();
    client.sync();
    client.sync();
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32P);
    info.set_rate(48_000);
    info.set_channels(2);
    let mut position = [0; pipewire::spa::param::audio::MAX_CHANNELS];
    position[0] = pipewire::spa::sys::SPA_AUDIO_CHANNEL_FL;
    position[1] = pipewire::spa::sys::SPA_AUDIO_CHANNEL_FR;
    info.set_position(position);
    let format = Value::Object(Object {
        type_: pipewire::spa::sys::SPA_TYPE_OBJECT_Format,
        id: pipewire::spa::sys::SPA_PARAM_Format,
        properties: info.into(),
    });
    for (node, class) in found.borrow().iter() {
        let direction = if class.contains("Output") || class.contains("Source") {
            1
        } else {
            0
        };
        let value = Value::Object(Object {
            type_: pipewire::spa::sys::SPA_TYPE_OBJECT_ParamPortConfig,
            id: pipewire::spa::sys::SPA_PARAM_PortConfig,
            properties: vec![
                Property::new(
                    pipewire::spa::sys::SPA_PARAM_PORT_CONFIG_direction,
                    Value::Id(Id(direction)),
                ),
                Property::new(
                    pipewire::spa::sys::SPA_PARAM_PORT_CONFIG_mode,
                    Value::Id(Id(
                        pipewire::spa::sys::SPA_PARAM_PORT_CONFIG_MODE_passthrough,
                    )),
                ),
                Property::new(
                    pipewire::spa::sys::SPA_PARAM_PORT_CONFIG_monitor,
                    Value::Bool(true),
                ),
                Property::new(
                    pipewire::spa::sys::SPA_PARAM_PORT_CONFIG_control,
                    Value::Bool(false),
                ),
                Property::new(
                    pipewire::spa::sys::SPA_PARAM_PORT_CONFIG_format,
                    format.clone(),
                ),
            ],
        });
        let (cursor, _) = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &value)
            .expect("port config pod");
        let bytes = cursor.into_inner();
        let pod = Pod::from_bytes(&bytes).expect("pod");
        node.set_param(pipewire::spa::param::ParamType::PortConfig, 0, pod);
    }
    client.sync();
    drop(listener);
}

impl Drop for Pipe {
    fn drop(&mut self) {
        for (_, child) in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
        if std::thread::panicking() {
            for name in ["pipewire.err", "wireplumber.err"] {
                if let Ok(text) = fs::read_to_string(self.dir.join(name)) {
                    let tail: Vec<&str> = text.lines().rev().take(15).collect();
                    eprintln!("--- {name} (last lines) ---");
                    for line in tail.iter().rev() {
                        eprintln!("{line}");
                    }
                }
            }
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Polls `check` until it holds or `timeout` passes.
pub fn wait_for(timeout: Duration, mut check: impl FnMut() -> bool) -> Option<()> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if check() {
            return Some(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    check().then_some(())
}

fn wireplumber_is_04() -> bool {
    Command::new("wireplumber")
        .arg("--version")
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).contains(" 0.4."))
        .unwrap_or(false)
}

fn tools_present() -> Result<(), String> {
    for tool in ["pipewire", "wireplumber", "dbus-daemon"] {
        let ok = Command::new(tool)
            .arg("--version")
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false);
        if !ok {
            return Err(format!("{tool} is not installed"));
        }
    }
    Ok(())
}

fn log_file(dir: &Path, name: &str) -> Stdio {
    fs::File::create(dir.join(name)).map_or_else(|_| Stdio::null(), Stdio::from)
}

/// The variables a child or this process needs to reach the private socket
/// and its private session bus.
fn private_env(runtime: &Path, state: &Path, config: &Path) -> Vec<(&'static str, String)> {
    vec![
        ("XDG_RUNTIME_DIR", runtime.display().to_string()),
        ("PIPEWIRE_RUNTIME_DIR", runtime.display().to_string()),
        ("XDG_STATE_HOME", state.display().to_string()),
        ("XDG_CONFIG_HOME", config.display().to_string()),
        (
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", runtime.join("bus").display()),
        ),
    ]
}

/// Points this process at the private instance, and away from the real one.
fn set_private_env(runtime: &Path, state: &Path, config: &Path) {
    for (key, value) in private_env(runtime, state, config) {
        std::env::set_var(key, value);
    }
    for key in ["PIPEWIRE_REMOTE", "PULSE_SERVER"] {
        std::env::remove_var(key);
    }
}

fn write_configs(config: &Path) {
    let pipewire = config.join("pipewire");
    fs::create_dir_all(&pipewire).expect("pipewire config folder");
    fs::write(pipewire.join("neutrafi-test.conf"), PIPEWIRE_CONF).expect("pipewire config");
    // WirePlumber 0.5 reads the .conf, 0.4 (Ubuntu 24.04) reads the Lua. Each
    // ignores the other, so both are written and no version check is needed.
    let wireplumber = config.join("wireplumber/wireplumber.conf.d");
    fs::create_dir_all(&wireplumber).expect("wireplumber config folder");
    fs::write(wireplumber.join("50-neutrafi-test.conf"), WIREPLUMBER_CONF)
        .expect("wireplumber config");
    let lua = config.join("wireplumber/main.lua.d");
    fs::create_dir_all(&lua).expect("wireplumber lua config folder");
    // Loaded after the monitor modules set their defaults, before they start.
    fs::write(lua.join("60-neutrafi-test.lua"), WIREPLUMBER_LUA).expect("wireplumber lua config");
}

const WIREPLUMBER_LUA: &str = "alsa_monitor.enabled = false\n\
v4l2_monitor.enabled = false\n\
libcamera_monitor.enabled = false\n";

const PIPEWIRE_CONF: &str = r#"
context.properties = {
    core.daemon = true
    core.name = pipewire-0
    link.max-buffers = 16
    settings.check-quantum = true
    settings.check-rate = true
    default.clock.rate = 48000
    default.clock.allowed-rates = [ 48000 ]
    default.clock.quantum = 1024
    default.clock.min-quantum = 32
    default.clock.max-quantum = 2048
}

context.spa-libs = {
    audio.convert.* = audioconvert/libspa-audioconvert
    audio.adapt = audioconvert/libspa-audioconvert
    support.* = support/libspa-support
}

context.modules = [
    { name = libpipewire-module-rt
      args = { }
      flags = [ ifexists nofail ]
    }
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-profiler }
    { name = libpipewire-module-metadata }
    { name = libpipewire-module-spa-device-factory }
    { name = libpipewire-module-spa-node-factory }
    { name = libpipewire-module-client-node }
    { name = libpipewire-module-client-device }
    { name = libpipewire-module-adapter }
    { name = libpipewire-module-link-factory }
    { name = libpipewire-module-access }
]

context.objects = [
    { factory = adapter
      args = {
        factory.name = support.null-audio-sink
        node.name = "fake-speakers"
        node.description = "Fake speakers"
        media.class = Audio/Sink
        audio.position = [ FL FR ]
        priority.session = 1000
        object.linger = true
      }
    }
    { factory = adapter
      args = {
        factory.name = support.null-audio-sink
        node.name = "fake-headphones"
        node.description = "Fake headphones"
        media.class = Audio/Sink
        audio.position = [ FL FR ]
        priority.session = 900
        object.linger = true
      }
    }
]
"#;

const WIREPLUMBER_CONF: &str = r#"
wireplumber.profiles = {
  main = {
    monitor.alsa = disabled
    monitor.bluez = disabled
    monitor.v4l2 = disabled
    monitor.libcamera = disabled
  }
}
"#;
