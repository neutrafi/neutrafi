//! One active survey: its positions, status and snapshot.

#[allow(clippy::wildcard_imports)]
use super::*;

/// One active survey.
pub struct ActiveSurvey {
    pub(super) survey_id: String,
    pub(super) name: String,
    pub(super) data_dir: PathBuf,
    pub(super) sweep: SweepSettings,
    pub(super) started_at_ms: u64,
    pub(super) points: Vec<SurveyPoint>,
    pub(super) current: usize,
    pub(super) completed: bool,
    pub(super) phone_joined: bool,
    pub(super) event_sink: Option<SurveyEventSink>,
    pub(super) capture_sink: Option<PhoneCaptureSink>,
    pub(super) playback_sink: Option<SweepPlaybackSink>,
    /// The capture the desktop asked for and is waiting on.
    pub(super) pending: Option<PendingCapture>,
    /// Number of the next capture request, for unique wire point ids.
    pub(super) next_request: u64,
    /// Phone association persisted under the survey's recordings directory.
    pub(super) link: SurveyLink,
    /// Whether changes are written to disk (live surveys started by the hub).
    pub(super) persist_links: bool,
    /// Restored from a saved link after a desktop restart.
    pub(super) resumed: bool,
    /// Why the last phone join was refused, shown on the desktop.
    pub(super) join_rejection: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct SurveyPoint {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) x_m: f64,
    pub(super) y_m: f64,
    pub(super) note: String,
    pub(super) captured: bool,
    pub(super) phase: CapturePhase,
    pub(super) playback_start_host_time_ns: Option<u64>,
    pub(super) capture: Option<CaptureRecord>,
}

const POSITIONS: [(f64, f64, &str); MAX_POINT_COUNT] = [
    (3.0, 2.76, "Seat centre"),
    (2.05, 2.52, "Left of seat"),
    (3.92, 2.58, "Right of seat"),
    (2.32, 2.16, "Front left"),
    (3.62, 2.1, "Front right"),
    (2.2, 3.4, "Back left"),
    (3.8, 3.42, "Back right"),
    (3.0, 1.72, "Front centre"),
    (3.0, 3.5, "Back centre"),
    (1.55, 2.95, "Far left"),
    (4.5, 2.98, "Far right"),
    (2.4, 1.35, "Front far left"),
    (3.6, 1.35, "Front far right"),
    (2.4, 3.9, "Rear far left"),
    (3.6, 3.9, "Rear far right"),
];

impl ActiveSurvey {
    /// Start one survey. The caller owns the returned value.
    pub fn new(
        data_dir: impl Into<PathBuf>,
        name: impl Into<String>,
        point_count: usize,
        sweep: SweepSettings,
        event_sink: Option<SurveyEventSink>,
        playback_sink: Option<SweepPlaybackSink>,
    ) -> Result<Self, SurveyError> {
        sweep.validate()?;
        let name = name.into();
        let count = point_count.clamp(MIN_POINT_COUNT, MAX_POINT_COUNT);
        let sequence = NEXT_SURVEY.fetch_add(1, Ordering::Relaxed);
        let survey_id = format!("srv_{:x}_{sequence:x}", unix_ms());
        let points = POSITIONS
            .iter()
            .take(count)
            .enumerate()
            .map(|(index, (x_m, y_m, note))| SurveyPoint {
                id: format!("pt_{:03}", index + 1),
                label: (index + 1).to_string(),
                x_m: *x_m,
                y_m: *y_m,
                note: (*note).to_string(),
                captured: false,
                phase: if index == 0 {
                    CapturePhase::Ready
                } else {
                    CapturePhase::Pending
                },
                playback_start_host_time_ns: None,
                capture: None,
            })
            .collect();
        let link = SurveyLink::new(
            survey_id.clone(),
            name.clone(),
            count,
            sweep.clone(),
            survey_link::now_ms(),
        );
        Ok(Self {
            survey_id,
            name,
            data_dir: data_dir.into(),
            sweep,
            started_at_ms: unix_ms(),
            points,
            current: 0,
            completed: false,
            phone_joined: false,
            event_sink,
            capture_sink: None,
            playback_sink,
            pending: None,
            next_request: 1,
            link,
            persist_links: false,
            resumed: false,
            join_rejection: None,
        })
    }

    /// Stable survey id.
    pub fn survey_id(&self) -> &str {
        &self.survey_id
    }

    /// Whether every point is captured.
    pub fn completed(&self) -> bool {
        self.completed
    }

    /// Current protocol status.
    pub fn status(&self) -> SurveyStatus {
        let point_count = self.points.len().max(1) as u32;
        let point_index = if self.completed {
            point_count
        } else {
            (self.current + 1).min(self.points.len()) as u32
        };
        SurveyStatus {
            survey_id: self.survey_id.clone(),
            point_index,
            point_count,
            role: SurveyRole::PhoneMic,
        }
    }

