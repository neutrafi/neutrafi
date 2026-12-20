//! COM and audio-engine registration of the three effect CLSIDs. Each key is
//! journaled before it changes, so a failed setup restores the old path.

use super::journal::{Journal, Undo};
use super::restore::write_exact;
use crate::error::Result;
use crate::host::Host;
use crate::ids::{self, EffectPaths, APO_INTERFACE, EFFECT_CLSIDS};
use crate::value::RegValue;

/// Every registry key the effect owns, with the values it must hold: CLSID
/// (display name), `InprocServer32` (DLL path, threading) and the APO entry.
pub fn registration(paths: &EffectPaths) -> Vec<(String, Vec<RegValue>)> {
    let dll = paths.registered_dll().to_string_lossy().into_owned();
    let mut keys = Vec::new();
    for (clsid, name) in EFFECT_CLSIDS {
        keys.push((ids::clsid_key(clsid), vec![RegValue::string("", name)]));
        keys.push((
            ids::inproc_key(clsid),
            vec![
                RegValue::expand_string("", dll.clone()),
                RegValue::string("ThreadingModel", "Both"),
            ],
        ));
        keys.push((ids::apo_key(clsid), apo_values(name)));
    }
    keys
}

fn apo_values(name: &str) -> Vec<RegValue> {
    vec![
        RegValue::string("FriendlyName", name),
        RegValue::string("Copyright", "Neutrafi"),
        RegValue::dword("MajorVersion", 1),
        RegValue::dword("MinorVersion", 0),
        RegValue::dword("Flags", 15),
        RegValue::dword("MinInputConnections", 1),
        RegValue::dword("MaxInputConnections", 1),
        RegValue::dword("MinOutputConnections", 1),
        RegValue::dword("MaxOutputConnections", 1),
        RegValue::dword("MaxInstances", u32::MAX),
        RegValue::dword("NumAPOInterfaces", 1),
        RegValue::string("APOInterface0", APO_INTERFACE),
    ]
}

/// Writes the registration, journaling each key's previous state first.
pub fn register<H: Host>(host: &mut H, journal: &mut Journal, paths: &EffectPaths) -> Result<()> {
    for (key, values) in registration(paths) {
        let before = host.read_values(&key)?;
        journal.push(Undo::Registry {
            key: key.clone(),
            before,
        });
        write_exact(host, &key, &values)?;
    }
    Ok(())
}

/// Keys remove deletes: each CLSID tree (with its `InprocServer32`) and each APO entry.
pub fn registration_roots() -> Vec<String> {
    EFFECT_CLSIDS
        .iter()
        .flat_map(|(clsid, _)| [ids::clsid_key(clsid), ids::apo_key(clsid)])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeHost;
    use crate::host::Registry;
    use std::path::Path;

    fn paths() -> EffectPaths {
        EffectPaths::new(
            Path::new(r"C:\Program Files\Neutrafi"),
            Path::new(r"C:\ProgramData"),
            "0.1.0",
        )
    }

    #[test]
    fn every_clsid_points_at_the_versioned_copy() {
        let mut host = FakeHost::new();
        let mut journal = Journal::default();
        register(&mut host, &mut journal, &paths()).expect("register");
        let dll = paths().registered_dll().to_string_lossy().into_owned();
        for (clsid, _) in EFFECT_CLSIDS {
            let inproc = host
                .read_values(&ids::inproc_key(clsid))
                .expect("read")
                .expect("present");
            assert!(inproc.contains(&RegValue::expand_string("", dll.clone())));
            assert!(inproc.contains(&RegValue::string("ThreadingModel", "Both")));
            let apo = host
                .read_values(&ids::apo_key(clsid))
                .expect("read")
                .expect("present");
            assert!(apo.contains(&RegValue::dword("MaxInstances", u32::MAX)));
        }
    }

    #[test]
    fn roots_cover_all_three_clsids() {
        assert_eq!(registration_roots().len(), 6);
    }
}
