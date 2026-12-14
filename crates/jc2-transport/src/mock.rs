//! Explicit deterministic transport scenarios. This module never accesses USB.

use jc2_core::{RawReport, ReportFormat};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

use crate::{
    AdapterBinding, AdapterState, AdapterWorker, TransportError, TransportEvent, cancelled, emit,
    spawn_worker,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockStep {
    /// Offset from scenario start, independent of wall clock and CPU scheduling.
    pub at_micros: u64,
    pub action: MockAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MockAction {
    Connected,
    Report {
        bytes: Vec<u8>,
        format: ReportFormat,
    },
    Disconnected {
        reason: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockScenario {
    pub steps: Vec<MockStep>,
}

impl MockScenario {
    pub fn validate(&self) -> Result<(), TransportError> {
        let mut previous_time = 0;
        let mut connected = false;
        for step in &self.steps {
            if step.at_micros < previous_time {
                return Err(TransportError::Configuration(
                    "mock steps must use nondecreasing timestamps".into(),
                ));
            }
            match &step.action {
                MockAction::Connected => {
                    if connected {
                        return Err(TransportError::Configuration(
                            "mock connects an already connected source".into(),
                        ));
                    }
                    connected = true;
                }
                MockAction::Disconnected { .. } => connected = false,
                MockAction::Report { bytes, .. } => {
                    if !connected || bytes.len() > 512 {
                        return Err(TransportError::Configuration(
                            "mock reports require a connected source and at most 512 bytes".into(),
                        ));
                    }
                }
            }
            previous_time = step.at_micros;
        }
        Ok(())
    }
}

pub fn spawn_mock_adapter(
    binding: AdapterBinding,
    scenario: MockScenario,
    events: mpsc::Sender<TransportEvent>,
) -> Result<AdapterWorker, TransportError> {
    scenario.validate()?;
    spawn_worker(
        jc2_core::AdapterId(binding.device_id.clone()),
        move |shutdown| async move {
            let _ = run_scenario(&binding, &scenario, &events, shutdown).await;
        },
    )
}

/// Public async entry point allows CI to substitute Tokio's deterministic clock.
pub async fn run_scenario(
    binding: &AdapterBinding,
    scenario: &MockScenario,
    events: &mpsc::Sender<TransportEvent>,
    mut shutdown: watch::Receiver<bool>,
) -> Result<(), TransportError> {
    scenario.validate()?;
    let start = tokio::time::Instant::now();
    for step in &scenario.steps {
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            biased;
            _ = cancelled(&mut shutdown) => break,
            _ = tokio::time::sleep_until(start + std::time::Duration::from_micros(step.at_micros)) => {},
        }
        let event = match &step.action {
            MockAction::Connected => TransportEvent::State {
                adapter_id: binding.adapter_id.clone(),
                controller_id: Some(binding.controller_id.clone()),
                state: AdapterState::Streaming,
                detail: Some("explicit deterministic mock source".into()),
                mock: true,
            },
            MockAction::Disconnected { reason } => TransportEvent::State {
                adapter_id: binding.adapter_id.clone(),
                controller_id: Some(binding.controller_id.clone()),
                state: AdapterState::Disconnected,
                detail: Some(reason.clone()),
                mock: true,
            },
            MockAction::Report { bytes, format } => TransportEvent::Report(RawReport {
                adapter_id: binding.adapter_id.clone(),
                controller_id: binding.controller_id.clone(),
                side: binding.side,
                format: *format,
                received_micros: step.at_micros,
                bytes: bytes.clone(),
            }),
        };
        emit(events, event).await?;
    }
    emit(
        events,
        TransportEvent::State {
            adapter_id: binding.adapter_id.clone(),
            controller_id: Some(binding.controller_id.clone()),
            state: AdapterState::Stopped,
            detail: Some("mock scenario ended".into()),
            mock: true,
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BluetoothAddress, BluetoothAddressKind};
    use jc2_core::{AdapterId, ControllerId, Side};

    fn binding() -> AdapterBinding {
        AdapterBinding {
            adapter_id: AdapterId("mock-adapter".into()),
            device_id: "mock-usb-port".into(),
            controller_id: ControllerId("mock-controller".into()),
            side: Side::Right,
            peer: BluetoothAddress {
                address: "02:00:00:00:00:01".into(),
                kind: BluetoothAddressKind::Random,
            },
            profile_id: crate::profile::RIGHT_PROFILE_ID.into(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn disconnect_precedes_reconnected_reports_with_preserved_timestamps() {
        let scenario = MockScenario {
            steps: vec![
                MockStep {
                    at_micros: 0,
                    action: MockAction::Connected,
                },
                MockStep {
                    at_micros: 7_500,
                    action: MockAction::Report {
                        bytes: vec![1, 2, 3],
                        format: ReportFormat::RawGatt,
                    },
                },
                MockStep {
                    at_micros: 8_000,
                    action: MockAction::Disconnected {
                        reason: "synthetic USB removal".into(),
                    },
                },
                MockStep {
                    at_micros: 1_008_000,
                    action: MockAction::Connected,
                },
                MockStep {
                    at_micros: 1_015_500,
                    action: MockAction::Report {
                        bytes: vec![4, 5],
                        format: ReportFormat::RawGatt,
                    },
                },
            ],
        };
        let (sender, mut receiver) = mpsc::channel(8);
        let (_stop, shutdown) = watch::channel(false);
        run_scenario(&binding(), &scenario, &sender, shutdown)
            .await
            .unwrap();
        assert!(matches!(
            receiver.recv().await,
            Some(TransportEvent::State {
                state: AdapterState::Streaming,
                mock: true,
                ..
            })
        ));
        assert!(matches!(
            receiver.recv().await,
            Some(TransportEvent::Report(RawReport {
                received_micros: 7_500,
                ..
            }))
        ));
        assert!(matches!(
            receiver.recv().await,
            Some(TransportEvent::State {
                state: AdapterState::Disconnected,
                ..
            })
        ));
        assert!(matches!(
            receiver.recv().await,
            Some(TransportEvent::State {
                state: AdapterState::Streaming,
                ..
            })
        ));
        assert!(matches!(
            receiver.recv().await,
            Some(TransportEvent::Report(RawReport {
                received_micros: 1_015_500,
                ..
            }))
        ));
        assert!(matches!(
            receiver.recv().await,
            Some(TransportEvent::State {
                state: AdapterState::Stopped,
                ..
            })
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_stops_before_future_reports() {
        let scenario = MockScenario {
            steps: vec![
                MockStep {
                    at_micros: 0,
                    action: MockAction::Connected,
                },
                MockStep {
                    at_micros: 60_000_000,
                    action: MockAction::Report {
                        bytes: vec![1],
                        format: ReportFormat::RawGatt,
                    },
                },
            ],
        };
        let (sender, mut receiver) = mpsc::channel(8);
        let (stop, shutdown) = watch::channel(false);
        stop.send(true).unwrap();
        run_scenario(&binding(), &scenario, &sender, shutdown)
            .await
            .unwrap();
        assert!(matches!(
            receiver.recv().await,
            Some(TransportEvent::State {
                state: AdapterState::Stopped,
                ..
            })
        ));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn reports_after_disconnect_require_explicit_reconnection() {
        let scenario = MockScenario {
            steps: vec![MockStep {
                at_micros: 0,
                action: MockAction::Report {
                    bytes: vec![0],
                    format: ReportFormat::RawGatt,
                },
            }],
        };
        assert!(scenario.validate().is_err());
    }
}
