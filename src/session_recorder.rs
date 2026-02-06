//! Session Recording Module
//! 
//! Provides functionality to record remote desktop sessions for later playback.
//! Records session events, screen captures, and input actions.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use hbb_common::{log, ResultType, bail};

/// Recording state
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingState {
    /// Not recording
    Idle,
    /// Currently recording
    Recording,
    /// Recording paused
    Paused,
    /// Recording completed
    Completed,
}

/// Session recording metadata
#[derive(Debug, Clone)]
pub struct RecordingMetadata {
    /// Unique session ID
    pub session_id: String,
    /// Remote peer ID
    pub peer_id: String,
    /// Recording start time (Unix timestamp)
    pub start_time: u64,
    /// Recording end time (Unix timestamp)  
    pub end_time: Option<u64>,
    /// Total duration in seconds
    pub duration_secs: u64,
    /// File size in bytes
    pub file_size: u64,
    /// Recording format version
    pub format_version: String,
}

/// Event types that can be recorded
#[derive(Debug, Clone)]
pub enum SessionEvent {
    /// Session started
    SessionStart { peer_id: String, timestamp: u64 },
    /// Session ended
    SessionEnd { timestamp: u64 },
    /// Screen frame captured
    FrameCapture { timestamp: u64, width: u32, height: u32, size_bytes: u64 },
    /// Mouse input event
    MouseInput { timestamp: u64, x: i32, y: i32, button: u8, action: String },
    /// Keyboard input event
    KeyboardInput { timestamp: u64, key_code: u32, pressed: bool },
    /// Clipboard event
    ClipboardEvent { timestamp: u64, direction: String },
    /// File transfer event
    FileTransfer { timestamp: u64, filename: String, size_bytes: u64, direction: String },
    /// Connection quality snapshot
    QualitySnapshot { timestamp: u64, latency_ms: u64, quality: String },
    /// Custom marker/annotation
    Marker { timestamp: u64, label: String },
}

impl SessionEvent {
    /// Serializes event to a line for recording
    pub fn to_record_line(&self) -> String {
        match self {
            SessionEvent::SessionStart { peer_id, timestamp } => {
                format!("{}|SESSION_START|{}\n", timestamp, peer_id)
            }
            SessionEvent::SessionEnd { timestamp } => {
                format!("{}|SESSION_END\n", timestamp)
            }
            SessionEvent::FrameCapture { timestamp, width, height, size_bytes } => {
                format!("{}|FRAME|{}x{}|{}\n", timestamp, width, height, size_bytes)
            }
            SessionEvent::MouseInput { timestamp, x, y, button, action } => {
                format!("{}|MOUSE|{}|{}|{}|{}\n", timestamp, x, y, button, action)
            }
            SessionEvent::KeyboardInput { timestamp, key_code, pressed } => {
                format!("{}|KEY|{}|{}\n", timestamp, key_code, if *pressed { "DOWN" } else { "UP" })
            }
            SessionEvent::ClipboardEvent { timestamp, direction } => {
                format!("{}|CLIPBOARD|{}\n", timestamp, direction)
            }
            SessionEvent::FileTransfer { timestamp, filename, size_bytes, direction } => {
                format!("{}|FILE|{}|{}|{}\n", timestamp, filename, size_bytes, direction)
            }
            SessionEvent::QualitySnapshot { timestamp, latency_ms, quality } => {
                format!("{}|QUALITY|{}|{}\n", timestamp, latency_ms, quality)
            }
            SessionEvent::Marker { timestamp, label } => {
                format!("{}|MARKER|{}\n", timestamp, label)
            }
        }
    }
}

/// Session Recorder for capturing remote session activity
pub struct SessionRecorder {
    /// Current recording state
    state: RecordingState,
    /// Session ID being recorded
    session_id: Option<String>,
    /// Peer ID being recorded
    peer_id: Option<String>,
    /// Output directory for recordings
    output_dir: PathBuf,
    /// Current recording file writer
    writer: Option<BufWriter<File>>,
    /// Recording start time
    start_time: Option<Instant>,
    /// Recording start timestamp (Unix)
    start_timestamp: Option<u64>,
    /// Total pause duration
    pause_duration: Duration,
    /// Pause start time
    pause_start: Option<Instant>,
    /// Event counter
    event_count: u64,
    /// Bytes written
    bytes_written: u64,
}

