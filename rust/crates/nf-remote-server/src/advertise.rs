//! mDNS/DNS-SD advertisement for `_neutrafi._tcp`.
//!
//! The service is only registered while Remote is enabled. TXT values come
//! from protocol §3.2; `pair` and `survey` are updated without restarting the
//! daemon by re-registering the same fully-qualified service name (mdns-sd
//! treats that as an update).

use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::collections::HashMap;
use std::net::IpAddr;

const SERVICE_TYPE: &str = "_neutrafi._tcp.local.";

/// TXT + instance data needed to (re)publish the service.
#[derive(Debug, Clone)]
pub struct AdvertisementConfig {
    /// Desktop display name.
    pub desktop_name: String,
    /// App version string, prefixed with `Neutrafi` in TXT.
    pub app_version: String,
    /// Address the WebSocket listener is bound to.
    pub address: IpAddr,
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
    /// The `pair` and `survey` flags on the network now.
    published: Option<(bool, bool)>,
}

impl std::fmt::Debug for Advertisement {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Advertisement")
            .field("desktop_name", &self.config.desktop_name)
            .field("port", &self.config.port)
            .finish_non_exhaustive()
    }
}

impl Advertisement {
    /// Start the mDNS daemon and publish with `pair=0`, `survey=0`.
    pub fn start(config: AdvertisementConfig) -> Result<Self, AdvertiseError> {
        let daemon = ServiceDaemon::new()?;
        let mut advertisement = Self {
            daemon,
            config,
            published: None,
        };
        advertisement.update(false, false)?;
        Ok(advertisement)
    }

    /// Update the `pair` and `survey` flags. Safe to call repeatedly: only a
    /// change is sent to the network.
    pub fn update(
        &mut self,
        pairing_armed: bool,
        survey_active: bool,
    ) -> Result<(), AdvertiseError> {
        if self.published == Some((pairing_armed, survey_active)) {
            return Ok(());
        }
        let info = self
            .config
            .service_info(pairing_armed, survey_active)
            .map_err(AdvertiseError::Mdns)?;
        self.daemon.register(info).map_err(AdvertiseError::Mdns)?;
        self.published = Some((pairing_armed, survey_active));
        Ok(())
    }
}

impl AdvertisementConfig {
    /// The record phones find: instance, host, address, port and TXT.
    fn service_info(
        &self,
        pairing_armed: bool,
        survey_active: bool,
    ) -> Result<ServiceInfo, mdns_sd::Error> {
        let instance = sanitize_instance(&self.desktop_name);
        let mut properties = HashMap::new();
        properties.insert("v".to_string(), "1".to_string());
        properties.insert("name".to_string(), truncate(&self.desktop_name, 255));
        properties.insert(
            "pair".to_string(),
            if pairing_armed { "1" } else { "0" }.to_string(),
        );
        properties.insert("fp".to_string(), self.fingerprint.clone());
        properties.insert("path".to_string(), self.path.clone());
        properties.insert("proto".to_string(), "wss".to_string());
        properties.insert(
            "model".to_string(),
            truncate(&format!("Neutrafi {}", self.app_version), 255),
        );
        properties.insert(
            "survey".to_string(),
            if survey_active { "1" } else { "0" }.to_string(),
        );
        // The host name must not be the computer's own `<name>.local`, which
        // the system's mDNS service already answers for.
        let host = self
            .fingerprint
            .trim_start_matches("sha256:")
            .chars()
            .take(8)
            .collect::<String>();
        let every_interface = self.address.is_unspecified();
        let address = if every_interface {
            String::new()
        } else {
            self.address.to_string()
        };
        let info = ServiceInfo::new(
            SERVICE_TYPE,
            &instance,
            &format!("neutrafi-{host}.local."),
            address,
            self.port,
            properties,
        )?;
        Ok(if every_interface {
            info.enable_addr_auto()
        } else {
            info
        })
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "unit tests fail by panicking")]
    use super::*;

    #[test]
    fn the_record_carries_the_address_a_phone_connects_to() {
        let config = AdvertisementConfig {
            desktop_name: "Studio Mac".to_string(),
            app_version: "0.1.0".to_string(),
            address: IpAddr::from([192, 168, 1, 24]),
            port: 47_931,
            path: "/v1".to_string(),
            fingerprint: format!("sha256:{}", "ab".repeat(32)),
        };
        let info = config.service_info(true, false).unwrap();
        // mdns-sd announces nothing for a record without an address.
        assert!(!info.get_addresses().is_empty() || info.is_addr_auto());
        assert_eq!(info.get_property_val_str("pair"), Some("1"));
        assert_eq!(info.get_hostname(), "neutrafi-abababab.local.");
        assert!(
            !info.is_addr_auto(),
            "only the address the server listens on"
        );

        let every_interface = AdvertisementConfig {
            address: IpAddr::from([0, 0, 0, 0]),
            ..config
        };
        assert!(every_interface
            .service_info(false, false)
            .unwrap()
            .is_addr_auto());
    }
}
