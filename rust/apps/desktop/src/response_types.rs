use super::{GlobalEq, Serialize};

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResponsePoint {
    pub(super) hz: f32,
    pub(super) db: f32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UiState {
    /// The output this EQ belongs to, by device uid or group id.
    pub(super) output: String,
    pub(super) settings: GlobalEq,
    /// Library entry the EQ was loaded from or last saved to.
    pub(super) entry_id: Option<String>,
    pub(super) suggested_preamp_db: f32,
    pub(super) sample_rate: u32,
    /// What the EQ does, preamp included. The left side when the sides differ.
    pub(super) response: Vec<ResponsePoint>,
    /// The right side, when a filter for one side makes it differ from the left.
    pub(super) response_right: Option<Vec<ResponsePoint>>,
    pub(super) stage_count: usize,
    pub(super) band_count: usize,
    pub(super) graphic_band_count: usize,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AudioStatus {
    pub(super) running: bool,
    pub(super) sample_rate: f64,
    pub(super) buffer_frames: u32,
    pub(super) latency_samples: usize,
    pub(super) latency_ms: f32,
    pub(super) message: String,
    /// A callback panicked: audio passes through uncorrected until restart.
    pub(super) correction_faulted: bool,
    /// Bit-perfect when Neutrafi is off: Neutrafi is out of the audio path.
    pub(super) stepped_aside: bool,
    /// Windows: what the effect is doing (`ready`, `live`, `refused`, `fault`,
    /// `not_loaded`, `unsupported_format`, `not_set_up`, `not_installed`, `stopped`, `no_output`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) effect_state: Option<String>,
    /// Windows: output the Set up button acts on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) setup_output_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) setup_output_name: Option<String>,
    /// The engine starts now; `message` says whether macOS waits for an answer.
    pub(super) starting: bool,
    /// Nothing runs because the sound of a measurement plays; it starts again after.
    pub(super) measuring: bool,
    /// Why the last start failed, while the switch is on and nothing runs. A
    /// start by itself has no window that waits for its answer.
    pub(super) start_error: Option<String>,
}
