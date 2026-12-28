//! Reserva de temperatura para GPU NVIDIA via NVML (`nvml-wrapper` 0.13.0).
//!
//! A DLL é carregada dinamicamente e só é inicializada por [`super::GpuChain`]
//! depois de duas falhas seguidas do D3DKMT em máquina com adaptador NVIDIA.
//! Falta de DLL, driver ausente ou qualquer erro da NVML viram `SensorError`
//! sem pânico.

#[cfg(not(windows))]
use super::{GpuProvider, GpuReading, SensorError};

#[cfg(windows)]
mod imp {
    use nvml_wrapper::Nvml;
    use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
    use nvml_wrapper::error::NvmlError;

    use crate::sensors::{GpuProvider, GpuReading, GpuSource, SensorError, is_plausible_gpu_temp};

    /// Provedor NVML para o dispositivo NVIDIA de índice 0.
    pub struct NvmlGpu {
        // `Option` permite consumir em `shutdown()` no `Drop`.
        nvml: Option<Nvml>,
        adapter_name: Option<String>,
    }

    impl NvmlGpu {
        pub fn new() -> Result<Self, SensorError> {
            let nvml = Nvml::init().map_err(map_init_error)?;
            let device = nvml.device_by_index(0).map_err(map_device_error)?;
            let adapter_name = device.name().ok();
            Ok(Self {
                nvml: Some(nvml),
                adapter_name,
            })
        }
    }

    impl GpuProvider for NvmlGpu {
        fn sample(&mut self) -> Result<GpuReading, SensorError> {
            let nvml = self.nvml.as_ref().ok_or(SensorError::Unavailable)?;
            let device = nvml.device_by_index(0).map_err(map_device_error)?;
            let temp_c = device
                .temperature(TemperatureSensor::Gpu)
                .map_err(map_device_error)? as f32;
            if !is_plausible_gpu_temp(temp_c) {
                return Err(SensorError::Unavailable);
            }
            Ok(GpuReading {
                temp_c,
                adapter_name: self.adapter_name.clone(),
                source: GpuSource::Nvml,
            })
        }
    }

    impl Drop for NvmlGpu {
        fn drop(&mut self) {
            if let Some(nvml) = self.nvml.take() {
                // O `Drop` interno da NVML ignora erros; chamamos `shutdown`
                // explicitamente para descarregar a DLL e liberar o contexto.
                let _ = nvml.shutdown();
            }
        }
    }

    fn map_init_error(error: NvmlError) -> SensorError {
        match error {
            NvmlError::NotSupported | NvmlError::NotFound => SensorError::NotSupported,
            other => SensorError::Driver(format!("NVML indisponível: {other}")),
        }
    }

    fn map_device_error(error: NvmlError) -> SensorError {
        match error {
            NvmlError::NotSupported | NvmlError::NotFound | NvmlError::NoData => {
                SensorError::Unavailable
            }
            NvmlError::GpuLost => {
                SensorError::Driver("GPU NVIDIA indisponível (GPU perdida)".to_string())
            }
            other => SensorError::Driver(format!("falha na leitura NVML: {other}")),
        }
    }
}

#[cfg(windows)]
pub use imp::NvmlGpu;

/// Stub para alvos não Windows: mantém a API e nunca inventa leitura.
#[cfg(not(windows))]
#[derive(Debug)]
pub struct NvmlGpu {
    _private: (),
}

#[cfg(not(windows))]
impl NvmlGpu {
    pub fn new() -> Result<Self, SensorError> {
        Err(SensorError::NotSupported)
    }
}

#[cfg(not(windows))]
impl GpuProvider for NvmlGpu {
    fn sample(&mut self) -> Result<GpuReading, SensorError> {
        Err(SensorError::NotSupported)
    }
}
