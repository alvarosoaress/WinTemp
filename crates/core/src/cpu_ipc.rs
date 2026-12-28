//! Protocolo de memória compartilhada entre o auxiliar de CPU e o app.
//!
//! O auxiliar publica uma estrutura de 32 bytes (`CpuTempShared`) em
//! `Global\MonitorDeBarraCpuTemp_v1` usando um seqlock. Este módulo contém
//! apenas a codificação, a publicação e a decodificação sobre bytes; a
//! criação da seção do Windows fica no auxiliar.

use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering, fence};

/// Nome da seção compartilhada criada pelo serviço auxiliar.
pub const SHARED_NAME: &str = "Global\\MonitorDeBarraCpuTemp_v1";
/// Magia da estrutura compartilhada (`b"PCBM"` em memória little-endian).
pub const CPU_SHARED_MAGIC: u32 = 0x4D42_4350;
/// Versão atual do layout compartilhado.
pub const CPU_SHARED_VERSION: u32 = 1;

/// Tamanho em bytes da estrutura compartilhada.
pub const SHARED_BYTES: usize = 32;
/// Idade máxima aceita por `decode_shared`, em milissegundos.
pub const DEFAULT_MAX_AGE_MS: i64 = 15_000;

const OFF_MAGIC: usize = 0;
const OFF_VERSION: usize = 4;
const OFF_SEQ: usize = 8;
const OFF_STATUS: usize = 12;
const OFF_TEMP_X10: usize = 16;
const OFF_RESERVED: usize = 20;
const OFF_UPDATED_LO: usize = 24;
const OFF_UPDATED_HI: usize = 28;

const STATUS_OK: u32 = 0;
const STATUS_DRIVER_MISSING: u32 = 1;
const STATUS_UNSUPPORTED_CPU: u32 = 2;
const STATUS_READ_ERROR: u32 = 3;

/// Estrutura publicada na memória compartilhada. Ocupa 32 bytes e tem
/// alinhamento 8.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTempShared {
    pub magic: u32,
    pub version: u32,
    pub seq: u32,
    pub status: u32,
    pub temp_c_x10: i32,
    pub reserved: u32,
    pub updated_unix_ms: i64,
}

const _: () = assert!(std::mem::size_of::<CpuTempShared>() == SHARED_BYTES);
const _: () = assert!(std::mem::align_of::<CpuTempShared>() == 8);

/// Estado publicado pelo auxiliar de CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuStatus {
    Ok,
    DriverMissing,
    UnsupportedCpu,
    ReadError,
}

/// Leitura de temperatura da CPU obtida da memória compartilhada.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpuReading {
    pub temp_c: f32,
    pub at_unix_ms: i64,
}

/// Falhas de leitura ou validação da memória compartilhada da CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuIpcError {
    NotCreated,
    BadMagic,
    BadVersion,
    DriverMissing,
    UnsupportedCpu,
    ReadError,
    Stale,
    Torn,
}

impl fmt::Display for CpuIpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotCreated => f.write_str("memória compartilhada da CPU não criada"),
            Self::BadMagic => f.write_str("magia inválida na memória compartilhada da CPU"),
            Self::BadVersion => f.write_str("versão inválida na memória compartilhada da CPU"),
            Self::DriverMissing => f.write_str("driver PawnIO ausente"),
            Self::UnsupportedCpu => f.write_str("CPU não suportada pelo auxiliar"),
            Self::ReadError => f.write_str("auxiliar não conseguiu ler a temperatura da CPU"),
            Self::Stale => f.write_str("leitura da CPU desatualizada"),
            Self::Torn => f.write_str("leitura da CPU rasgada"),
        }
    }
}

impl std::error::Error for CpuIpcError {}

/// Codifica um `CpuStatus` no valor publicado na estrutura.
pub fn encode_status(status: CpuStatus) -> u32 {
    match status {
        CpuStatus::Ok => STATUS_OK,
        CpuStatus::DriverMissing => STATUS_DRIVER_MISSING,
        CpuStatus::UnsupportedCpu => STATUS_UNSUPPORTED_CPU,
        CpuStatus::ReadError => STATUS_READ_ERROR,
    }
}

