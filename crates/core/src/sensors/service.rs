//! Serviço síncrono de sensores: combina GPU e CPU em [`SensorUpdate`],
//! aplica histerese de falha, deduplica mudanças e calcula o próximo
//! intervalo com backoff.
//!
//! O serviço não conhece relógio global: recebe `now_unix_ms` em cada poll.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use crate::cpu_ipc::{CpuIpcError, CpuReading};
use crate::domain::{ReadingState, UnavailableReason};

use super::{GpuProvider, GpuSource, SensorError, is_plausible_gpu_temp};

const FAILURES_TO_UNAVAILABLE: u32 = 2;
const BACKOFF_AFTER_ONE_FAILURE: Duration = Duration::from_secs(5);
const BACKOFF_AFTER_TWO_FAILURES: Duration = Duration::from_secs(15);
const BACKOFF_PERSISTENT: Duration = Duration::from_secs(60);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
const CPU_VALID_MIN_C: f32 = 10.0;
const CPU_VALID_MAX_C: f32 = 110.0;

/// Fonte de leitura da CPU. Implementações são `Send` e consultadas na thread
/// de sensores.
pub trait CpuSource: Send {
    fn read(&self, now_unix_ms: i64) -> Result<CpuReading, CpuIpcError>;
}

enum FakeCpuMode {
    Sequence {
        pending: VecDeque<Result<CpuReading, CpuIpcError>>,
        last: Result<CpuReading, CpuIpcError>,
    },
    Fixed(f32),
}

/// Fonte falsa de CPU para testes e para o modo `MONITOR_DE_BARRA_FAKE`.
///
/// `new` percorre o roteiro e repete o último item quando ele acaba;
/// `constant` repete sempre o mesmo resultado; `fixed` devolve uma leitura
/// `Ok` com o horário do poll.
pub struct FakeCpu {
    mode: Mutex<FakeCpuMode>,
}

impl FakeCpu {
    /// Cria uma fonte com roteiro. Depois do último item, ele é repetido.
    pub fn new(results: Vec<Result<CpuReading, CpuIpcError>>) -> Self {
        Self {
            mode: Mutex::new(FakeCpuMode::Sequence {
                pending: results.into_iter().collect(),
                last: Err(CpuIpcError::NotCreated),
            }),
        }
    }

    /// Repete sempre o mesmo resultado.
    pub fn constant(result: Result<CpuReading, CpuIpcError>) -> Self {
        Self::new(vec![result])
    }

    /// Devolve sempre `Ok(temp_c)` com `at_unix_ms` igual ao `now` do poll.
    pub fn fixed(temp_c: f32) -> Self {
        Self {
            mode: Mutex::new(FakeCpuMode::Fixed(temp_c)),
        }
    }
}

impl CpuSource for FakeCpu {
    fn read(&self, now_unix_ms: i64) -> Result<CpuReading, CpuIpcError> {
        let mut mode = self
            .mode
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match &mut *mode {
            FakeCpuMode::Fixed(temp_c) => Ok(CpuReading {
                temp_c: *temp_c,
                at_unix_ms: now_unix_ms,
            }),
            FakeCpuMode::Sequence { pending, last } => {
                if let Some(next) = pending.pop_front() {
                    if pending.is_empty() {
                        *last = next;
                    }
                    next
                } else {
                    *last
                }
            }
        }
    }
}

/// Estado combinado dos sensores após um ciclo de leitura.
#[derive(Debug, Clone, PartialEq)]
pub struct SensorUpdate {
    pub gpu: ReadingState,
    pub gpu_adapter: Option<String>,
    pub gpu_source: Option<GpuSource>,
    pub cpu: ReadingState,
    pub changed: bool,
}

struct GpuLastGood {
    temp_c: f32,
    adapter_name: Option<String>,
    source: GpuSource,
    at_unix_ms: i64,
}

/// Combina as leituras de GPU e CPU em atualizações deduplicadas.
pub struct SensorService {
    gpu: Box<dyn GpuProvider>,
    cpu: Box<dyn CpuSource>,
    gpu_failures: u32,
    cpu_failures: u32,
    gpu_last_good: Option<GpuLastGood>,
    cpu_last_good: Option<CpuReading>,
    last_emitted: Option<SensorUpdate>,
}

impl SensorService {
    pub fn new(gpu: Box<dyn GpuProvider>, cpu: Box<dyn CpuSource>) -> Self {
        Self {
            gpu,
            cpu,
            gpu_failures: 0,
            cpu_failures: 0,
            gpu_last_good: None,
            cpu_last_good: None,
            last_emitted: None,
        }
    }

