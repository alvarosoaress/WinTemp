//! Leitura da temperatura da GPU pela API gráfica do kernel (D3DKMT).
//!
//! Enumera os adaptadores com `D3DKMTEnumAdapters2`, consulta
//! `KMTQAITYPE_ADAPTERPERFDATA` em cada um e lê `Temperature` em décimos de
//! grau Celsius. Não exige trabalho recente da GPU, não usa rede nem privilégio
//! de administrador. Adaptadores sem leitura plausível (incluindo o
//! renderizador básico da Microsoft) são descartados; se nenhum sobrar, o
//! resultado é `Unavailable`.

use super::{GpuProvider, GpuReading, SensorError};

/// Provedor D3DKMT. Não guarda handles entre ciclos: cada `sample` enumera,
/// consulta e fecha os adaptadores.
#[derive(Debug, Default)]
pub struct D3dkmtGpu;

impl D3dkmtGpu {
    pub fn new() -> Self {
        Self
    }
}

impl GpuProvider for D3dkmtGpu {
    fn sample(&mut self) -> Result<GpuReading, SensorError> {
        imp::sample_gpu()
    }
}

/// Nomes de registro dos adaptadores vistos pelo D3DKMT, na ordem da
/// enumeração. Usado apenas na detecção da reserva NVML e no probe manual.
pub(crate) fn adapter_names() -> Result<Vec<String>, SensorError> {
    imp::adapter_names()
}