/// Decodifica o valor de status publicado; valores desconhecidos viram `None`.
pub fn decode_status(value: u32) -> Option<CpuStatus> {
    match value {
        STATUS_OK => Some(CpuStatus::Ok),
        STATUS_DRIVER_MISSING => Some(CpuStatus::DriverMissing),
        STATUS_UNSUPPORTED_CPU => Some(CpuStatus::UnsupportedCpu),
        STATUS_READ_ERROR => Some(CpuStatus::ReadError),
        _ => None,
    }
}

#[repr(align(8))]
struct AlignedShared([u8; SHARED_BYTES]);

/// Publica uma leitura de temperatura em décimos de grau Celsius.
///
/// Se `bytes` tiver menos de 32 bytes, nada é escrito. O buffer deve começar
/// em endereço alinhado a 4 bytes para que a publicação concorrente use
/// operações atômicas; buffers desalinhados usam uma cópia alinhada local.
pub fn publish_reading(bytes: &mut [u8], temp_c_x10: i32, now_unix_ms: i64) {
    publish(bytes, STATUS_OK, temp_c_x10, now_unix_ms);
}

/// Publica um status sem leitura válida.
///
/// Se `bytes` tiver menos de 32 bytes, nada é escrito.
pub fn publish_status(bytes: &mut [u8], status: CpuStatus, now_unix_ms: i64) {
    publish(bytes, encode_status(status), 0, now_unix_ms);
}

fn publish(bytes: &mut [u8], status: u32, temp_c_x10: i32, now_unix_ms: i64) {
    if bytes.len() < SHARED_BYTES {
        return;
    }
    let bytes = &mut bytes[..SHARED_BYTES];
    if (bytes.as_ptr() as usize).is_multiple_of(std::mem::align_of::<u32>()) {
        // SAFETY: o buffer tem 32 bytes e começa alinhado a 4; todos os
        // campos ficam em offsets múltiplos de 4.
        unsafe {
            publish_aligned(bytes.as_mut_ptr(), status, temp_c_x10, now_unix_ms);
        }
    } else {
        let mut tmp = AlignedShared([0u8; SHARED_BYTES]);
        tmp.0.copy_from_slice(bytes);
        // SAFETY: `AlignedShared` garante alinhamento de 8.
        unsafe {
            publish_aligned(tmp.0.as_mut_ptr(), status, temp_c_x10, now_unix_ms);
        }
        bytes.copy_from_slice(&tmp.0);
    }
}

/// # Safety
///
/// `ptr` precisa apontar para 32 bytes graváveis alinhados a 4.
unsafe fn publish_aligned(ptr: *mut u8, status: u32, temp_c_x10: i32, now_unix_ms: i64) {
    // Seqlock: seq ímpar + barreira, campos, e Release na seq par final.
    let seq = unsafe { atomic_at(ptr, OFF_SEQ) };
    let current = seq.load(Ordering::Relaxed);
    let odd = current.wrapping_add(1) | 1;
    seq.store(odd, Ordering::Relaxed);
    fence(Ordering::Release);

    let updated = now_unix_ms as u64;
    unsafe {
        atomic_at(ptr, OFF_MAGIC).store(CPU_SHARED_MAGIC, Ordering::Relaxed);
        atomic_at(ptr, OFF_VERSION).store(CPU_SHARED_VERSION, Ordering::Relaxed);
        atomic_at(ptr, OFF_STATUS).store(status, Ordering::Relaxed);
        atomic_at(ptr, OFF_TEMP_X10).store(temp_c_x10 as u32, Ordering::Relaxed);
        atomic_at(ptr, OFF_RESERVED).store(0, Ordering::Relaxed);
        atomic_at(ptr, OFF_UPDATED_LO).store(updated as u32, Ordering::Relaxed);
        atomic_at(ptr, OFF_UPDATED_HI).store((updated >> 32) as u32, Ordering::Relaxed);
    }
    seq.store(odd.wrapping_add(1), Ordering::Release);
}

