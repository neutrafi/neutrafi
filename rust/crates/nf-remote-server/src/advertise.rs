//! mDNS/DNS-SD advertisement for `_neutrafi._tcp`.
//!
//! The service is only registered while Remote is enabled. TXT values come
//! from protocol §3.2; `pair` and `survey` are updated without restarting the
//! daemon by re-registering the same fully-qualified service name (mdns-sd
//! treats that as an update).

use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::collections::HashMap;

const SERVICE_TYPE: &str = "_neutrafi._tcp.local.";

/// TXT + instance data needed to (re)publish the service.
#[derive(Debug, Clone)]
pub struct AdvertisementConfig {
    /// Desktop display name.
    pub desktop_name: String,
    /// App version string, prefixed with `Neutrafi` in TXT.
    pub app_version: String,
    /// Port the WebSocket listener is bound to.
    pub port: u16,
    /// WebSocket path (`/v1`).
    pub path: String,
    /// `sha256:<hex>` pin, placed in TXT as-is.
    pub fingerprint: String,
}

/// A live mDNS registration. Dropping the value shuts the daemon down.
pub struct Advertisement {
    daemon: ServiceDaemon,
    config: AdvertisementConfig,
    instance: String,
    host: String,
}

impl std::fmt::Debug for Advertisement {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Advertisement")
            .field("instance", &self.instance)
            .field("host", &self.host)
            .field("port", &self.config.port)
            .finish_non_exhaustive()
    }
}

impl Advertisement {
    /// Start the mDNS daemon and publish with `pair=0`, `survey=0`.
    pub fn start(config: AdvertisementConfig) -> Result<Self, AdvertiseError> {
        let daemon = ServiceDaemon::new()?;
        let instance = sanitize_instance(&config.desktop_name);
        let host = format!("{instance}.local.");
        let advertisement = Self {
            daemon,
            config,
            instance,
            host,
        };
        advertisement.update(false, false)?;
        Ok(advertisement)
    }

    /// Update the `pair` and `survey` flags. Safe to call repeatedly.
    pub fn update(&self, pairing_armed: bool, survey_active: bool) -> Result<(), AdvertiseError> {
        let mut properties = HashMap::new();
        properties.insert("v".to_string(), "1".to_string());
        properties.insert("name".to_string(), truncate(&self.config.desktop_name, 255));
        properties.insert(
            "pair".to_string(),
            if pairing_armed { "1" } else { "0" }.to_string(),
        );
        properties.insert("fp".to_string(), self.config.fingerprint.clone());
        properties.insert("path".to_string(), self.config.path.clone());
        properties.insert("proto".to_string(), "wss".to_string());
        properties.insert(
            "model".to_string(),
            truncate(&format!("Neutrafi {}", self.config.app_version), 255),
        );
        properties.insert(
            "survey".to_string(),
            if survey_active { "1" } else { "0" }.to_string(),
        );
        let info = ServiceInfo::new(
            SERVICE_TYPE,
            &self.instance,
            &self.host,
            (),
            self.config.port,
            properties,
        )
        .map_err(AdvertiseError::Mdns)?;
        self.daemon.register(info).map_err(AdvertiseError::Mdns)?;
        Ok(())
    }
}

impl Drop for Advertisement {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

fn sanitize_instance(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' {
                character
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "Neutrafi".to_string()
    } else {
        trimmed.chars().take(40).collect()
    }
}

fn truncate(value: &str, limit: usize) -> String {
    // TXT values are UTF-8 and must stay at or below 255 bytes. Truncate on a
    // character boundary, not on a character count.
    let mut output = String::new();
    for character in value.chars() {
        if output.len() + character.len_utf8() > limit {
            break;
        }
        output.push(character);
    }
    output
}

/// mDNS start/update failure. Non-fatal for the WebSocket server.
#[derive(Debug, thiserror::Error)]
pub enum AdvertiseError {
    /// mdns-sd rejected the daemon, TXT record or hostname.
    #[error("mDNS: {0}")]
    Mdns(#[from] mdns_sd::Error),
}
