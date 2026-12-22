//! Device sample rates around a measurement on macOS. A sweep sets its own
//! rate on the output and the mic, and Core Audio leaves it there. The rates
//! from before go back when the survey or check is over, not between sweeps.

use nf_devices::{AudioDevice, DeviceBackend};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

static RATES: Mutex<DeviceRates> = Mutex::new(DeviceRates {
    noted: Vec::new(),
    sweeps: 0,
    over: false,
});

struct NotedRate {
    uid: String,
    before: f64,
    /// The rate after the last sweep. Another rate now is somebody's choice.
    left_at: f64,
}

struct DeviceRates {
    noted: Vec<NotedRate>,
    /// Streams that run now and may still change a rate.
    sweeps: usize,
    /// The survey or check ended while one of them still ran.
    over: bool,
}

impl DeviceRates {
    fn sweep_starts(&mut self, backend: &dyn DeviceBackend) {
        let idle = self.sweeps == 0;
        for device in devices(backend) {
            let rate = device.nominal_sample_rate;
            match self.noted.iter_mut().find(|noted| noted.uid == device.uid) {
                Some(noted) if idle && !same(noted.left_at, rate) => noted.before = rate,
                Some(_) => {}
                None => self.noted.push(NotedRate {
                    uid: device.uid,
                    before: rate,
                    left_at: rate,
                }),
            }
        }
        self.sweeps += 1;
        self.over = false;
    }

    fn sweep_ended(&mut self, backend: &dyn DeviceBackend) {
        self.sweeps = self.sweeps.saturating_sub(1);
        for device in devices(backend) {
            if let Some(noted) = self.noted.iter_mut().find(|noted| noted.uid == device.uid) {
                noted.left_at = device.nominal_sample_rate;
            }
        }
        if self.over {
            self.measuring_over(backend);
        }
    }

    fn measuring_over(&mut self, backend: &dyn DeviceBackend) {
        self.over = self.sweeps > 0;
        if self.over {
            return;
        }
        let devices = devices(backend);
        for noted in self.noted.drain(..) {
            let untouched = devices.iter().any(|device| {
                device.uid == noted.uid && same(device.nominal_sample_rate, noted.left_at)
            });
            if !untouched || same(noted.before, noted.left_at) {
                continue;
            }
            if let Err(error) = backend.set_sample_rate(&noted.uid, noted.before) {
                tracing::warn!("measurement: could not restore a sample rate: {error}");
            }
        }
    }

    /// The app quits. A sweep that still runs will not report its end.
    fn quitting(&mut self, backend: &dyn DeviceBackend) {
        if self.sweeps > 0 {
            self.sweeps = 1;
            self.sweep_ended(backend);
        }
        self.measuring_over(backend);
    }
}

fn devices(backend: &dyn DeviceBackend) -> Vec<AudioDevice> {
    backend.list_devices().unwrap_or_else(|error| {
        tracing::warn!("measurement: could not read the sample rates: {error}");
        Vec::new()
    })
}

fn same(left: f64, right: f64) -> bool {
    (left - right).abs() < 0.5
}

/// Whether an output runs at another rate than `rate`.
pub(super) fn runs_at_another_rate(backend: &dyn DeviceBackend, uid: &str, rate: f64) -> bool {
    devices(backend)
        .iter()
        .any(|device| device.uid == uid && !same(device.nominal_sample_rate, rate))
}

/// Set the rate of an output and wait until it runs there. Core Audio answers
/// before the device has changed.
pub(super) fn change_rate(backend: &dyn DeviceBackend, uid: &str, rate: f64) -> Result<(), String> {
    backend
        .set_sample_rate(uid, rate)
        .map_err(|error| error.to_string())?;
    for _ in 0..100 {
        if !runs_at_another_rate(backend, uid, rate) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!("The output did not change to {rate} Hz."))
}

fn on_macos(change: fn(&mut DeviceRates, &dyn DeviceBackend)) {
    if cfg!(target_os = "macos") {
        let mut rates = RATES.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut rates, nf_devices::platform_backend().as_ref());
    }
}