/// # Safety
///
/// `ptr` precisa apontar para 32 bytes legíveis alinhados a 4 e o offset
/// precisa ser múltiplo de 4 dentro desses 32 bytes.
unsafe fn atomic_at<'a>(ptr: *mut u8, offset: usize) -> &'a AtomicU32 {
    debug_assert!(offset.is_multiple_of(4) && offset + 4 <= SHARED_BYTES);
    unsafe { AtomicU32::from_ptr(ptr.add(offset).cast()) }
}

/// Lê e valida a estrutura compartilhada.
///
/// O buffer precisa ter pelo menos 32 bytes. O seqlock é tentado até 3 vezes;
/// se a sequência continuar ímpar ou mudar entre as leituras, devolve
/// `CpuIpcError::Torn`.
pub fn decode_shared(
    bytes: &[u8],
    now_unix_ms: i64,
    max_age_ms: i64,
) -> Result<CpuReading, CpuIpcError> {
    if bytes.len() < SHARED_BYTES {
        return Err(CpuIpcError::NotCreated);
    }
    let bytes = &bytes[..SHARED_BYTES];
    let fields = if (bytes.as_ptr() as usize).is_multiple_of(std::mem::align_of::<u32>()) {
        // SAFETY: o buffer tem 32 bytes e começa alinhado a 4.
        unsafe { read_stable(bytes.as_ptr()) }
    } else {
        let mut tmp = AlignedShared([0u8; SHARED_BYTES]);
        tmp.0.copy_from_slice(bytes);
        // SAFETY: `AlignedShared` garante alinhamento de 8.
        unsafe { read_stable(tmp.0.as_ptr()) }
    }?;
    validate_fields(fields, now_unix_ms, max_age_ms)
}

#[derive(Clone, Copy)]
struct RawFields {
    magic: u32,
    version: u32,
    status: u32,
    temp_c_x10: i32,
    updated_unix_ms: i64,
}

/// # Safety
///
/// `ptr` precisa apontar para 32 bytes legíveis alinhados a 4.
unsafe fn read_stable(ptr: *const u8) -> Result<RawFields, CpuIpcError> {
    let ptr = ptr.cast_mut();
    for _ in 0..3 {
        let seq = unsafe { atomic_at(ptr, OFF_SEQ) };
        let first = seq.load(Ordering::Acquire);
        if first & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }

        let magic = unsafe { atomic_at(ptr, OFF_MAGIC) }.load(Ordering::Relaxed);
        let version = unsafe { atomic_at(ptr, OFF_VERSION) }.load(Ordering::Relaxed);
        let status = unsafe { atomic_at(ptr, OFF_STATUS) }.load(Ordering::Relaxed);
        let temp_c_x10 = unsafe { atomic_at(ptr, OFF_TEMP_X10) }.load(Ordering::Relaxed) as i32;
        let updated_lo = unsafe { atomic_at(ptr, OFF_UPDATED_LO) }.load(Ordering::Relaxed);
        let updated_hi = unsafe { atomic_at(ptr, OFF_UPDATED_HI) }.load(Ordering::Relaxed);
        fence(Ordering::Acquire);
        let second = seq.load(Ordering::Relaxed);

        if first != second {
            std::hint::spin_loop();
            continue;
        }
        let updated_unix_ms = ((updated_hi as u64) << 32 | updated_lo as u64) as i64;
        return Ok(RawFields {
            magic,
            version,
            status,
            temp_c_x10,
            updated_unix_ms,
        });
    }
    Err(CpuIpcError::Torn)
}