/// Informa se a enumeração D3DKMT encontrou algum adaptador NVIDIA real.
pub(crate) fn nvidia_adapter_present() -> bool {
    adapter_names().is_ok_and(|names| names.iter().any(|name| super::is_nvidia_name(name)))
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;

    use windows::Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTERINFO, D3DKMT_ADAPTERREGISTRYINFO,
        D3DKMT_CLOSEADAPTER, D3DKMT_DRIVER_DESCRIPTION, D3DKMT_ENUMADAPTERS2,
        D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTQueryAdapterInfo,
        KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_ADAPTERREGISTRYINFO,
        KMTQAITYPE_ADAPTERREGISTRYINFO_RENDER, KMTQAITYPE_DRIVER_DESCRIPTION,
        KMTQUERYADAPTERINFOTYPE,
    };
    use windows::Win32::Foundation::{NTSTATUS, STATUS_BUFFER_TOO_SMALL};

    use crate::sensors::{
        GpuReading, GpuSource, SensorError, deci_celsius_to_c, is_basic_render_driver,
        pick_gpu_reading,
    };

    const MAX_ADAPTERS: u32 = 256;
    const INITIAL_CAPACITY: u32 = 16;

    /// Fecha o adaptador mesmo em caminhos de saída antecipada.
    struct AdapterHandle(u32);

    impl Drop for AdapterHandle {
        fn drop(&mut self) {
            let close = D3DKMT_CLOSEADAPTER { hAdapter: self.0 };
            // O resultado do fechamento não altera a leitura e não há o que
            // recuperar aqui; o handle é liberado pelo kernel de qualquer forma.
            let _ = unsafe { D3DKMTCloseAdapter(&close) };
        }
    }

    fn status_code(status: NTSTATUS) -> u32 {
        status.0 as u32
    }

    /// Enumera os handles de adaptador com `D3DKMTEnumAdapters2`.
    fn enum_adapter_handles() -> Result<Vec<u32>, SensorError> {
        let mut query = D3DKMT_ENUMADAPTERS2 {
            NumAdapters: 0,
            pAdapters: ptr::null_mut(),
        };
        let status = unsafe { D3DKMTEnumAdapters2(&mut query) };

        // Primeiro pede a contagem com lista nula. Se o driver recusar essa
        // forma, tenta diretamente com uma capacidade inicial.
        let mut capacity = if status.is_ok() {
            if query.NumAdapters == 0 {
                return Ok(Vec::new());
            }
            query.NumAdapters.clamp(1, MAX_ADAPTERS)
        } else if status == STATUS_BUFFER_TOO_SMALL && query.NumAdapters > 0 {
            query.NumAdapters.clamp(1, MAX_ADAPTERS)
        } else {
            INITIAL_CAPACITY
        };

        for _ in 0..4 {
            let mut adapters = vec![D3DKMT_ADAPTERINFO::default(); capacity as usize];
            let mut list = D3DKMT_ENUMADAPTERS2 {
                NumAdapters: capacity,
                pAdapters: adapters.as_mut_ptr(),
            };
            let status = unsafe { D3DKMTEnumAdapters2(&mut list) };
            if status.is_ok() {
                let count = list.NumAdapters.min(capacity) as usize;
                adapters.truncate(count);
                return Ok(adapters
                    .into_iter()
                    .map(|adapter| adapter.hAdapter)
                    .collect());
            }
            if status == STATUS_BUFFER_TOO_SMALL && list.NumAdapters > capacity {
                let next = list.NumAdapters.min(MAX_ADAPTERS);
                if next <= capacity {
                    break;
                }
                capacity = next;
                continue;
            }
            return Err(SensorError::Driver(format!(
                "D3DKMTEnumAdapters2 falhou (0x{:08X})",
                status_code(status)
            )));
        }

        Err(SensorError::Driver(
            "D3DKMTEnumAdapters2 não convergiu o tamanho da lista".to_string(),
        ))
    }

    fn wide_to_string(chars: &[u16]) -> Option<String> {
        let len = chars
            .iter()
            .position(|&code_unit| code_unit == 0)
            .unwrap_or(chars.len());
        let text = String::from_utf16_lossy(&chars[..len]);
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    fn registry_info_name(info: &D3DKMT_ADAPTERREGISTRYINFO) -> Option<String> {
        wide_to_string(&info.AdapterString)
            .or_else(|| wide_to_string(&info.ChipType))
            .or_else(|| wide_to_string(&info.BiosString))
    }

    fn query_registry_name(handle: u32, query_type: KMTQUERYADAPTERINFOTYPE) -> Option<String> {
        let mut info = D3DKMT_ADAPTERREGISTRYINFO::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: handle,
            Type: query_type,
            pPrivateDriverData: (&mut info as *mut D3DKMT_ADAPTERREGISTRYINFO).cast::<c_void>(),
            PrivateDriverDataSize: size_of::<D3DKMT_ADAPTERREGISTRYINFO>() as u32,
        };
        let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
        status.is_ok().then(|| registry_info_name(&info)).flatten()
    }

    fn query_driver_description_name(handle: u32) -> Option<String> {
        let mut description = D3DKMT_DRIVER_DESCRIPTION::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: handle,
            Type: KMTQAITYPE_DRIVER_DESCRIPTION,
            pPrivateDriverData: (&mut description as *mut D3DKMT_DRIVER_DESCRIPTION)
                .cast::<c_void>(),
            PrivateDriverDataSize: size_of::<D3DKMT_DRIVER_DESCRIPTION>() as u32,
        };
        let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
        if status.is_err() {
            return None;
        }
        wide_to_string(&description.DriverDescription)
    }

    /// Obtém o nome do adaptador. Em drivers atuais,
    /// `KMTQAITYPE_ADAPTERREGISTRYINFO` pode devolver
    /// `STATUS_OBJECT_NAME_NOT_FOUND`; nesse caso tenta a variante de render
    /// (`KMTQAITYPE_ADAPTERREGISTRYINFO_RENDER`), que traz o nome comercial da
    /// GPU, e por fim a descrição do driver.
    fn query_adapter_name(handle: u32) -> Option<String> {
        query_registry_name(handle, KMTQAITYPE_ADAPTERREGISTRYINFO)
            .or_else(|| query_registry_name(handle, KMTQAITYPE_ADAPTERREGISTRYINFO_RENDER))
            .or_else(|| query_driver_description_name(handle))
    }

    fn query_temperature_c(handle: u32) -> Option<f32> {
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: handle,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: (&mut data as *mut D3DKMT_ADAPTER_PERFDATA).cast::<c_void>(),
            PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        };
        let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
        if status.is_err() {
            return None;
        }
        deci_celsius_to_c(data.Temperature)
    }

    pub(super) fn sample_gpu() -> Result<GpuReading, SensorError> {
        let handles = enum_adapter_handles()?;
        let mut readings = Vec::with_capacity(handles.len());
        for raw_handle in handles {
            let _adapter = AdapterHandle(raw_handle);
            let Some(name) = query_adapter_name(raw_handle) else {
                continue;
            };
            if is_basic_render_driver(&name) {
                continue;
            }
            if let Some(temp_c) = query_temperature_c(raw_handle) {
                readings.push(GpuReading {
                    temp_c,
                    adapter_name: Some(name),
                    source: GpuSource::D3dkmt,
                });
            }
        }
        pick_gpu_reading(&readings).ok_or(SensorError::Unavailable)
    }

    pub(super) fn adapter_names() -> Result<Vec<String>, SensorError> {
        let handles = enum_adapter_handles()?;
        let mut names = Vec::with_capacity(handles.len());
        for raw_handle in handles {
            let _adapter = AdapterHandle(raw_handle);
            if let Some(name) = query_adapter_name(raw_handle) {
                names.push(name);
            }
        }
        Ok(names)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::super::{GpuReading, SensorError};

    pub(super) fn sample_gpu() -> Result<GpuReading, SensorError> {
        Err(SensorError::NotSupported)
    }

    pub(super) fn adapter_names() -> Result<Vec<String>, SensorError> {
        Err(SensorError::NotSupported)
    }
}
