//! Sensores de hardware. A GPU usa D3DKMT como fonte principal e NVML como
//! reserva sob demanda para adaptadores NVIDIA.
//!
//! Este módulo é síncrono: cada ciclo roda em thread bloqueante fora da thread
//! da barra. Nenhum valor é inventado; sem leitura plausível, o resultado é
//! `Err(SensorError::Unavailable)`.

mod cpu_client;
mod gpu_d3dkmt;
mod gpu_nvml;
mod service;

use std::fmt;

pub use cpu_client::CpuClient;
pub use gpu_d3dkmt::D3dkmtGpu;
pub use gpu_nvml::NvmlGpu;
pub use service::{CpuSource, FakeCpu, SensorService, SensorUpdate};

/// Menor temperatura de GPU considerada plausível, em graus Celsius.
pub const GPU_VALID_MIN_C: f32 = 10.0;
/// Maior temperatura de GPU considerada plausível, em graus Celsius.
pub const GPU_VALID_MAX_C: f32 = 110.0;

const DECI_CELSIUS_MIN: u32 = 100;
const DECI_CELSIUS_MAX: u32 = 1100;
const FALLBACK_FAILURE_THRESHOLD: u32 = 2;

/// Leitura de temperatura da GPU com origem e nome do adaptador.
#[derive(Debug, Clone, PartialEq)]
pub struct GpuReading {
    pub temp_c: f32,
    pub adapter_name: Option<String>,
    pub source: GpuSource,
}

/// Fonte que produziu a leitura de GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GpuSource {
    D3dkmt,
    Nvml,
}

impl fmt::Display for GpuSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::D3dkmt => f.write_str("d3dkmt"),
            Self::Nvml => f.write_str("nvml"),
        }
    }
}

/// Falha de leitura de sensor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SensorError {
    Unavailable,
    NotSupported,
    Driver(String),
    Io(String),
}

impl fmt::Display for SensorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("sem leitura"),
            Self::NotSupported => f.write_str("sensor não suportado"),
            Self::Driver(detail) => write!(f, "falha de driver: {detail}"),
            Self::Io(detail) => write!(f, "falha de E/S: {detail}"),
        }
    }
}

impl std::error::Error for SensorError {}

/// Provedor de leitura de GPU. Toda implementação é síncrona e `Send`.
pub trait GpuProvider: Send {
    fn sample(&mut self) -> Result<GpuReading, SensorError>;

    /// Motivo de falha permanente da reserva (por exemplo, NVML ausente),
    /// quando o provedor tiver uma. Provedores sem reserva retornam `None`.
    fn fallback_init_error(&self) -> Option<&SensorError> {
        None
    }
}

/// Converte décimos de grau Celsius crus em graus Celsius arredondados.
///
/// Aceita somente 100..=1100 (10,0–110,0 °C) e arredonda para o grau inteiro
/// mais próximo com `(value + 5) / 10`; qualquer outro valor vira `None`.
pub fn deci_celsius_to_c(value: u32) -> Option<f32> {
    if !(DECI_CELSIUS_MIN..=DECI_CELSIUS_MAX).contains(&value) {
        return None;
    }
    Some(((value + 5) / 10) as f32)
}

fn is_plausible_gpu_temp(temp_c: f32) -> bool {
    temp_c.is_finite() && (GPU_VALID_MIN_C..=GPU_VALID_MAX_C).contains(&temp_c)
}

/// Renderizador básico por software da Microsoft; nunca é uma GPU real.
fn is_basic_render_driver(name: &str) -> bool {
    name.trim()
        .to_ascii_lowercase()
        .contains("basic render driver")
}

/// Heurística pelo nome de registro do adaptador D3DKMT para decidir se a
/// reserva NVML pode ser carregada.
fn is_nvidia_name(name: &str) -> bool {
    const MARKERS: [&str; 7] = [
        "nvidia", "geforce", "quadro", "rtx", "gtx", "tesla", "titan",
    ];
    let lower = name.trim().to_ascii_lowercase();
    MARKERS.iter().any(|marker| lower.contains(marker))
}

/// Escolhe a maior temperatura plausível, ignorando o renderizador básico da
/// Microsoft. Empate mantém a primeira leitura.
pub fn pick_gpu_reading(readings: &[GpuReading]) -> Option<GpuReading> {
    let mut best: Option<&GpuReading> = None;
    for reading in readings {
        if !is_plausible_gpu_temp(reading.temp_c) {
            continue;
        }
        if reading
            .adapter_name
            .as_deref()
            .is_some_and(is_basic_render_driver)
        {
            continue;
        }
        if best.is_none_or(|current| reading.temp_c > current.temp_c) {
            best = Some(reading);
        }
    }
    best.cloned()
}

