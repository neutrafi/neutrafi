//! CamillaDSP and WAV export of saved room corrections.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Map a profile export failure to the codes the export commands return.
pub(super) fn profile_export_error(error: ExportError) -> RoomCommandError {
    let code = match error {
        ExportError::NotRoom { .. } => "room.redesign.not_room",
        ExportError::SampleRate { .. } => "room.export.sample_rate",
    };
    RoomCommandError::new(code, error.to_string())
}

pub(super) fn write_impulse_wav(
    path: &Path,
    channels: &[Vec<f64>],
    sample_rate: u32,
) -> Result<(), RoomCommandError> {
    let file = fs::File::create(path).map_err(|error| io_error("create WAV", error))?;
    nf_room::export::write_impulse_wav(std::io::BufWriter::new(file), channels, sample_rate)
        .map_err(wav_export_error)
}

/// Map a WAV export failure to the `io` code and the step's message.
pub(super) fn wav_export_error(error: nf_room::export::WavExportError) -> RoomCommandError {
    use nf_room::export::WavExportError::{Finish, Header, Sample};
    let (context, source) = match error {
        Header(source) => ("create WAV", source),
        Sample(source) => ("write WAV", source),
        Finish(source) => ("finalize WAV", source),
    };
    io_error(context, std::io::Error::other(source))
}

fn export_profile(store: &ProfileStore, profile_id: &str) -> Result<Profile, RoomCommandError> {
    store
        .get(profile_id)
        .map_err(|error| RoomCommandError::new("room.export.profile", error.to_string()))
}

/// Write a saved correction as CamillaDSP YAML to the chosen path.
#[tauri::command]
pub async fn room_export_camilla(
    profile_id: String,
    path: String,
    store: State<'_, ProfileStore>,
) -> Result<(), RoomCommandError> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let profile = export_profile(&store, &profile_id)?;
        let text = camilla_yaml(&profile).map_err(profile_export_error)?;
        fs::write(&path, text).map_err(|error| io_error("write CamillaDSP YAML", error))
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Write the saved filters' impulse response as 32-bit float WAV at the chosen rate.
#[tauri::command]
pub async fn room_export_wav(
    profile_id: String,
    sample_rate: u32,
    path: String,
    store: State<'_, ProfileStore>,
) -> Result<(), RoomCommandError> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let profile = export_profile(&store, &profile_id)?;
        let (channels, _) =
            impulse_channels(&profile, sample_rate).map_err(profile_export_error)?;
        write_impulse_wav(Path::new(&path), &channels, sample_rate)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}
