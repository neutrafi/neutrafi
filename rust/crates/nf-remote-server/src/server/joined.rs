//! What the phones share: which of them measures, and who holds the bypass.
use super::{ConnectionState, RemoteServer};
use crate::backend::BackendError;
use std::sync::{MutexGuard, PoisonError};

/// The phones joined to a survey, by connection number.
#[derive(Default)]
pub(crate) struct JoinedPhones {
    /// In the order they joined. Only the last one is the microphone.
    order: Vec<u64>,
    /// The phone asked for the last capture, until it leaves.
    capture: Option<u64>,
}

/// The connection that started the bypass, and its device.
pub(crate) type BypassHolder = Option<(u64, String)>;

impl RemoteServer {
    fn phones(&self) -> MutexGuard<'_, JoinedPhones> {
        self.inner
            .phones
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn bypass_holder(&self) -> MutexGuard<'_, BypassHolder> {
        self.inner
            .bypass_holder
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Phone connections joined to a survey right now.
    pub fn joined_phones(&self) -> u64 {
        self.phones().order.len() as u64
    }

    /// The phone that joined last, which is the microphone.
    pub(crate) fn microphone(&self) -> Option<u64> {
        self.phones().order.last().copied()
    }

    /// The microphone, noted as the phone that records the next capture.
    pub(crate) fn ask_for_capture(&self) -> Option<u64> {
        let mut phones = self.phones();
        phones.capture = phones.order.last().copied();
        phones.capture
    }

    /// The phone asked for the last capture, if it is still joined.
    pub(crate) fn capturing(&self) -> Option<u64> {
        self.phones().capture
    }

    /// Refuse a recording from a phone when the desktop asked another one.
    pub(crate) fn check_capturing(&self, connection: &ConnectionState) -> Result<(), BackendError> {
        match self.capturing() {
            Some(phone) if phone != connection.no => Err(BackendError::capture_rejected(
                "The desktop asked another phone for this recording.",
            )),
            _ => Ok(()),
        }
    }

    /// `connection` joined, or joined again: it is the microphone now.
    pub(crate) fn add_joined(&self, connection: u64) {
        let mut phones = self.phones();
        phones.order.retain(|phone| *phone != connection);
        phones.order.push(connection);
    }

    /// End what the connection held in the survey: its open mic stream, its
    /// joined place and the desktop's wait for a capture.
    pub(crate) fn leave_joined_survey(
        &self,
        connection: &mut ConnectionState,
        stream_reason: &str,
    ) {
        if let Some(stream) = connection.stream.take() {
            self.inner
                .backend
                .mic_stream_ended(&stream.survey_id, stream.stream_no, stream_reason);
        }
        let Some(joined) = connection.joined.take() else {
            return;
        };
        {
            // Held until the desktop knows, so this cannot cancel what a phone
            // that joins meanwhile is asked for.
            let mut phones = self.phones();
            phones.order.retain(|phone| *phone != connection.no);
            let last = phones.order.is_empty();
            if last {
                self.update_advertisement(self.inner.pairing.is_armed(), false);
            }
            let asked = phones.capture.take_if(|phone| *phone == connection.no);
            if last || asked.is_some() {
                self.inner.backend.phone_left(&joined.status.survey_id);
            }
        }
        self.inner.backend.status_changed();
    }

    /// Start a bypass for this phone. One that an older connection of the same
    /// phone started is taken over, so its end does not end this hold.
    pub(crate) fn hold_bypass(&self, connection: &ConnectionState) -> Result<(), BackendError> {
        let mut holder = self.bypass_holder();
        let started = self.inner.backend.bypass_hold()?;
        let Some(device) = connection.device_id() else {
            return Ok(());
        };
        if started || holder.as_ref().is_some_and(|(_, held)| held == device) {
            *holder = Some((connection.no, device.to_string()));
        }
        Ok(())
    }

    pub(crate) fn release_bypass(&self) -> Result<(), BackendError> {
        let mut holder = self.bypass_holder();
        self.inner.backend.bypass_release()?;
        *holder = None;
        Ok(())
    }

    /// However a phone went (closed, forgotten, lost), its hold ends with it.
    pub(crate) fn drop_bypass(&self, connection: &ConnectionState) {
        let mut holder = self.bypass_holder();
        if holder.take_if(|(no, _)| *no == connection.no).is_some() {
            let _ = self.inner.backend.bypass_release();
        }
    }
}