type FallbackFactory = Box<dyn FnMut() -> Result<Box<dyn GpuProvider>, SensorError> + Send>;

/// Cadeia de provedores de GPU: D3DKMT primeiro; depois de duas falhas
/// seguidas, inicializa a reserva NVML uma única vez.
pub struct GpuChain {
    primary: Box<dyn GpuProvider>,
    fallback_factory: FallbackFactory,
    fallback: Option<Box<dyn GpuProvider>>,
    fallback_init_error: Option<SensorError>,
    fallback_init_attempted: bool,
    primary_failures: u32,
}

impl GpuChain {
    /// Monta a cadeia real: D3DKMT como fonte principal e NVML apenas para
    /// adaptador NVIDIA presente na enumeração D3DKMT.
    pub fn new() -> Self {
        Self::with_factory(
            Box::new(D3dkmtGpu::new()),
            Box::new(|| {
                if !gpu_d3dkmt::nvidia_adapter_present() {
                    return Err(SensorError::NotSupported);
                }
                NvmlGpu::new().map(|gpu| Box::new(gpu) as Box<dyn GpuProvider>)
            }),
        )
    }

    /// Construtor com provedores injetados, usado nos testes sem GPU real.
    fn with_factory(primary: Box<dyn GpuProvider>, fallback_factory: FallbackFactory) -> Self {
        Self {
            primary,
            fallback_factory,
            fallback: None,
            fallback_init_error: None,
            fallback_init_attempted: false,
            primary_failures: 0,
        }
    }

    /// Motivo registrado quando a inicialização da reserva falhou (por
    /// exemplo, `nvml.dll` ausente). A cadeia continua respondendo
    /// `Unavailable` sem tentar carregar de novo.
    pub fn fallback_init_error(&self) -> Option<&SensorError> {
        self.fallback_init_error.as_ref()
    }

    fn sample_fallback(&mut self) -> Result<GpuReading, SensorError> {
        if !self.fallback_init_attempted {
            self.fallback_init_attempted = true;
            match (self.fallback_factory)() {
                Ok(provider) => self.fallback = Some(provider),
                Err(error) => self.fallback_init_error = Some(error),
            }
        }
        match self.fallback.as_mut() {
            Some(provider) => match provider.sample() {
                Ok(reading) if is_plausible_gpu_temp(reading.temp_c) => Ok(reading),
                Ok(_) => Err(SensorError::Unavailable),
                Err(error) => Err(error),
            },
            None => Err(SensorError::Unavailable),
        }
    }
}

impl Default for GpuChain {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuProvider for GpuChain {
    fn fallback_init_error(&self) -> Option<&SensorError> {
        self.fallback_init_error.as_ref()
    }

