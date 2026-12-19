use crate::types::DeviceEvent;
use std::sync::mpsc;
use windows::core::{implement, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, EDataFlow, ERole, IMMNotificationClient,
    IMMNotificationClient_Impl, DEVICE_STATE,
};

/// Forwards endpoint notifications into the monitor channel. Windows calls it
/// on its own threads; `Sender` is `Sync`, so no lock is needed.
#[implement(IMMNotificationClient)]
pub(super) struct Notifier(pub(super) mpsc::Sender<DeviceEvent>);

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(
        &self,
        _id: &PCWSTR,
        _state: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(DeviceEvent::Devices);
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(DeviceEvent::Devices);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(DeviceEvent::Devices);
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _id: &PCWSTR,
    ) -> windows::core::Result<()> {
        // Windows fires once per role; report the console role only.
        let event = match flow {
            _ if role != eConsole => None,
            flow if flow == eRender => Some(DeviceEvent::DefaultOutput),
            flow if flow == eCapture => Some(DeviceEvent::DefaultInput),
            _ => None,
        };
        if let Some(event) = event {
            let _ = self.0.send(event);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _id: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        // Fires for many unrelated properties; device list refreshes come from the calls above.
        Ok(())
    }
}