impl SessionRecorder {
    /// Creates a new SessionRecorder with the specified output directory
    pub fn new(output_dir: &str) -> Self {
        Self {
            state: RecordingState::Idle,
            session_id: None,
            peer_id: None,
            output_dir: PathBuf::from(output_dir),
            writer: None,
            start_time: None,
            start_timestamp: None,
            pause_duration: Duration::ZERO,
            pause_start: None,
            event_count: 0,
            bytes_written: 0,
        }
    }

    /// Gets current recording state
    pub fn get_state(&self) -> RecordingState {
        self.state
    }

    /// Returns whether currently recording
    pub fn is_recording(&self) -> bool {
        self.state == RecordingState::Recording
    }

    /// Starts a new recording session
    pub fn start_recording(&mut self, peer_id: &str) -> ResultType<String> {
        if self.state == RecordingState::Recording {
            bail!("Already recording a session");
        }

        // Generate unique session ID
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let session_id = format!("session_{}_{}", peer_id, timestamp);

        // Ensure output directory exists
        fs::create_dir_all(&self.output_dir)?;

        // Create recording file
        let filename = format!("{}.rdrec", session_id);
        let filepath = self.output_dir.join(&filename);
        let file = File::create(&filepath)?;
        let mut writer = BufWriter::new(file);

        // Write header
        let header = format!(
            "RUSTDESK_RECORDING_V1\nSESSION_ID={}\nPEER_ID={}\nSTART_TIME={}\n---\n",
            session_id, peer_id, timestamp
        );
        writer.write_all(header.as_bytes())?;

        self.session_id = Some(session_id.clone());
        self.peer_id = Some(peer_id.to_string());
        self.writer = Some(writer);
        self.start_time = Some(Instant::now());
        self.start_timestamp = Some(timestamp);
        self.state = RecordingState::Recording;
        self.event_count = 0;
        self.bytes_written = header.len() as u64;
        self.pause_duration = Duration::ZERO;

        // Record session start event
        self.record_event(SessionEvent::SessionStart {
            peer_id: peer_id.to_string(),
            timestamp,
        })?;

        log::info!("Session recording started: {}", session_id);
        Ok(session_id)
    }

    /// Pauses the current recording
    pub fn pause_recording(&mut self) -> ResultType<()> {
        if self.state != RecordingState::Recording {
            bail!("Not currently recording");
        }

        self.pause_start = Some(Instant::now());
        self.state = RecordingState::Paused;
        log::info!("Session recording paused");
        Ok(())
    }

    /// Resumes a paused recording
    pub fn resume_recording(&mut self) -> ResultType<()> {
        if self.state != RecordingState::Paused {
            bail!("Recording is not paused");
        }

        if let Some(pause_start) = self.pause_start.take() {
            self.pause_duration += pause_start.elapsed();
        }
        self.state = RecordingState::Recording;
        log::info!("Session recording resumed");
        Ok(())
    }

    /// Stops the current recording and returns the output file path
    pub fn stop_recording(&mut self) -> ResultType<PathBuf> {
        if self.state == RecordingState::Idle || self.state == RecordingState::Completed {
            bail!("No active recording to stop");
        }

        // Resume if paused to calculate final duration
        if self.state == RecordingState::Paused {
            if let Some(pause_start) = self.pause_start.take() {
                self.pause_duration += pause_start.elapsed();
            }
        }

        let end_timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        // Record session end event
        self.record_event(SessionEvent::SessionEnd { timestamp: end_timestamp })?;

        // Write footer
        if let Some(ref mut writer) = self.writer {
            let footer = format!(
                "---\nEND_TIME={}\nEVENT_COUNT={}\nBYTES_WRITTEN={}\n",
                end_timestamp, self.event_count, self.bytes_written
            );
            writer.write_all(footer.as_bytes())?;
            writer.flush()?;
        }

        // Build output path
        let session_id = self.session_id.as_ref().unwrap();
        let filepath = self.output_dir.join(format!("{}.rdrec", session_id));

        // Cleanup state
        self.writer = None;
        self.state = RecordingState::Completed;

        log::info!("Session recording stopped: {:?}", filepath);
        Ok(filepath)
    }

    /// Records a session event
    pub fn record_event(&mut self, event: SessionEvent) -> ResultType<()> {
        if self.state != RecordingState::Recording {
            return Ok(()); // Silently ignore if not recording
        }

        if let Some(ref mut writer) = self.writer {
            let line = event.to_record_line();
            let bytes = line.as_bytes();
            writer.write_all(bytes)?;
            self.event_count += 1;
            self.bytes_written += bytes.len() as u64;
        }

        Ok(())
    }