    /// Serializable snapshot for the hand-off UI.
    pub fn snapshot(&self) -> SurveySnapshot {
        let point_index = if self.completed {
            self.points.len()
        } else {
            self.current + 1
        } as u32;
        let points: Vec<SurveyPointView> = self
            .points
            .iter()
            .enumerate()
            .map(|(index, point)| SurveyPointView {
                id: point.id.clone(),
                label: point.label.clone(),
                x_m: point.x_m,
                y_m: point.y_m,
                note: point.note.clone(),
                status: if point.captured {
                    SurveyPointStatus::Captured
                } else if !self.completed && index == self.current {
                    SurveyPointStatus::Current
                } else {
                    SurveyPointStatus::Pending
                },
                captured: point.captured,
                phase: point.phase,
                playback_start_host_time_ns: point.playback_start_host_time_ns,
                capture: point.capture.clone(),
            })
            .collect();
        let captures = points
            .iter()
            .filter_map(|point| point.capture.clone())
            .collect();
        SurveySnapshot {
            survey_id: self.survey_id.clone(),
            name: self.name.clone(),
            point_index,
            point_count: points.len() as u32,
            phone_joined: self.phone_joined,
            completed: self.completed,
            started_at_ms: self.started_at_ms,
            sweep: self.sweep.clone(),
            points,
            captures,
            resumed: self.resumed,
            join_rejection: self.join_rejection.clone(),
        }
    }

    /// First position guidance event.
    pub fn guidance(&self) -> PositionGuidance {
        let index = if self.completed {
            self.points.len().saturating_sub(1)
        } else {
            self.current.min(self.points.len().saturating_sub(1))
        };
        let point = &self.points[index];
        let previous = if index == 0 {
            point
        } else {
            &self.points[index - 1]
        };
        let dx = point.x_m - previous.x_m;
        let dy = point.y_m - previous.y_m;
        let distance_m = (dx * dx + dy * dy).sqrt();
        let direction_deg = ((dx.atan2(-dy).to_degrees()) + 360.0) % 360.0;
        let guidance = if self.completed {
            Guidance {
                action: GuidanceAction::Done,
                direction_deg: None,
                distance_m: None,
                text: "Survey complete. Review the room profile on the desktop.".to_string(),
            }
        } else if distance_m < 0.05 {
            Guidance {
                action: GuidanceAction::Hold,
                direction_deg: None,
                distance_m: None,
                text: "Place the phone at the seat at ear height and hold still.".to_string(),
            }
        } else {
            let centimeters = (distance_m * 100.0).round().max(10.0) as u32;
            Guidance {
                action: GuidanceAction::Move,
                direction_deg: Some(direction_deg),
                distance_m: Some(distance_m),
                text: format!("Move {centimeters} cm {}", cardinal(direction_deg)),
            }
        };
        let map_points = self
            .points
            .iter()
            .enumerate()
            .map(|(point_index, map_point)| MapPoint {
                id: map_point.id.clone(),
                label: map_point.label.clone(),
                x_m: map_point.x_m,
                y_m: map_point.y_m,
                status: if map_point.captured {
                    PointStatus::Captured
                } else if !self.completed && point_index == self.current {
                    PointStatus::Current
                } else {
                    PointStatus::Pending
                },
                uncertainty_radius_m: Some(if map_point.captured { 0.08 } else { 0.25 }),
            })
            .collect();
        let captured = self.points.iter().filter(|point| point.captured).count();
        let radius_m = (0.25 - 0.02 * captured as f64).max(0.08);
        PositionGuidance {
            survey_id: self.survey_id.clone(),
            point_index: (index + 1) as u32,
            point_count: self.points.len() as u32,
            next_point: MapPoint {
                id: point.id.clone(),
                label: point.label.clone(),
                x_m: point.x_m,
                y_m: point.y_m,
                status: if self.completed {
                    PointStatus::Captured
                } else {
                    PointStatus::Current
                },
                uncertainty_radius_m: Some(radius_m),
            },
            map: SurveyMap {
                width_m: MAP_SIZE_M[0],
                height_m: MAP_SIZE_M[1],
                speakers: vec![
                    MapSpeaker {
                        id: "spk_l".to_string(),
                        label: "L".to_string(),
                        x_m: MAP_SPEAKERS_M[0][0],
                        y_m: MAP_SPEAKERS_M[0][1],
                    },
                    MapSpeaker {
                        id: "spk_r".to_string(),
                        label: "R".to_string(),
                        x_m: MAP_SPEAKERS_M[1][0],
                        y_m: MAP_SPEAKERS_M[1][1],
                    },
                ],
                seat: MapSeat {
                    x_m: MAP_SEAT_M[0],
                    y_m: MAP_SEAT_M[1],
                },
                points: map_points,
            },
            uncertainty: Uncertainty {
                radius_m,
                improved_pct: None,
            },
            guidance,
            level: None,
        }
    }
}