fn validate_fields(
    fields: RawFields,
    now_unix_ms: i64,
    max_age_ms: i64,
) -> Result<CpuReading, CpuIpcError> {
    if fields.magic != CPU_SHARED_MAGIC {
        return Err(CpuIpcError::BadMagic);
    }
    if fields.version != CPU_SHARED_VERSION {
        return Err(CpuIpcError::BadVersion);
    }
    if now_unix_ms.saturating_sub(fields.updated_unix_ms) > max_age_ms {
        return Err(CpuIpcError::Stale);
    }
    match decode_status(fields.status) {
        Some(CpuStatus::Ok) => {
            let temp_c = fields.temp_c_x10 as f32 / 10.0;
            if !(1.0..=125.0).contains(&temp_c) {
                return Err(CpuIpcError::ReadError);
            }
            Ok(CpuReading {
                temp_c,
                at_unix_ms: fields.updated_unix_ms,
            })
        }
        Some(CpuStatus::DriverMissing) => Err(CpuIpcError::DriverMissing),
        Some(CpuStatus::UnsupportedCpu) => Err(CpuIpcError::UnsupportedCpu),
        Some(CpuStatus::ReadError) | None => Err(CpuIpcError::ReadError),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::UnsafeCell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    #[repr(align(8))]
    struct SharedBuf([u8; SHARED_BYTES]);

    impl SharedBuf {
        fn new() -> Self {
            Self([0u8; SHARED_BYTES])
        }

        fn as_slice(&self) -> &[u8] {
            &self.0
        }

        fn as_mut_slice(&mut self) -> &mut [u8] {
            &mut self.0
        }
    }

    fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn read_u32(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("4 bytes"))
    }

    #[test]
    fn cpu_ipc_shared_layout_is_32_bytes_aligned_to_8() {
        assert_eq!(std::mem::size_of::<CpuTempShared>(), 32);
        assert_eq!(std::mem::align_of::<CpuTempShared>(), 8);
        assert_eq!(std::mem::offset_of!(CpuTempShared, magic), 0);
        assert_eq!(std::mem::offset_of!(CpuTempShared, version), 4);
        assert_eq!(std::mem::offset_of!(CpuTempShared, seq), 8);
        assert_eq!(std::mem::offset_of!(CpuTempShared, status), 12);
        assert_eq!(std::mem::offset_of!(CpuTempShared, temp_c_x10), 16);
        assert_eq!(std::mem::offset_of!(CpuTempShared, reserved), 20);
        assert_eq!(std::mem::offset_of!(CpuTempShared, updated_unix_ms), 24);
        assert_eq!(SHARED_NAME, "Global\\MonitorDeBarraCpuTemp_v1");
        assert_eq!(CPU_SHARED_MAGIC, 0x4D42_4350);
        assert_eq!(CPU_SHARED_VERSION, 1);
    }

    #[test]
    fn cpu_ipc_publish_reading_roundtrip_returns_25_celsius() {
        let mut buf = SharedBuf::new();
        publish_reading(buf.as_mut_slice(), 250, 1_000_000);

        let reading =
            decode_shared(buf.as_slice(), 1_001_000, DEFAULT_MAX_AGE_MS).expect("leitura válida");
        assert_eq!(reading.temp_c, 25.0);
        assert_eq!(reading.at_unix_ms, 1_000_000);
        assert_eq!(read_u32(buf.as_slice(), OFF_MAGIC), CPU_SHARED_MAGIC);
        assert_eq!(read_u32(buf.as_slice(), OFF_VERSION), CPU_SHARED_VERSION);
        assert_eq!(read_u32(buf.as_slice(), OFF_SEQ) & 1, 0, "seq final é par");
        assert_eq!(read_u32(buf.as_slice(), OFF_TEMP_X10), 250);
    }

    #[test]
    fn cpu_ipc_encode_decode_status_roundtrip() {
        for status in [
            CpuStatus::Ok,
            CpuStatus::DriverMissing,
            CpuStatus::UnsupportedCpu,
            CpuStatus::ReadError,
        ] {
            let encoded = encode_status(status);
            assert_eq!(decode_status(encoded), Some(status));
        }
        assert_eq!(decode_status(4), None);
        assert_eq!(decode_status(u32::MAX), None);
    }

    #[test]
    fn cpu_ipc_rejects_bad_magic() {
        let mut buf = SharedBuf::new();
        publish_reading(buf.as_mut_slice(), 250, 1_000_000);
        write_u32(buf.as_mut_slice(), OFF_MAGIC, 0xDEAD_BEEF);

        assert_eq!(
            decode_shared(buf.as_slice(), 1_000_000, DEFAULT_MAX_AGE_MS),
            Err(CpuIpcError::BadMagic)
        );
    }

    #[test]
    fn cpu_ipc_rejects_bad_version() {
        let mut buf = SharedBuf::new();
        publish_reading(buf.as_mut_slice(), 250, 1_000_000);
        write_u32(buf.as_mut_slice(), OFF_VERSION, CPU_SHARED_VERSION + 1);

        assert_eq!(
            decode_shared(buf.as_slice(), 1_000_000, DEFAULT_MAX_AGE_MS),
            Err(CpuIpcError::BadVersion)
        );
    }

    #[test]
    fn cpu_ipc_publish_status_reports_errors() {
        let cases = [
            (CpuStatus::DriverMissing, CpuIpcError::DriverMissing),
            (CpuStatus::UnsupportedCpu, CpuIpcError::UnsupportedCpu),
            (CpuStatus::ReadError, CpuIpcError::ReadError),
        ];

        for (status, expected) in cases {
            let mut buf = SharedBuf::new();
            publish_reading(buf.as_mut_slice(), 250, 900_000);
            publish_status(buf.as_mut_slice(), status, 1_000_000);

            assert_eq!(
                decode_shared(buf.as_slice(), 1_000_000, DEFAULT_MAX_AGE_MS),
                Err(expected),
                "status {status:?}"
            );
            assert_eq!(
                read_u32(buf.as_slice(), OFF_TEMP_X10),
                0,
                "status sem leitura zera a temperatura"
            );
            assert_eq!(read_u32(buf.as_slice(), OFF_SEQ) & 1, 0);
        }
    }

    #[test]
    fn cpu_ipc_rejects_stale_reading_after_15000_ms() {
        let mut buf = SharedBuf::new();
        publish_reading(buf.as_mut_slice(), 250, 100_000);

        assert!(
            decode_shared(buf.as_slice(), 115_000, DEFAULT_MAX_AGE_MS).is_ok(),
            "idade exatamente igual ao limite ainda é aceita"
        );
        assert_eq!(
            decode_shared(buf.as_slice(), 115_001, DEFAULT_MAX_AGE_MS),
            Err(CpuIpcError::Stale)
        );
        assert_eq!(
            decode_shared(buf.as_slice(), 106_000, 5_000),
            Err(CpuIpcError::Stale),
            "limite customizado"
        );
    }

    #[test]
    fn cpu_ipc_rejects_odd_sequence_as_torn() {
        let mut buf = SharedBuf::new();
        publish_reading(buf.as_mut_slice(), 250, 1_000_000);
        let seq = read_u32(buf.as_slice(), OFF_SEQ);
        write_u32(buf.as_mut_slice(), OFF_SEQ, seq | 1);

        assert_eq!(
            decode_shared(buf.as_slice(), 1_000_000, DEFAULT_MAX_AGE_MS),
            Err(CpuIpcError::Torn)
        );
    }

    #[test]
    fn cpu_ipc_short_buffer_is_not_created() {
        let short = [0u8; 31];
        assert_eq!(
            decode_shared(&short, 1_000_000, DEFAULT_MAX_AGE_MS),
            Err(CpuIpcError::NotCreated)
        );
        let zeroed = [0u8; 32];
        assert_eq!(
            decode_shared(&zeroed, 1_000_000, DEFAULT_MAX_AGE_MS),
            Err(CpuIpcError::BadMagic)
        );
    }

    #[test]
    fn cpu_ipc_unknown_status_maps_to_read_error() {
        let mut buf = SharedBuf::new();
        publish_reading(buf.as_mut_slice(), 250, 1_000_000);
        write_u32(buf.as_mut_slice(), OFF_STATUS, 99);

        assert_eq!(
            decode_shared(buf.as_slice(), 1_000_000, DEFAULT_MAX_AGE_MS),
            Err(CpuIpcError::ReadError)
        );
    }

    #[test]
    fn cpu_ipc_rejects_implausible_ok_temperature() {
        for raw in [0, 9, -10, 1251, i32::MAX, i32::MIN] {
            let mut buf = SharedBuf::new();
            publish_reading(buf.as_mut_slice(), raw, 1_000_000);
            assert_eq!(
                decode_shared(buf.as_slice(), 1_000_000, DEFAULT_MAX_AGE_MS),
                Err(CpuIpcError::ReadError),
                "temp_c_x10 {raw}"
            );
        }

        let mut low = SharedBuf::new();
        publish_reading(low.as_mut_slice(), 10, 1_000_000);
        assert_eq!(
            decode_shared(low.as_slice(), 1_000_000, DEFAULT_MAX_AGE_MS)
                .expect("1,0 °C é plausível")
                .temp_c,
            1.0
        );

        let mut high = SharedBuf::new();
        publish_reading(high.as_mut_slice(), 1250, 1_000_000);
        assert_eq!(
            decode_shared(high.as_slice(), 1_000_000, DEFAULT_MAX_AGE_MS)
                .expect("125,0 °C é plausível")
                .temp_c,
            125.0
        );
    }

    #[test]
    fn cpu_ipc_short_publish_is_noop() {
        let mut short = [0u8; 16];
        publish_reading(&mut short, 250, 1_000_000);
        publish_status(&mut short, CpuStatus::ReadError, 1_000_000);
        assert_eq!(short, [0u8; 16]);
    }

    #[test]
    fn cpu_ipc_seqlock_concurrent_writer_never_tears() {
        #[repr(align(8))]
        struct Shared(UnsafeCell<[u8; SHARED_BYTES]>);
        unsafe impl Sync for Shared {}

        let shared = Arc::new(Shared(UnsafeCell::new([0u8; SHARED_BYTES])));
        unsafe {
            publish_reading(&mut *shared.0.get(), 250, 1_000);
        }

        let done = Arc::new(AtomicBool::new(false));
        let start = Arc::new(AtomicBool::new(false));
        let writer_shared = Arc::clone(&shared);
        let writer_done = Arc::clone(&done);
        let writer_start = Arc::clone(&start);
        let writer = std::thread::spawn(move || {
            while !writer_start.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            let ptr = writer_shared.0.get();
            for i in 0..1000u32 {
                let (temp, at) = if i % 2 == 0 {
                    (250, 1_000)
                } else {
                    (905, 2_000)
                };
                unsafe {
                    publish_reading(&mut *ptr, temp, at);
                }
                if i % 8 == 0 {
                    std::thread::yield_now();
                }
            }
            writer_done.store(true, Ordering::Release);
        });

        start.store(true, Ordering::Release);
        let mut reads_ok = 0usize;
        let mut reads_torn = 0usize;
        loop {
            match unsafe { decode_shared(&*shared.0.get(), 3_000, DEFAULT_MAX_AGE_MS) } {
                Ok(reading) => {
                    let coherent = ((reading.temp_c - 25.0).abs() < 1e-4
                        && reading.at_unix_ms == 1_000)
                        || ((reading.temp_c - 90.5).abs() < 1e-4 && reading.at_unix_ms == 2_000);
                    assert!(coherent, "leitura rasgada: {reading:?}");
                    reads_ok += 1;
                }
                Err(CpuIpcError::Torn) => reads_torn += 1,
                Err(other) => panic!("erro inesperado durante o teste: {other:?}"),
            }
            if done.load(Ordering::Acquire) && reads_ok + reads_torn > 0 {
                break;
            }
        }
        writer.join().expect("thread escritora");

        let last = unsafe { decode_shared(&*shared.0.get(), 3_000, DEFAULT_MAX_AGE_MS) }
            .expect("última leitura válida");
        assert_eq!(last.temp_c, 90.5);
        assert_eq!(last.at_unix_ms, 2_000);
        assert!(
            reads_ok > 0,
            "o leitor deveria ter lido algo durante a escrita"
        );
        let _ = reads_torn;
    }
}