    fn sample(&mut self) -> Result<GpuReading, SensorError> {
        // A reserva só entra depois de duas falhas já contabilizadas: as duas
        // primeiras tentativas ficam restritas ao D3DKMT.
        let fallback_armed = self.primary_failures >= FALLBACK_FAILURE_THRESHOLD
            || self.fallback.is_some()
            || self.fallback_init_attempted;
        let primary_attempt = match self.primary.sample() {
            Ok(reading) if is_plausible_gpu_temp(reading.temp_c) => Ok(reading),
            Ok(_) => Err(SensorError::Unavailable),
            Err(error) => Err(error),
        };
        match primary_attempt {
            Ok(reading) => {
                self.primary_failures = 0;
                Ok(reading)
            }
            Err(primary_error) => {
                self.primary_failures = self.primary_failures.saturating_add(1);
                if !fallback_armed {
                    return Err(primary_error);
                }
                self.sample_fallback()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    fn reading(temp_c: f32, adapter_name: Option<&str>, source: GpuSource) -> GpuReading {
        GpuReading {
            temp_c,
            adapter_name: adapter_name.map(str::to_string),
            source,
        }
    }

    #[test]
    fn gpu_deci_celsius_accepts_only_plausible_range() {
        for raw in [0, 9, 99, 1110, u32::MAX] {
            assert_eq!(deci_celsius_to_c(raw), None, "raw {raw}");
        }
        assert_eq!(deci_celsius_to_c(100), Some(10.0));
        assert_eq!(deci_celsius_to_c(104), Some(10.0));
        assert_eq!(deci_celsius_to_c(105), Some(11.0));
        assert_eq!(deci_celsius_to_c(455), Some(46.0));
        assert_eq!(deci_celsius_to_c(1100), Some(110.0));
    }

    #[test]
    fn gpu_pick_reading_chooses_highest_plausible_and_ignores_basic_render_driver() {
        let readings = vec![
            reading(
                55.0,
                Some("Microsoft Basic Render Driver"),
                GpuSource::D3dkmt,
            ),
            reading(0.0, Some("NVIDIA GeForce RTX 5070"), GpuSource::D3dkmt),
            reading(44.0, Some("AMD Radeon RX 7900 XTX"), GpuSource::D3dkmt),
            reading(51.5, Some("NVIDIA GeForce RTX 5070"), GpuSource::D3dkmt),
            reading(120.0, Some("Intel(R) UHD Graphics"), GpuSource::D3dkmt),
            reading(f32::NAN, Some("Sensor inválido"), GpuSource::D3dkmt),
        ];

        let picked = pick_gpu_reading(&readings).expect("deveria escolher leitura plausível");
        assert_eq!(picked.temp_c, 51.5);
        assert_eq!(
            picked.adapter_name.as_deref(),
            Some("NVIDIA GeForce RTX 5070")
        );
    }

    #[test]
    fn gpu_pick_reading_ignores_basic_render_driver_case_insensitively() {
        let readings = vec![
            reading(
                80.0,
                Some("microsoft basic render driver"),
                GpuSource::D3dkmt,
            ),
            reading(
                45.0,
                Some("  Microsoft Basic Render Driver  "),
                GpuSource::D3dkmt,
            ),
            reading(
                45.0,
                Some("Intel(R) Arc(TM) A770 Graphics"),
                GpuSource::D3dkmt,
            ),
        ];

        let picked = pick_gpu_reading(&readings).expect("leitura Intel plausível");
        assert_eq!(picked.temp_c, 45.0);
        assert_eq!(
            picked.adapter_name.as_deref(),
            Some("Intel(R) Arc(TM) A770 Graphics")
        );
    }

    #[test]
    fn gpu_pick_reading_returns_none_when_empty_or_implausible() {
        assert!(pick_gpu_reading(&[]).is_none());
        assert!(
            pick_gpu_reading(&[reading(
                0.0,
                Some("Intel(R) UHD Graphics"),
                GpuSource::D3dkmt
            )])
            .is_none()
        );
        assert!(pick_gpu_reading(&[reading(9.9, None, GpuSource::D3dkmt)]).is_none());
        assert!(pick_gpu_reading(&[reading(110.1, None, GpuSource::D3dkmt)]).is_none());
        assert!(
            pick_gpu_reading(&[reading(
                44.0,
                Some("Microsoft Basic Render Driver"),
                GpuSource::D3dkmt
            )])
            .is_none()
        );
    }

    #[test]
    fn gpu_name_detection_recognizes_nvidia_and_basic_render_driver() {
        assert!(is_basic_render_driver("Microsoft Basic Render Driver"));
        assert!(is_basic_render_driver("  microsoft basic render driver  "));
        assert!(!is_basic_render_driver("NVIDIA GeForce RTX 5070"));

        assert!(is_nvidia_name("NVIDIA GeForce RTX 5070"));
        assert!(is_nvidia_name("NVIDIA Quadro RTX 4000"));
        assert!(is_nvidia_name("GeForce GTX 1660 SUPER"));
        assert!(!is_nvidia_name("AMD Radeon RX 7900 XTX"));
        assert!(!is_nvidia_name("Intel(R) UHD Graphics"));
        assert!(!is_nvidia_name("Microsoft Basic Render Driver"));
    }

    struct FailingPrimary {
        calls: Arc<AtomicUsize>,
    }

    impl GpuProvider for FailingPrimary {
        fn sample(&mut self) -> Result<GpuReading, SensorError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(SensorError::Unavailable)
        }
    }

    struct FixedProvider {
        reading: GpuReading,
        calls: Arc<AtomicUsize>,
    }

    impl GpuProvider for FixedProvider {
        fn sample(&mut self) -> Result<GpuReading, SensorError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.reading.clone())
        }
    }

    struct ScriptedProvider {
        results: Arc<Mutex<VecDeque<Result<GpuReading, SensorError>>>>,
        calls: Arc<AtomicUsize>,
    }

    impl GpuProvider for ScriptedProvider {
        fn sample(&mut self) -> Result<GpuReading, SensorError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let mut results = self.results.lock().expect("lock do roteiro");
            results.pop_front().unwrap_or(Err(SensorError::Unavailable))
        }
    }

