//! Native virtual HID output. Provisioning is explicit and never a startup fallback.
pub mod installer;
mod joycon;
pub mod usbip;
mod viiper;
#[cfg(windows)]
mod windows;

use jc2_core::OutputEvent;
use std::sync::{Arc, Mutex};

pub use viiper::{ViiperConfig, ViiperSink};

/// Interrupt activity per side, independent of radio and mapping throughput.
#[derive(Debug, Default)]
pub struct HidMeter {
    pub completed: std::sync::atomic::AtomicU64,
    pub submitted: std::sync::atomic::AtomicU64,
    pub ticks: std::sync::atomic::AtomicU64,
    pub missed: std::sync::atomic::AtomicU64,
    pub idle: std::sync::atomic::AtomicU64,
    pub max_gap_us: std::sync::atomic::AtomicU64,
}

pub type Result<T> = std::result::Result<T, OutputError>;

#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    #[error("invalid output configuration: {0}")]
    InvalidConfig(String),
    #[error("output operation failed: {0}")]
    Protocol(String),
    #[error("output operation timed out: {0}")]
    Timeout(&'static str),
    #[error("output is closed")]
    Closed,
    #[error("output queue is busy")]
    Busy,
    #[error("operation is unsupported: {0}")]
    Unsupported(String),
    #[error("driver operation is blocked: {0}")]
    Blocked(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl From<viiper_client::ViiperError> for OutputError {
    fn from(value: viiper_client::ViiperError) -> Self {
        Self::Protocol(value.to_string())
    }
}

/// Called from the engine, never from a GUI redraw. Errors retire the output session.
pub trait Sink: Send {
    fn send(&mut self, event: &OutputEvent) -> Result<()>;
    fn neutralize(&mut self) -> Result<()>;
    fn close(&mut self) -> Result<()>;
}

/// Explicit in-memory test backend. It never enumerates hardware or opens sockets.
#[derive(Clone, Default)]
pub struct RecordingSink {
    records: Arc<Mutex<Vec<OutputEvent>>>,
    closed: bool,
}

impl RecordingSink {
    pub fn events(&self) -> Vec<OutputEvent> {
        self.records
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Sink for RecordingSink {
    fn send(&mut self, event: &OutputEvent) -> Result<()> {
        if self.closed {
            return Err(OutputError::Closed);
        }
        self.records
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(event.clone());
        Ok(())
    }

    fn neutralize(&mut self) -> Result<()> {
        self.send(&OutputEvent::Keyboard {
            pressed: Vec::new(),
        })?;
        self.send(&OutputEvent::Mouse {
            buttons: 0,
            dx: 0,
            dy: 0,
            wheel: 0,
            horizontal_wheel: 0,
        })?;
        self.send(&OutputEvent::Gamepad {
            state: Default::default(),
        })
    }

    fn close(&mut self) -> Result<()> {
        if !self.closed {
            self.neutralize()?;
            self.closed = true;
        }
        Ok(())
    }
}
