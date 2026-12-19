use super::*;

#[test]
pub(super) fn bit_perfect_when_off_defaults_to_off_and_reads_a_boolean() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "").unwrap();
    assert!(
        !ConfigManager::open(path.clone())
            .snapshot()
            .config
            .outputs
            .bit_perfect_when_off
    );

    fs::write(&path, "[outputs]\nbit_perfect_when_off = true\n").unwrap();
    let snapshot = ConfigManager::open(path.clone()).snapshot();
    assert!(snapshot.error.is_none());
    assert!(snapshot.config.outputs.bit_perfect_when_off);

    fs::write(&path, "[outputs]\nbit_perfect_when_off = \"yes\"\n").unwrap();
    assert!(ConfigManager::open(path).snapshot().error.is_some());
}

#[test]
pub(super) fn bit_perfect_when_off_round_trips_through_save() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let manager = ConfigManager::open(path.clone());
    let mut outputs = manager.config().outputs;
    outputs.bit_perfect_when_off = true;
    manager.set_section("outputs", &outputs).expect("save");
    let reloaded = ConfigManager::open(path).snapshot();
    assert!(reloaded.config.outputs.bit_perfect_when_off);
}