    type RecordingFactory = Box<dyn FnMut() -> Result<Box<dyn GpuProvider>, SensorError> + Send>;

    fn nvml_factory(inits: Arc<AtomicUsize>, samples: Arc<AtomicUsize>) -> RecordingFactory {
        Box::new(move || {
            inits.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(FixedProvider {
                reading: reading(44.0, Some("NVIDIA GeForce RTX 5070"), GpuSource::Nvml),
                calls: samples.clone(),
            }) as Box<dyn GpuProvider>)
        })
    }

    #[test]
    fn gpu_chain_uses_nvml_only_after_two_consecutive_d3dkmt_failures() {
        let primary_calls = Arc::new(AtomicUsize::new(0));
        let fallback_inits = Arc::new(AtomicUsize::new(0));
        let fallback_samples = Arc::new(AtomicUsize::new(0));
        let mut chain = GpuChain::with_factory(
            Box::new(FailingPrimary {
                calls: primary_calls.clone(),
            }),
            nvml_factory(fallback_inits.clone(), fallback_samples.clone()),
        );

        assert!(chain.sample().is_err(), "primeira chamada só tenta D3DKMT");
        assert_eq!(primary_calls.load(Ordering::SeqCst), 1);
        assert_eq!(fallback_inits.load(Ordering::SeqCst), 0);
        assert_eq!(fallback_samples.load(Ordering::SeqCst), 0);

        assert!(
            chain.sample().is_err(),
            "segunda chamada ainda só tenta D3DKMT"
        );
        assert_eq!(primary_calls.load(Ordering::SeqCst), 2);
        assert_eq!(fallback_inits.load(Ordering::SeqCst), 0);
        assert_eq!(fallback_samples.load(Ordering::SeqCst), 0);

        for expected_primary in 3..=5 {
            let sample = chain
                .sample()
                .expect("NVML deveria responder depois de duas falhas");
            assert_eq!(sample.temp_c, 44.0);
            assert_eq!(sample.source, GpuSource::Nvml);
            assert_eq!(primary_calls.load(Ordering::SeqCst), expected_primary);
            assert_eq!(
                fallback_inits.load(Ordering::SeqCst),
                1,
                "NVML inicializa uma única vez"
            );
            assert_eq!(
                fallback_samples.load(Ordering::SeqCst),
                expected_primary - 2
            );
        }
    }

    #[test]
    fn gpu_chain_never_initializes_nvml_when_d3dkmt_succeeds() {
        let primary_calls = Arc::new(AtomicUsize::new(0));
        let fallback_inits = Arc::new(AtomicUsize::new(0));
        let fallback_samples = Arc::new(AtomicUsize::new(0));
        let mut chain = GpuChain::with_factory(
            Box::new(FixedProvider {
                reading: reading(45.0, Some("NVIDIA GeForce RTX 5070"), GpuSource::D3dkmt),
                calls: primary_calls.clone(),
            }),
            nvml_factory(fallback_inits.clone(), fallback_samples.clone()),
        );

        for _ in 0..5 {
            let sample = chain.sample().expect("D3DKMT responde");
            assert_eq!(sample.temp_c, 45.0);
            assert_eq!(sample.source, GpuSource::D3dkmt);
        }
        assert_eq!(primary_calls.load(Ordering::SeqCst), 5);
        assert_eq!(
            fallback_inits.load(Ordering::SeqCst),
            0,
            "NVML nunca é inicializada quando D3DKMT responde"
        );
        assert_eq!(fallback_samples.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn gpu_chain_requires_two_consecutive_failures_to_arm_fallback() {
        let primary_calls = Arc::new(AtomicUsize::new(0));
        let fallback_inits = Arc::new(AtomicUsize::new(0));
        let fallback_samples = Arc::new(AtomicUsize::new(0));
        let results = Arc::new(Mutex::new(VecDeque::from([
            Err(SensorError::Unavailable),
            Ok(reading(
                45.0,
                Some("NVIDIA GeForce RTX 5070"),
                GpuSource::D3dkmt,
            )),
            Err(SensorError::Unavailable),
            Err(SensorError::Unavailable),
            Err(SensorError::Unavailable),
        ])));
        let mut chain = GpuChain::with_factory(
            Box::new(ScriptedProvider {
                results: results.clone(),
                calls: primary_calls.clone(),
            }),
            nvml_factory(fallback_inits.clone(), fallback_samples.clone()),
        );

        assert!(chain.sample().is_err());
        let second = chain.sample().expect("segunda chamada volta ao D3DKMT");
        assert_eq!(second.source, GpuSource::D3dkmt);
        assert!(chain.sample().is_err());
        assert!(chain.sample().is_err());
        assert_eq!(primary_calls.load(Ordering::SeqCst), 4);
        assert_eq!(
            fallback_inits.load(Ordering::SeqCst),
            0,
            "sucesso no meio zera a sequência de falhas"
        );

        let fifth = chain.sample().expect("duas falhas seguidas ativam NVML");
        assert_eq!(fifth.temp_c, 44.0);
        assert_eq!(fifth.source, GpuSource::Nvml);
        assert_eq!(primary_calls.load(Ordering::SeqCst), 5);
        assert_eq!(fallback_inits.load(Ordering::SeqCst), 1);
        assert_eq!(fallback_samples.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn gpu_chain_records_fallback_init_failure_once_and_stays_unavailable() {
        let primary_calls = Arc::new(AtomicUsize::new(0));
        let fallback_inits = Arc::new(AtomicUsize::new(0));
        let inits_for_factory = fallback_inits.clone();
        let mut chain = GpuChain::with_factory(
            Box::new(FailingPrimary {
                calls: primary_calls.clone(),
            }),
            Box::new(move || {
                inits_for_factory.fetch_add(1, Ordering::SeqCst);
                Err(SensorError::Driver("nvml.dll ausente".to_string()))
            }),
        );

        assert!(chain.sample().is_err());
        assert!(chain.sample().is_err());
        assert_eq!(
            chain.sample(),
            Err(SensorError::Unavailable),
            "falha ao carregar NVML não pode inventar leitura"
        );
        assert_eq!(fallback_inits.load(Ordering::SeqCst), 1);
        assert_eq!(
            chain.fallback_init_error(),
            Some(&SensorError::Driver("nvml.dll ausente".to_string()))
        );

        assert_eq!(chain.sample(), Err(SensorError::Unavailable));
        assert_eq!(fallback_inits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn gpu_chain_treats_implausible_primary_reading_as_failure() {
        let primary_calls = Arc::new(AtomicUsize::new(0));
        let fallback_inits = Arc::new(AtomicUsize::new(0));
        let fallback_samples = Arc::new(AtomicUsize::new(0));
        let mut chain = GpuChain::with_factory(
            Box::new(FixedProvider {
                reading: reading(0.0, Some("NVIDIA GeForce RTX 5070"), GpuSource::D3dkmt),
                calls: primary_calls.clone(),
            }),
            nvml_factory(fallback_inits.clone(), fallback_samples.clone()),
        );

        assert!(chain.sample().is_err());
        assert!(chain.sample().is_err());
        let sample = chain.sample().expect("NVML assume após falhas");
        assert_eq!(sample.source, GpuSource::Nvml);
        assert_eq!(sample.temp_c, 44.0);
        assert_eq!(fallback_inits.load(Ordering::SeqCst), 1);
    }

    #[test]
    #[ignore = "requer GPU real; rodar com --ignored --nocapture"]
    fn gpu_live_probe() {
        println!(
            "gpu_live_probe adapters: {:?} nvidia_present={}",
            gpu_d3dkmt::adapter_names(),
            gpu_d3dkmt::nvidia_adapter_present()
        );
        let mut chain = GpuChain::new();
        match chain.sample() {
            Ok(reading) => println!(
                "gpu_live_probe chain: temp_c={:.1} source={} adapter={:?}",
                reading.temp_c, reading.source, reading.adapter_name
            ),
            Err(error) => println!("gpu_live_probe chain: erro {error:?}"),
        }
        println!(
            "gpu_live_probe chain: fallback_init_error={:?}",
            chain.fallback_init_error()
        );

        let mut d3dkmt = D3dkmtGpu::new();
        match d3dkmt.sample() {
            Ok(reading) => println!(
                "gpu_live_probe d3dkmt: temp_c={:.1} adapter={:?}",
                reading.temp_c, reading.adapter_name
            ),
            Err(error) => println!("gpu_live_probe d3dkmt: erro {error:?}"),
        }

        match NvmlGpu::new() {
            Ok(mut nvml) => match nvml.sample() {
                Ok(reading) => println!(
                    "gpu_live_probe nvml: temp_c={:.1} adapter={:?}",
                    reading.temp_c, reading.adapter_name
                ),
                Err(error) => println!("gpu_live_probe nvml: erro {error:?}"),
            },
            Err(error) => println!("gpu_live_probe nvml: init erro {error:?}"),
        }
    }
}