    /// Lê GPU e CPU uma vez e devolve o estado combinado.
    ///
    /// `changed` só é `true` quando valor ou estado mudou desde o último
    /// poll; horários novos com o mesmo valor não contam como mudança.
    pub fn poll(&mut self, now_unix_ms: i64) -> SensorUpdate {
        let (gpu, gpu_adapter, gpu_source) = self.poll_gpu(now_unix_ms);
        let cpu = self.poll_cpu(now_unix_ms);
        let candidate = SensorUpdate {
            gpu,
            gpu_adapter,
            gpu_source,
            cpu,
            changed: false,
        };

        if let Some(last) = &self.last_emitted
            && same_sensor_state(last, &candidate)
        {
            let mut unchanged = last.clone();
            unchanged.changed = false;
            return unchanged;
        }

        let mut emitted = candidate.clone();
        emitted.changed = true;
        let mut stored = candidate;
        stored.changed = false;
        self.last_emitted = Some(stored);
        emitted
    }

    /// Próximo intervalo de leitura: o configurado quando não há falhas;
    /// em falha persistente, `max(configurado, backoff)` limitado a 60 s.
    pub fn next_interval(&self, configured: Duration) -> Duration {
        let failures = self.gpu_failures.max(self.cpu_failures);
        if failures == 0 {
            return configured;
        }
        let backoff = match failures {
            1 => BACKOFF_AFTER_ONE_FAILURE,
            2 => BACKOFF_AFTER_TWO_FAILURES,
            _ => BACKOFF_PERSISTENT,
        };
        configured.max(backoff).min(MAX_BACKOFF)
    }

    fn poll_gpu(&mut self, now_unix_ms: i64) -> (ReadingState, Option<String>, Option<GpuSource>) {
        let sample = self.gpu.sample();
        // A reserva da cadeia pode guardar o motivo real (por exemplo, NVML
        // indisponível) mesmo quando `sample` devolve `Unavailable`.
        let fallback_error = self.gpu.fallback_init_error().cloned();
        let result = match sample {
            Ok(reading) if is_plausible_gpu_temp(reading.temp_c) => Ok(reading),
            Ok(_) => Err(SensorError::Unavailable),
            Err(error) => Err(error),
        };

        match result {
            Ok(reading) => {
                self.gpu_failures = 0;
                self.gpu_last_good = Some(GpuLastGood {
                    temp_c: reading.temp_c,
                    adapter_name: reading.adapter_name.clone(),
                    source: reading.source,
                    at_unix_ms: now_unix_ms,
                });
                (
                    ReadingState::Ok {
                        value_c: reading.temp_c,
                        at_unix_ms: now_unix_ms,
                    },
                    reading.adapter_name,
                    Some(reading.source),
                )
            }
            Err(error) => {
                self.gpu_failures = self.gpu_failures.saturating_add(1);
                let effective_error = fallback_error.as_ref().unwrap_or(&error);
                let (adapter, source) = self.gpu_last_good.as_ref().map_or((None, None), |last| {
                    (last.adapter_name.clone(), Some(last.source))
                });
                let state = if self.gpu_failures < FAILURES_TO_UNAVAILABLE {
                    match &self.gpu_last_good {
                        Some(last) => ReadingState::Stale {
                            value_c: last.temp_c,
                            at_unix_ms: last.at_unix_ms,
                        },
                        None => ReadingState::Unavailable(gpu_unavailable_reason(effective_error)),
                    }
                } else {
                    ReadingState::Unavailable(gpu_unavailable_reason(effective_error))
                };
                (state, adapter, source)
            }
        }
    }

    fn poll_cpu(&mut self, now_unix_ms: i64) -> ReadingState {
        let result = match self.cpu.read(now_unix_ms) {
            Ok(reading) if is_plausible_cpu_temp(reading.temp_c) => Ok(reading),
            Ok(_) => Err(CpuIpcError::ReadError),
            Err(error) => Err(error),
        };

        match result {
            Ok(reading) => {
                self.cpu_failures = 0;
                self.cpu_last_good = Some(reading);
                ReadingState::Ok {
                    value_c: reading.temp_c,
                    at_unix_ms: reading.at_unix_ms,
                }
            }
            Err(error) => {
                self.cpu_failures = self.cpu_failures.saturating_add(1);
                if self.cpu_failures < FAILURES_TO_UNAVAILABLE
                    && let Some(last) = self.cpu_last_good
                {
                    return ReadingState::Stale {
                        value_c: last.temp_c,
                        at_unix_ms: last.at_unix_ms,
                    };
                }
                ReadingState::Unavailable(cpu_unavailable_reason(error))
            }
        }
    }
}

