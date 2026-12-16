#[cfg(target_os = "macos")]
fn main() {
    match nf_audio_macos::MacAudioSession::start(Box::new(PassThrough)) {
        Ok(session) => {
            println!("live: {:?}", session.info());
            std::thread::sleep(std::time::Duration::from_secs(2));
            session.stop();
            println!("stopped");
        }
        Err(error) => {
            eprintln!("live start failed: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(target_os = "macos")]
struct PassThrough;
#[cfg(target_os = "macos")]
impl nf_audio_macos::StereoProcessor for PassThrough {
    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        output[..frames * 2].copy_from_slice(&input[..frames * 2]);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
