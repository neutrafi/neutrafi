//! Phone link check and its verdict.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneLinkCheck {
    pub status: String,
    pub summary: String,
    pub enabled: bool,
    pub running: bool,
    pub port: Option<u16>,
    pub mdns: bool,
    /// Whether Remote has a certificate pin. Not the pin: the report holds this
    /// check, and the pin identifies this computer on its network.
    pub has_pin: bool,
    pub paired_devices: usize,
    /// Authenticated phone connections open right now.
    pub connected_phones: usize,
}

pub(crate) fn phone_verdict(status: &RemoteStatus, paired_devices: usize) -> PhoneLinkCheck {
    let connected = status.connected_phones;
    let (state, summary) = if !status.running {
        (
            "skipped",
            "Remote is off. Turn it on under Remote devices, then run this check again."
                .to_string(),
        )
    } else if status.pin.is_none() {
        (
            "fail",
            "Remote is listening but no certificate pin is available.".to_string(),
        )
    } else {
        let port = status
            .port
            .map(|port| port.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let phones = match connected {
            0 => "No paired phone is connected right now.".to_string(),
            1 => "1 phone is connected right now.".to_string(),
            more => format!("{more} phones are connected right now."),
        };
        (
            "pass",
            format!("Remote is listening on port {port} with a pinned certificate. {phones}"),
        )
    };
    PhoneLinkCheck {
        status: state.to_string(),
        summary,
        enabled: status.enabled,
        running: status.running,
        port: status.port,
        mdns: status.mdns,
        has_pin: status.pin.is_some(),
        paired_devices,
        connected_phones: connected,
    }
}

#[tauri::command]
pub fn diagnostics_phone_link(app: AppHandle) -> Result<PhoneLinkCheck, CommandError> {
    let status = remote_commands::remote_status(app.clone())
        .map_err(|error| CommandError::new(error.code, error.message))?;
    let devices = remote_commands::remote_devices_list(app)
        .map_err(|error| CommandError::new(error.code, error.message))?
        .devices;
    Ok(phone_verdict(&status, devices.len()))
}