    /// Gets the current recording duration (excluding pauses)
    pub fn get_recording_duration(&self) -> Option<Duration> {
        self.start_time.map(|start| {
            let elapsed = start.elapsed();
            let pause_dur = if self.state == RecordingState::Paused {
                self.pause_start.map(|p| p.elapsed()).unwrap_or_default() + self.pause_duration
            } else {
                self.pause_duration
            };
            elapsed.saturating_sub(pause_dur)
        })
    }

    /// Gets recording metadata
    pub fn get_metadata(&self) -> Option<RecordingMetadata> {
        let session_id = self.session_id.as_ref()?;
        let peer_id = self.peer_id.as_ref()?;
        let start_time = self.start_timestamp?;

        Some(RecordingMetadata {
            session_id: session_id.clone(),
            peer_id: peer_id.clone(),
            start_time,
            end_time: if self.state == RecordingState::Completed {
                Some(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs())
            } else {
                None
            },
            duration_secs: self.get_recording_duration()
                .map(|d| d.as_secs())
                .unwrap_or(0),
            file_size: self.bytes_written,
            format_version: "1.0".to_string(),
        })
    }

    /// Adds a custom marker/annotation to the recording
    pub fn add_marker(&mut self, label: &str) -> ResultType<()> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        
        self.record_event(SessionEvent::Marker {
            timestamp,
            label: label.to_string(),
        })
    }

    /// Gets list of recording files in the output directory
    pub fn list_recordings(&self) -> ResultType<Vec<PathBuf>> {
        let mut recordings = Vec::new();
        
        if self.output_dir.exists() {
            for entry in fs::read_dir(&self.output_dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.extension().map(|e| e == "rdrec").unwrap_or(false) {
                    recordings.push(path);
                }
            }
        }

        // Sort by modification time, newest first
        recordings.sort_by(|a, b| {
            let a_time = fs::metadata(a).and_then(|m| m.modified()).ok();
            let b_time = fs::metadata(b).and_then(|m| m.modified()).ok();
            b_time.cmp(&a_time)
        });

        Ok(recordings)
    }
}

impl Default for SessionRecorder {
    fn default() -> Self {
        // Use temp directory as default output
        let temp_dir = std::env::temp_dir().join("rustdesk_recordings");
        Self::new(temp_dir.to_str().unwrap_or("/tmp/rustdesk_recordings"))
    }
}

lazy_static::lazy_static! {
    /// Global session recorder instance
    pub static ref SESSION_RECORDER: Arc<Mutex<SessionRecorder>> = 
        Arc::new(Mutex::new(SessionRecorder::default()));
}

// Convenience functions

/// Starts recording the current session
pub fn start_recording(peer_id: &str) -> ResultType<String> {
    SESSION_RECORDER.lock()
        .map_err(|e| hbb_common::anyhow::anyhow!("Lock error: {}", e))?
        .start_recording(peer_id)
}

/// Stops the current recording
pub fn stop_recording() -> ResultType<PathBuf> {
    SESSION_RECORDER.lock()
        .map_err(|e| hbb_common::anyhow::anyhow!("Lock error: {}", e))?
        .stop_recording()
}

/// Checks if currently recording
pub fn is_recording() -> bool {
    SESSION_RECORDER.lock()
        .map(|r| r.is_recording())
        .unwrap_or(false)
}

/// Gets the current recording duration
pub fn get_recording_duration() -> Option<Duration> {
    SESSION_RECORDER.lock()
        .ok()
        .and_then(|r| r.get_recording_duration())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_session_recorder_new() {
        let recorder = SessionRecorder::new("/tmp/test_recordings");
        assert_eq!(recorder.get_state(), RecordingState::Idle);
        assert!(!recorder.is_recording());
    }

    #[test]
    fn test_event_serialization() {
        let event = SessionEvent::SessionStart {
            peer_id: "test123".to_string(),
            timestamp: 1234567890,
        };
        let line = event.to_record_line();
        assert!(line.contains("SESSION_START"));
        assert!(line.contains("test123"));
    }

    #[test]
    fn test_recording_state() {
        assert_eq!(RecordingState::Idle, RecordingState::Idle);
        assert_ne!(RecordingState::Recording, RecordingState::Paused);
    }
}
