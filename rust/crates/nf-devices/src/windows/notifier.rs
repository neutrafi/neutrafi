use crate::types::DeviceEvent;
use std::sync::mpsc::Sender;
use windows::core::{implement, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, EDataFlow, ERole, IMMNotificationClient,
    IMMNotificationClient_Impl, PKEY_AudioEngine_DeviceFormat, AUDIO_VOLUME_NOTIFICATION_DATA,
    DEVICE_STATE,
};

/// Messages from the Windows callbacks to the monitor's own thread, which owns
/// all endpoint registration (Windows forbids registering from a callback).
pub(super) enum Control {
    Event(DeviceEvent),
    Stop,
}

/// Forwards endpoint notifications into the monitor channel. Windows calls it
/// on its own threads; `Sender` is `Sync`, so no lock is needed.
#[implement(IMMNotificationClient)]
pub(super) struct Notifier(pub(super) Sender<Control>);

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(
        &self,
        _id: &PCWSTR,
        _state: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(Control::Event(DeviceEvent::Devices));
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(Control::Event(DeviceEvent::Devices));
        Ok(())
    }

    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(Control::Event(DeviceEvent::Devices));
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
            let _ = self.0.send(Control::Event(event));
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _id: &PCWSTR, key: &PROPERTYKEY) -> windows::core::Result<()> {
        // Fires for many unrelated properties. A new format can bring another
        // sample rate or other channels.
        if *key == PKEY_AudioEngine_DeviceFormat {
            let _ = self.0.send(Control::Event(DeviceEvent::Devices));
        }
        Ok(())
    }
}

/// Reports level and mute changes of the endpoint it is registered on.
#[implement(IAudioEndpointVolumeCallback)]
pub(super) struct VolumeCallback(pub(super) Sender<Control>);

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, _notify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        let _ = self.0.send(Control::Event(DeviceEvent::Volume));
        Ok(())
    }
}
