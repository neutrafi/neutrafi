//! The output that the user gave one app, in a mixer, stays the output of that
//! app. The session manager saves it by the app's name, and Neutrafi moves the
//! app through its own sink without making it forget.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::pipe;
use common::session::{await_graph, start_session, wait_for_sinks, WAIT};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

/// An application that plays silence until it closes.
struct App {
    name: &'static str,
    stop: Arc<AtomicBool>,
    stream: Option<JoinHandle<()>>,
}

impl App {
    /// Opens the app and waits until it plays on `output`.
    fn open_on(name: &'static str, output: &str) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stream = Some(client::hold_stream(name, stop.clone()));
        let app = Self { name, stop, stream };
        app.plays_on(output);
        app
    }

    fn plays_on(&self, output: &str) {
        await_graph(&format!("{} plays on {output}", self.name), |snap| {
            snap.linked(self.name, output)
        });
    }

    fn move_to(&self, output: Option<&str>) {
        Client::connect().move_stream(self.name, output);
    }

    fn close(self) {
        let name = self.name;
        drop(self);
        await_graph(&format!("{name} is closed"), |snap| snap.id(name).is_none());
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(stream) = self.stream.take() {
            let _ = stream.join();
        }
    }
}

/// What the session manager has saved about the streams of apps.
fn saved_outputs(pipe: &pipe::Pipe) -> String {
    let files = std::fs::read_dir(pipe.dir().join("state/wireplumber"));
    files
        .into_iter()
        .flatten()
        .filter_map(|file| std::fs::read_to_string(file.ok()?.path()).ok())
        .flat_map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>())
        .filter(|line| line.starts_with("Output/Audio"))
        .collect()
}

#[test]
fn an_app_that_closes_before_neutrafi_opens_on_its_own_output_again() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let app = App::open_on("app", "fake-speakers");
    app.move_to(Some("fake-headphones"));
    app.plays_on("fake-headphones");

    let session = start_session(&pipe, 1.0);
    app.plays_on("neutrafi");
    app.close();
    session.stop();
    App::open_on("app", "fake-headphones");
}

#[test]
fn an_app_that_opens_again_while_neutrafi_runs_goes_back_to_its_output_on_stop() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let app = App::open_on("app", "fake-speakers");
    app.move_to(Some("fake-headphones"));
    app.plays_on("fake-headphones");

    let session = start_session(&pipe, 1.0);
    app.plays_on("neutrafi");
    app.close();
    let app = App::open_on("app", "neutrafi");
    session.stop();
    app.plays_on("fake-headphones");
}

#[test]
fn a_choice_the_user_makes_while_neutrafi_runs_replaces_the_old_one() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let app = App::open_on("app", "fake-speakers");
    app.move_to(Some("fake-headphones"));
    app.plays_on("fake-headphones");

    // The user removes the pin: the app follows the default output.
    let session = start_session(&pipe, 1.0);
    app.plays_on("neutrafi");
    app.move_to(None);
    app.plays_on("neutrafi");
    app.close();
    session.stop();
    let app = App::open_on("app", "fake-speakers");

    // The same, for a pin that is written and removed by hand, as one key.
    let id = client::snapshot().id("app").expect("stream");
    let headphones = client::snapshot().serial("fake-headphones");
    let headphones = headphones.expect("serial").to_string();
    Client::connect().set_target(id, Some(&headphones));
    app.plays_on("fake-headphones");
    let session = start_session(&pipe, 1.0);
    app.plays_on("neutrafi");
    Client::connect().set_target(id, None);
    app.plays_on("neutrafi");
    session.stop();
    app.plays_on("fake-speakers");

    // The user pins it to another output.
    Client::connect().set_configured(Some("fake-headphones"));
    app.plays_on("fake-headphones");
    let session = start_session(&pipe, 1.0);
    app.plays_on("neutrafi");
    app.move_to(Some("fake-speakers"));
    app.close();
    session.stop();
    App::open_on("app", "fake-speakers");
}

#[test]
fn an_app_goes_back_to_its_output_when_another_app_closed_before() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let app = App::open_on("app", "fake-speakers");
    let other = App::open_on("other", "fake-speakers");
    app.move_to(Some("fake-headphones"));
    other.move_to(Some("fake-headphones"));
    other.plays_on("fake-headphones");

    let session = start_session(&pipe, 1.0);
    app.plays_on("neutrafi");
    other.plays_on("neutrafi");
    other.close();
    session.stop();
    app.plays_on("fake-headphones");
}

#[test]
fn a_restart_of_the_session_manager_keeps_the_output_of_an_app() {
    let Some(mut pipe) = pipe::start() else {
        return;
    };
    wait_for_sinks();
    let app = App::open_on("app", "fake-speakers");
    app.move_to(Some("fake-headphones"));
    app.plays_on("fake-headphones");

    let session = start_session(&pipe, 1.0);
    app.plays_on("neutrafi");
    // The session manager writes its state to the disk about a second later.
    pipe::wait_for(WAIT, || saved_outputs(&pipe).contains("fake-headphones"))
        .expect("the output of the app is saved");
    pipe.restart_wireplumber();
    await_graph("neutrafi is the default again", |snap| {
        snap.configured().as_deref() == Some("neutrafi")
    });
    app.plays_on("neutrafi");
    app.close();
    session.stop();
    App::open_on("app", "fake-headphones");
}