fn is_plausible_cpu_temp(temp_c: f32) -> bool {
    temp_c.is_finite() && (CPU_VALID_MIN_C..=CPU_VALID_MAX_C).contains(&temp_c)
}

fn gpu_unavailable_reason(error: &SensorError) -> UnavailableReason {
    match error {
        SensorError::NotSupported => UnavailableReason::UnsupportedHardware,
        SensorError::Unavailable | SensorError::Driver(_) | SensorError::Io(_) => {
            UnavailableReason::NoReading
        }
    }
}

fn cpu_unavailable_reason(error: CpuIpcError) -> UnavailableReason {
    match error {
        CpuIpcError::NotCreated => UnavailableReason::NeedsSetup,
        CpuIpcError::DriverMissing => UnavailableReason::DriverMissing,
        CpuIpcError::UnsupportedCpu => UnavailableReason::UnsupportedHardware,
        CpuIpcError::ReadError
        | CpuIpcError::Stale
        | CpuIpcError::Torn
        | CpuIpcError::BadMagic
        | CpuIpcError::BadVersion => UnavailableReason::NoReading,
    }
}

fn same_sensor_state(left: &SensorUpdate, right: &SensorUpdate) -> bool {
    left.gpu_adapter == right.gpu_adapter
        && left.gpu_source == right.gpu_source
        && same_reading_state(&left.gpu, &right.gpu)
        && same_reading_state(&left.cpu, &right.cpu)
}

/// Compara valor e estado, ignorando `at_unix_ms`: um horário novo com o
/// mesmo valor não é mudança de sensor.
fn same_reading_state(left: &ReadingState, right: &ReadingState) -> bool {
    match (left, right) {
        (
            ReadingState::Ok {
                value_c: left_value,
                ..
            },
            ReadingState::Ok {
                value_c: right_value,
                ..
            },
        )
        | (
            ReadingState::Stale {
                value_c: left_value,
                ..
            },
            ReadingState::Stale {
                value_c: right_value,
                ..
            },
        ) => left_value == right_value,
        (ReadingState::Unavailable(left_reason), ReadingState::Unavailable(right_reason)) => {
            left_reason == right_reason
        }
        (ReadingState::Error, ReadingState::Error)
        | (ReadingState::Loading, ReadingState::Loading) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::{GpuChain, GpuReading};

    struct FailingPrimary;

    impl GpuProvider for FailingPrimary {
        fn sample(&mut self) -> Result<GpuReading, SensorError> {
            Err(SensorError::Unavailable)
        }
    }

    fn fake_cpu() -> Box<dyn CpuSource> {
        Box::new(FakeCpu::fixed(52.0))
    }

    #[test]
    fn service_surfaces_gpu_chain_fallback_init_not_supported() {
        let chain = GpuChain::with_factory(
            Box::new(FailingPrimary),
            Box::new(|| Err(SensorError::NotSupported)),
        );
        let mut service = SensorService::new(Box::new(chain), fake_cpu());

        let first = service.poll(1_000);
        assert_eq!(
            first.gpu,
            ReadingState::Unavailable(UnavailableReason::NoReading)
        );
        let second = service.poll(6_000);
        assert_eq!(
            second.gpu,
            ReadingState::Unavailable(UnavailableReason::NoReading)
        );
        assert!(!second.changed);

        let third = service.poll(20_000);
        assert!(third.changed);
        assert_eq!(
            third.gpu,
            ReadingState::Unavailable(UnavailableReason::UnsupportedHardware),
            "motivo da reserva da cadeia não pode ser descartado"
        );
        let fourth = service.poll(60_000);
        assert!(!fourth.changed);
        assert_eq!(fourth.gpu, third.gpu);
    }

    #[test]
    fn service_gpu_chain_fallback_init_driver_failure_stays_no_reading() {
        let chain = GpuChain::with_factory(
            Box::new(FailingPrimary),
            Box::new(|| Err(SensorError::Driver("nvml.dll ausente".to_string()))),
        );
        let mut service = SensorService::new(Box::new(chain), fake_cpu());
        for now in [1_000, 6_000, 20_000] {
            let update = service.poll(now);
            assert_eq!(
                update.gpu,
                ReadingState::Unavailable(UnavailableReason::NoReading)
            );
        }
    }
}