/// Held while a stream plays or records and may change a device's rate.
pub(crate) struct RatesInUse(());

impl RatesInUse {
    pub(crate) fn new() -> Self {
        on_macos(DeviceRates::sweep_starts);
        Self(())
    }
}

impl Drop for RatesInUse {
    fn drop(&mut self) {
        on_macos(DeviceRates::sweep_ended);
    }
}

/// The survey or check is over: give the devices their rates back.
pub(super) fn measuring_over() {
    on_macos(DeviceRates::measuring_over);
}

/// The app quits, with or without an open survey.
pub(crate) fn restore_rates_on_exit() {
    on_macos(DeviceRates::quitting);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_devices::{sample_output, FakeBackend};

    fn setup() -> (DeviceRates, FakeBackend) {
        let backend = FakeBackend::with_devices(vec![sample_output("dac", "DAC")]);
        backend.set_sample_rate("dac", 44_100.0).expect("rate");
        let rates = DeviceRates {
            noted: Vec::new(),
            sweeps: 0,
            over: false,
        };
        (rates, backend)
    }

    fn sweep(rates: &mut DeviceRates, backend: &FakeBackend) {
        rates.sweep_starts(backend);
        backend.set_sample_rate("dac", 48_000.0).expect("rate");
        rates.sweep_ended(backend);
    }

    fn rate(backend: &FakeBackend) -> f64 {
        backend.list_devices().expect("devices")[0].nominal_sample_rate
    }

    #[test]
    fn the_rate_from_before_the_survey_comes_back_when_it_is_over() {
        let (mut rates, backend) = setup();
        sweep(&mut rates, &backend);
        assert_eq!(rate(&backend), 48_000.0, "not between two spots");
        sweep(&mut rates, &backend);
        rates.measuring_over(&backend);
        assert_eq!(rate(&backend), 44_100.0);
    }

    #[test]
    fn a_rate_chosen_after_the_sweep_is_kept() {
        let (mut rates, backend) = setup();
        sweep(&mut rates, &backend);
        backend.set_sample_rate("dac", 96_000.0).expect("rate");
        sweep(&mut rates, &backend);
        rates.measuring_over(&backend);
        assert_eq!(rate(&backend), 96_000.0, "chosen between two sweeps");
        sweep(&mut rates, &backend);
        backend.set_sample_rate("dac", 44_100.0).expect("rate");
        rates.measuring_over(&backend);
        assert_eq!(rate(&backend), 44_100.0, "chosen after the last sweep");
    }

    #[test]
    fn a_check_moves_the_output_to_the_rate_of_its_sweep() {
        let (mut rates, backend) = setup();
        rates.sweep_starts(&backend);
        assert!(runs_at_another_rate(&backend, "dac", 48_000.0));
        change_rate(&backend, "dac", 48_000.0).expect("rate");
        assert!(!runs_at_another_rate(&backend, "dac", 48_000.0));
        assert!(change_rate(&backend, "dac", 12_345.0).is_err());
        rates.sweep_ended(&backend);
        rates.measuring_over(&backend);
        assert_eq!(rate(&backend), 44_100.0, "and gives the old one back");
    }

    #[test]
    fn a_cancelled_sweep_ends_before_the_rate_comes_back() {
        let (mut rates, backend) = setup();
        rates.sweep_starts(&backend);
        backend.set_sample_rate("dac", 48_000.0).expect("rate");
        rates.measuring_over(&backend);
        assert_eq!(rate(&backend), 48_000.0, "the sweep still runs");
        rates.sweep_ended(&backend);
        assert_eq!(rate(&backend), 44_100.0);
    }

    #[test]
    fn quitting_in_the_middle_of_a_sweep_gives_the_rate_back() {
        let (mut rates, backend) = setup();
        rates.sweep_starts(&backend);
        backend.set_sample_rate("dac", 48_000.0).expect("rate");
        rates.quitting(&backend);
        assert_eq!(rate(&backend), 44_100.0);
    }
}
