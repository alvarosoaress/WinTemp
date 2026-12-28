//! Cliente somente leitura da memória compartilhada publicada pelo auxiliar
//! de CPU (`Global\MonitorDeBarraCpuTemp_v1`).
//!
//! O `CpuClient` mantém o handle da seção aberto com `FILE_MAP_READ`; cada
//! `read` mapeia uma view, copia os 32 bytes, desmapeia e valida com o
//! seqlock de [`crate::cpu_ipc::decode_shared`].

use crate::cpu_ipc::{CpuIpcError, CpuReading, SHARED_NAME};

use super::service::CpuSource;

/// Cliente de leitura da temperatura da CPU publicada pelo auxiliar.
pub struct CpuClient {
    inner: imp::Mapping,
}

// O HANDLE de mapeamento é um objeto de kernel: pode ser usado e fechado em
// outra thread. O cliente não implementa `Sync`; cada thread lê por vez.
unsafe impl Send for CpuClient {}

impl CpuClient {
    /// Abre a seção de produção `Global\MonitorDeBarraCpuTemp_v1` somente
    /// para leitura. Seção ausente vira [`CpuIpcError::NotCreated`].
    pub fn open() -> Result<Self, CpuIpcError> {
        Self::open_named(SHARED_NAME)
    }

    /// Abre uma seção com nome explícito. Usado pelos testes com `Local\`.
    pub fn open_named(name: &str) -> Result<Self, CpuIpcError> {
        imp::open(name).map(|inner| Self { inner })
    }

    /// Mapeia a seção, copia os 32 bytes, desmapeia e decodifica.
    pub fn read(&self, now_unix_ms: i64) -> Result<CpuReading, CpuIpcError> {
        imp::read(&self.inner, now_unix_ms)
    }
}

impl CpuSource for CpuClient {
    fn read(&self, now_unix_ms: i64) -> Result<CpuReading, CpuIpcError> {
        CpuClient::read(self, now_unix_ms)
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Memory::{
        FILE_MAP_READ, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
    };
    use windows::core::PCWSTR;

    use crate::cpu_ipc::{
        CpuIpcError, CpuReading, DEFAULT_MAX_AGE_MS, SHARED_BYTES, decode_shared,
    };

    /// Handle de mapeamento da seção. Fecha no `Drop`.
    pub(super) struct Mapping(HANDLE);

    impl Drop for Mapping {
        fn drop(&mut self) {
            // SAFETY: o handle veio de `OpenFileMappingW` e só é fechado aqui.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    #[repr(align(8))]
    struct AlignedShared([u8; SHARED_BYTES]);

    pub(super) fn open(name: &str) -> Result<Mapping, CpuIpcError> {
        let wide: Vec<u16> = OsStr::new(name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` é uma string UTF-16 terminada em NUL e vive até o fim
        // da chamada; a seção só é aberta para leitura e sem herança.
        let mapping = unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(wide.as_ptr())) }
            .map_err(|_| CpuIpcError::NotCreated)?;
        Ok(Mapping(mapping))
    }

    pub(super) fn read(mapping: &Mapping, now_unix_ms: i64) -> Result<CpuReading, CpuIpcError> {
        // SAFETY: `mapping.0` é um handle válido de seção aberto para leitura;
        // a view cobre exatamente SHARED_BYTES.
        let view = unsafe { MapViewOfFile(mapping.0, FILE_MAP_READ, 0, 0, SHARED_BYTES) };
        if view.Value.is_null() {
            return Err(CpuIpcError::ReadError);
        }
        let mut buffer = AlignedShared([0u8; SHARED_BYTES]);
        // SAFETY: a view cobre SHARED_BYTES enquanto está mapeada; a cópia
        // acontece antes de desmapear e o buffer local é alinhado.
        unsafe {
            std::ptr::copy_nonoverlapping(
                view.Value.cast::<u8>(),
                buffer.0.as_mut_ptr(),
                SHARED_BYTES,
            );
            let _ = UnmapViewOfFile(view);
        }
        decode_shared(&buffer.0, now_unix_ms, DEFAULT_MAX_AGE_MS)
    }
}

#[cfg(not(windows))]
mod imp {
    use crate::cpu_ipc::{CpuIpcError, CpuReading};

    pub(super) struct Mapping;

    pub(super) fn open(_name: &str) -> Result<Mapping, CpuIpcError> {
        Err(CpuIpcError::NotCreated)
    }

    pub(super) fn read(_mapping: &Mapping, _now_unix_ms: i64) -> Result<CpuReading, CpuIpcError> {
        Err(CpuIpcError::NotCreated)
    }
}
