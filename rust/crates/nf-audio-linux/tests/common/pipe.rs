//! Starts `pipewire`, a private session D-Bus and `wireplumber` on a private
//! socket in a temp folder, with two fake sinks, and kills them on drop, also
//! after a panic. WirePlumber 0.4 (Ubuntu 24.04) exits without a session bus.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The tests share this process's environment, so only one instance runs at a time.
static SERIAL: Mutex<()> = Mutex::new(());
static NEXT: AtomicU32 = AtomicU32::new(0);

pub struct Pipe {
    dir: PathBuf,
    children: Vec<(&'static str, Child)>,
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
        dir: dir.clone(),
        children: Vec::new(),
        _serial: serial,
    };
    let pipewire = Command::new("pipewire")
        .arg("-c")
        .arg(config.join("pipewire/neutrafi-test.conf"))
        .envs(private_env(&runtime, &state, &config))
        .stdin(Stdio::null())
        .stdout(log_file(&dir, "pipewire.log"))
        .stderr(log_file(&dir, "pipewire.err"))
        .spawn()
        .expect("spawn pipewire");
    pipe.children.push(("pipewire", pipewire));
    wait_for(Duration::from_secs(10), || {
        runtime.join("pipewire-0").exists()
    })
    .expect("pipewire socket appears");

    let bus = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--nopidfile", "--address"])
        .arg(format!("unix:path={}", runtime.join("bus").display()))
        .stdin(Stdio::null())
        .stdout(log_file(&dir, "dbus.log"))
        .stderr(log_file(&dir, "dbus.err"))
        .spawn()
        .expect("spawn dbus-daemon");
    pipe.children.push(("dbus-daemon", bus));
    wait_for(Duration::from_secs(10), || runtime.join("bus").exists()).expect("bus socket appears");

    let wireplumber = Command::new("wireplumber")
        .envs(private_env(&runtime, &state, &config))
        .stdin(Stdio::null())
        .stdout(log_file(&dir, "wireplumber.log"))
        .stderr(log_file(&dir, "wireplumber.err"))
        .spawn()
        .expect("spawn wireplumber");
    pipe.children.push(("wireplumber", wireplumber));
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
        if let Some(index) = self
            .children
            .iter()
            .position(|(name, _)| *name == "wireplumber")
        {
            let (_, mut child) = self.children.remove(index);
            let _ = child.kill();
            let _ = child.wait();
        }
        let runtime = self.dir.join("run");
        let state = self.dir.join("state");
        let config = self.dir.join("config");
        let wireplumber = Command::new("wireplumber")
            .envs(private_env(&runtime, &state, &config))
            .stdin(Stdio::null())
            .stdout(log_file(&self.dir, "wireplumber-2.log"))
            .stderr(log_file(&self.dir, "wireplumber-2.err"))
            .spawn()
            .expect("spawn the restarted wireplumber");
        self.children.push(("wireplumber", wireplumber));
    }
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
