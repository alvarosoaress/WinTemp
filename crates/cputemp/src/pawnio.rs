//! Leitura da temperatura da CPU pelo driver PawnIO.
//!
//! O protocolo segue o driver público (`pawnio_um.h` e `PawnIOLib.cpp`):
//! dispositivo `\Device\PawnIO` aberto por `\\?\GLOBALROOT\Device\PawnIO`,
//! `LOAD_BINARY` = `CTL_CODE(41394, 0x821, METHOD_BUFFERED, FILE_ANY_ACCESS)` e
//! `EXECUTE` = `CTL_CODE(41394, 0x841, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
//! A entrada de `EXECUTE` tem 40 bytes: nome ASCII da função em `[0..32]`
//! (terminado em zero) e argumento `u64` little-endian em `[32..40]`; a saída
//! é um `u64`.
//!
//! Fórmulas (fatos públicos, sem código copiado):
//! - AMD Zen, SMN `0x00059800` (`THM_TCON_CUR_TMP`): `Tctl = (registro >> 21)
//!   * 0,125 °C`; se `CUR_TEMP_RANGE_SEL` (bit 19) estiver ligado, subtrai
//!   49 °C. `Tdie = Tctl - desconto do modelo`, com a tabela de `tctl_offset`
//!   do driver `k10temp` do Linux: 1600X/1700X/1800X = 20 °C, 2700X = 10 °C,
//!   Threadripper 19xx/29xx = 27 °C. Fonte: Linux
//!   `drivers/hwmon/k10temp.c` e a especificação pública do registrador.
//! - Intel: `tj_max = (MSR 0x1A2 >> 16) & 0xFF` e
//!   `temp = tj_max - ((MSR 0x1B1 >> 16) & 0x7F)` (Intel SDM, MSRs
//!   `IA32_TEMPERATURE_TARGET` e `IA32_PACKAGE_THERMAL_STATUS`).
//!
//! Valores fora de 1–125 °C são descartados.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_NOT_SUPPORTED,
    ERROR_PATH_NOT_FOUND, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree, WAIT_ABANDONED,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Threading::{
    CreateMutexW, MUTEX_MODIFY_STATE, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_ACCESS_RIGHTS,
    WaitForSingleObject,
};
use windows::core::{Error as WindowsError, PCWSTR};

pub const PAWNIO_DEVICE: &str = r"\\?\GLOBALROOT\Device\PawnIO";
pub const CPU_TEMP_MIN_C: f32 = 1.0;
pub const CPU_TEMP_MAX_C: f32 = 125.0;
pub const AMD_SMN_TEMP_REGISTER: u64 = 0x0005_9800;
pub const INTEL_MSR_TEMPERATURE_TARGET: u64 = 0x1A2;
pub const INTEL_MSR_PACKAGE_THERMAL_STATUS: u64 = 0x1B1;

const DEVICE_TYPE: u32 = 41394;
/// `CTL_CODE(41394, 0x821, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
pub const LOAD_BINARY: u32 = (DEVICE_TYPE << 16) | (0x821 << 2);
/// `CTL_CODE(41394, 0x841, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
pub const EXECUTE: u32 = (DEVICE_TYPE << 16) | (0x841 << 2);

const ACCESS_PCI_MUTEX: &str = r"Global\Access_PCI";
// Mesmo espírito do mutex global de outros monitores (ex.: LHM usa
// WorldSid com FullControl): qualquer monitor interativo pode abrir, esperar
// e liberar. O serviço roda como SYSTEM e cria o mutex com esta DACL.
const ACCESS_PCI_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;IU)(A;;GA;;;WD)";
const MUTEX_WAIT_MS: u32 = 100;
const MUTEX_USE_ACCESS: SYNCHRONIZATION_ACCESS_RIGHTS =
    SYNCHRONIZATION_ACCESS_RIGHTS(MUTEX_MODIFY_STATE.0 | 0x0010_0000);

/// Fabricante da CPU detectado por CPUID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuVendor {
    Amd,
    Intel,
}

impl fmt::Display for CpuVendor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Amd => f.write_str("amd"),
            Self::Intel => f.write_str("intel"),
        }
    }
}

/// Falhas ao abrir o PawnIO, carregar o módulo ou ler a temperatura.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CpuReadError {
    DriverMissing(String),
    AccessDenied(String),
    UnsupportedCpu(String),
    Device(String),
    Module(String),
    Read(String),
}

impl CpuReadError {
    pub fn status(&self) -> monitor_core::cpu_ipc::CpuStatus {
        use monitor_core::cpu_ipc::CpuStatus;
        match self {
            Self::DriverMissing(_) => CpuStatus::DriverMissing,
            Self::UnsupportedCpu(_) => CpuStatus::UnsupportedCpu,
            Self::AccessDenied(_) | Self::Device(_) | Self::Module(_) | Self::Read(_) => {
                CpuStatus::ReadError
            }
        }
    }
}

impl fmt::Display for CpuReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DriverMissing(message)
            | Self::AccessDenied(message)
            | Self::UnsupportedCpu(message)
            | Self::Device(message)
            | Self::Module(message)
            | Self::Read(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for CpuReadError {}

/// Converte o registrador SMN `0x00059800` em Tdie em graus Celsius.
pub fn zen_celsius(register: u32, cpu_name: &str) -> Option<f32> {
    let mut tctl = ((register >> 21) & 0x7FF) as f32 * 0.125;
    if register & (1 << 19) != 0 {
        tctl -= 49.0;
    }
    let tdie = tctl - amd_tctl_offset_c(cpu_name);
    is_plausible_cpu_temp(tdie).then_some(tdie)
}

/// Desconto documentado de Tctl para Tdie, por nome de modelo.
pub fn amd_tctl_offset_c(cpu_name: &str) -> f32 {
    let lower = cpu_name.to_ascii_lowercase();
    if lower.contains("1600x") || lower.contains("1700x") || lower.contains("1800x") {
        20.0
    } else if lower.contains("2700x") {
        10.0
    } else if lower.contains("threadripper 19") || lower.contains("threadripper 29") {
        27.0
    } else {
        0.0
    }
}

/// Converte `MSR_TEMPERATURE_TARGET` e `IA32_PACKAGE_THERMAL_STATUS` em °C.
pub fn intel_celsius(target: u32, status: u32) -> Option<f32> {
    let tj_max = ((target >> 16) & 0xFF) as f32;
    if !is_plausible_cpu_temp(tj_max) {
        return None;
    }
    let reading = ((status >> 16) & 0x7F) as f32;
    let temp = tj_max - reading;
    is_plausible_cpu_temp(temp).then_some(temp)
}

/// Indica se uma temperatura está na faixa plausível de CPU (1–125 °C).
pub fn is_plausible_cpu_temp(temp_c: f32) -> bool {
    temp_c.is_finite() && (CPU_TEMP_MIN_C..=CPU_TEMP_MAX_C).contains(&temp_c)
}

/// Identifica o fabricante pelo identificador de 12 bytes do CPUID.
pub fn vendor_from_id(id: [u8; 12]) -> Option<CpuVendor> {
    match &id {
        b"AuthenticAMD" => Some(CpuVendor::Amd),
        b"GenuineIntel" => Some(CpuVendor::Intel),
        _ => None,
    }
}

/// Converte o brand string de 48 bytes do CPUID em texto limpo.
pub fn parse_brand(raw: &[u8]) -> String {
    let end = raw.iter().position(|&byte| byte == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).trim().to_string()
}

pub(crate) fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Extrai o código Win32 de um erro do `windows` (HRESULT_FROM_WIN32).
pub(crate) fn win32_code(error: &WindowsError) -> u32 {
    let code = error.code().0 as u32;
    if code & 0xFFFF_0000 == 0x8007_0000 {
        code & 0xFFFF
    } else {
        code
    }
}

/// HANDLE fechado no drop.
pub(crate) struct OwnedHandle(pub(crate) HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// `SECURITY_ATTRIBUTES` construído a partir de uma SDDL e liberado no drop.
pub(crate) struct SecurityAttributes {
    attributes: SECURITY_ATTRIBUTES,
    descriptor: PSECURITY_DESCRIPTOR,
}

impl SecurityAttributes {
    pub(crate) fn from_sddl(sddl: &str) -> Result<Self, WindowsError> {
        let wide = to_wide(sddl);
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        Ok(Self {
            attributes,
            descriptor,
        })
    }

    pub(crate) fn as_ptr(&self) -> *const SECURITY_ATTRIBUTES {
        &self.attributes
    }
}

impl Drop for SecurityAttributes {
    fn drop(&mut self) {
        if !self.descriptor.0.is_null() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.descriptor.0)));
            }
        }
    }
}

/// Dispositivo PawnIO aberto.
pub struct PawnIo {
    handle: OwnedHandle,
}

impl PawnIo {
    pub fn open() -> Result<Self, CpuReadError> {
        let wide = to_wide(PAWNIO_DEVICE);
        let result = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        };
        match result {
            Ok(handle) => Ok(Self {
                handle: OwnedHandle(handle),
            }),
            Err(error) => {
                let code = win32_code(&error);
                if code == ERROR_FILE_NOT_FOUND.0 || code == ERROR_PATH_NOT_FOUND.0 {
                    Err(CpuReadError::DriverMissing(format!(
                        "driver PawnIO ausente: dispositivo {PAWNIO_DEVICE} não encontrado; \
                         instale o PawnIO ou execute --once como administrador"
                    )))
                } else if code == ERROR_ACCESS_DENIED.0 {
                    Err(CpuReadError::AccessDenied(format!(
                        "acesso negado ao dispositivo PawnIO (código {code}); \
                         execute --once como administrador"
                    )))
                } else {
                    Err(CpuReadError::Device(format!(
                        "falha ao abrir o dispositivo PawnIO (código {code}): {error}"
                    )))
                }
            }
        }
    }

    pub fn load(&self, module: &[u8]) -> Result<(), CpuReadError> {
        if module.is_empty() {
            return Err(CpuReadError::Module("módulo PawnIO vazio".to_string()));
        }
        let len = u32::try_from(module.len())
            .map_err(|_| CpuReadError::Module("módulo PawnIO grande demais".to_string()))?;
        let mut returned = 0u32;
        let result = unsafe {
            DeviceIoControl(
                self.handle.0,
                LOAD_BINARY,
                Some(module.as_ptr().cast()),
                len,
                None,
                0,
                Some(&mut returned),
                None,
            )
        };
        match result {
            Ok(()) => Ok(()),
            Err(error) => {
                let code = win32_code(&error);
                if code == ERROR_NOT_SUPPORTED.0 {
                    Err(CpuReadError::UnsupportedCpu(format!(
                        "módulo PawnIO recusou esta CPU (código {code})"
                    )))
                } else {
                    Err(CpuReadError::Module(format!(
                        "falha ao carregar módulo PawnIO (código {code}): {error}"
                    )))
                }
            }
        }
    }

    pub fn call(&self, function: &str, arg: u64) -> Result<u64, CpuReadError> {
        let name = function.as_bytes();
        if name.is_empty() || name.len() >= 32 || !name.is_ascii() {
            return Err(CpuReadError::Read(format!(
                "nome de função PawnIO inválido: {function:?}"
            )));
        }
        let mut input = [0u8; 40];
        input[..name.len()].copy_from_slice(name);
        input[32..40].copy_from_slice(&arg.to_le_bytes());
        let mut output = [0u64; 1];
        let mut returned = 0u32;
        let result = unsafe {
            DeviceIoControl(
                self.handle.0,
                EXECUTE,
                Some(input.as_ptr().cast()),
                input.len() as u32,
                Some(output.as_mut_ptr().cast()),
                std::mem::size_of_val(&output) as u32,
                Some(&mut returned),
                None,
            )
        };
        match result {
            Ok(()) if returned as usize == std::mem::size_of::<u64>() => {
                Ok(u64::from_le_bytes(output[0].to_le_bytes()))
            }
            Ok(()) => Err(CpuReadError::Read(format!(
                "PawnIO retornou {returned} bytes em {function}"
            ))),
            Err(error) => Err(CpuReadError::Read(format!(
                "falha em {function} (código {}): {error}",
                win32_code(&error)
            ))),
        }
    }
}

/// Mutex global `Access_PCI`, liberado no drop.
struct PciMutex {
    handle: OwnedHandle,
}

impl PciMutex {
    fn acquire() -> Result<Self, CpuReadError> {
        let wide = to_wide(ACCESS_PCI_MUTEX);
        let opened = unsafe { OpenMutexW(MUTEX_USE_ACCESS, false, PCWSTR(wide.as_ptr())) };
        let handle = match opened {
            Ok(handle) => OwnedHandle(handle),
            Err(error) if win32_code(&error) == ERROR_FILE_NOT_FOUND.0 => {
                let attributes =
                    SecurityAttributes::from_sddl(ACCESS_PCI_SDDL).map_err(|error| {
                        CpuReadError::Device(format!(
                            "SDDL inválida do mutex {ACCESS_PCI_MUTEX}: {error}"
                        ))
                    })?;
                let created = unsafe {
                    CreateMutexW(Some(attributes.as_ptr()), false, PCWSTR(wide.as_ptr()))
                }
                .map_err(|error| {
                    CpuReadError::Device(format!(
                        "falha ao criar mutex {ACCESS_PCI_MUTEX} (código {}): {error}",
                        win32_code(&error)
                    ))
                })?;
                OwnedHandle(created)
            }
            Err(error) => {
                return Err(CpuReadError::Device(format!(
                    "falha ao abrir mutex {ACCESS_PCI_MUTEX} (código {}): {error}",
                    win32_code(&error)
                )));
            }
        };

        let wait = unsafe { WaitForSingleObject(handle.0, MUTEX_WAIT_MS) };
        if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
            Ok(Self { handle })
        } else if wait == WAIT_TIMEOUT {
            Err(CpuReadError::Read(format!(
                "mutex {ACCESS_PCI_MUTEX} ocupado por mais de {MUTEX_WAIT_MS} ms"
            )))
        } else {
            Err(CpuReadError::Read(format!(
                "falha ao esperar pelo mutex {ACCESS_PCI_MUTEX} (resultado {})",
                wait.0
            )))
        }
    }
}

impl Drop for PciMutex {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.handle.0);
        }
    }
}

/// Lê fabricante e brand string (modelo) da CPU atual via CPUID.
fn detect_cpu() -> (Option<CpuVendor>, String) {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;

        let leaf0 = __cpuid(0);
        let mut id = [0u8; 12];
        id[0..4].copy_from_slice(&leaf0.ebx.to_le_bytes());
        id[4..8].copy_from_slice(&leaf0.edx.to_le_bytes());
        id[8..12].copy_from_slice(&leaf0.ecx.to_le_bytes());
        let vendor = vendor_from_id(id);

        let max_extended = __cpuid(0x8000_0000).eax;
        let brand = if max_extended >= 0x8000_0004 {
            let mut raw = [0u8; 48];
            for (index, leaf) in [0x8000_0002u32, 0x8000_0003, 0x8000_0004]
                .into_iter()
                .enumerate()
            {
                let result = __cpuid(leaf);
                let base = index * 16;
                raw[base..base + 4].copy_from_slice(&result.eax.to_le_bytes());
                raw[base + 4..base + 8].copy_from_slice(&result.ebx.to_le_bytes());
                raw[base + 8..base + 12].copy_from_slice(&result.ecx.to_le_bytes());
                raw[base + 12..base + 16].copy_from_slice(&result.edx.to_le_bytes());
            }
            parse_brand(&raw)
        } else {
            String::new()
        };
        (vendor, brand)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        (None, String::new())
    }
}

fn module_file_name(vendor: CpuVendor) -> &'static str {
    match vendor {
        CpuVendor::Amd => "AMDFamily17.bin",
        CpuVendor::Intel => "IntelMSR.bin",
    }
}

/// Ordem de procura dos módulos: `pawnio\` ao lado do executável (instalação
/// em `%ProgramFiles%\Monitor de Barra\cpu-helper`), ao lado direto (pacote
/// portátil), `..\..\helper\pawnio` (dev em `target\debug`) e `helper\pawnio`.
fn module_candidates(exe_dir: &Path, file_name: &str) -> Vec<PathBuf> {
    vec![
        exe_dir.join("pawnio").join(file_name),
        exe_dir.join(file_name),
        exe_dir
            .join("..")
            .join("..")
            .join("helper")
            .join("pawnio")
            .join(file_name),
        Path::new("helper").join("pawnio").join(file_name),
    ]
}

/// Lê o módulo da subpasta `pawnio\` (instalação), do lado do executável ou de `helper/pawnio` (dev).
fn read_module(file_name: &str) -> Result<Vec<u8>, CpuReadError> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.extend(module_candidates(dir, file_name));
    } else {
        candidates.push(Path::new("helper").join("pawnio").join(file_name));
    }

    for candidate in &candidates {
        if let Ok(bytes) = fs::read(candidate)
            && !bytes.is_empty()
        {
            return Ok(bytes);
        }
    }

    let searched = candidates
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(CpuReadError::Module(format!(
        "módulo {file_name} não encontrado; procurei em: {searched}"
    )))
}

/// Lê a temperatura da CPU usando o PawnIO.
pub fn read_cpu_temp() -> Result<(f32, CpuVendor), CpuReadError> {
    let (vendor, brand) = detect_cpu();
    let vendor = vendor.ok_or_else(|| {
        CpuReadError::UnsupportedCpu("fabricante de CPU não suportado (apenas AMD e Intel)".into())
    })?;

    let pawnio = PawnIo::open()?;
    let module = read_module(module_file_name(vendor))?;
    pawnio.load(&module)?;

    match vendor {
        CpuVendor::Amd => {
            let _mutex = PciMutex::acquire()?;
            let raw = pawnio.call("ioctl_read_smn", AMD_SMN_TEMP_REGISTER)? as u32;
            let temp = zen_celsius(raw, &brand).ok_or_else(|| {
                CpuReadError::Read(format!(
                    "temperatura AMD fora da faixa plausível (SMN 0x{raw:08X}, CPU {brand:?})"
                ))
            })?;
            Ok((temp, vendor))
        }
        CpuVendor::Intel => {
            let target = pawnio.call("ioctl_read_msr", INTEL_MSR_TEMPERATURE_TARGET)? as u32;
            let status = pawnio.call("ioctl_read_msr", INTEL_MSR_PACKAGE_THERMAL_STATUS)? as u32;
            let temp = intel_celsius(target, status).ok_or_else(|| {
                CpuReadError::Read(format!(
                    "temperatura Intel fora da faixa plausível (MSR 0x1A2=0x{target:08X}, \
                     MSR 0x1B1=0x{status:08X}, CPU {brand:?})"
                ))
            })?;
            Ok((temp, vendor))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_candidates_prefer_installed_pawnio_subfolder() {
        let exe_dir = Path::new(r"C:\Program Files\Monitor de Barra\cpu-helper");
        let candidates = module_candidates(exe_dir, "AMDFamily17.bin");
        assert_eq!(
            candidates[0],
            exe_dir.join("pawnio").join("AMDFamily17.bin"),
            "instalação em cpu-helper usa a subpasta pawnio"
        );
        assert!(candidates.contains(&exe_dir.join("AMDFamily17.bin")));
        assert!(candidates.iter().any(|path| {
            path.ends_with(Path::new("helper").join("pawnio").join("AMDFamily17.bin"))
        }));
        assert!(
            candidates
                .iter()
                .any(|path| path == &Path::new("helper").join("pawnio").join("AMDFamily17.bin"))
        );
    }

    #[test]
    fn ioctl_codes_match_pawnio_protocol() {
        assert_eq!(LOAD_BINARY, 0xA1B2_2084);
        assert_eq!(EXECUTE, 0xA1B2_2104);
        assert_eq!(AMD_SMN_TEMP_REGISTER, 0x0005_9800);
        assert_eq!(INTEL_MSR_TEMPERATURE_TARGET, 0x1A2);
        assert_eq!(INTEL_MSR_PACKAGE_THERMAL_STATUS, 0x1B1);
    }

    #[test]
    fn zen_zero_raw_is_discarded() {
        assert_eq!(zen_celsius(0x0000_0000, "AMD Ryzen 7 5700X"), None);
        assert_eq!(zen_celsius(1 << 21, "AMD Ryzen 7 5700X"), None, "0,125 °C");
    }

    #[test]
    fn zen_high_bits_give_45_celsius_before_offsets() {
        assert_eq!(zen_celsius(0x2D00_0000, "AMD Ryzen 7 5700X"), Some(45.0));
        assert_eq!(
            zen_celsius((360 << 21) | 0x0007_FFFF, "AMD Ryzen 7 5800X3D"),
            Some(45.0),
            "bits baixos sem RANGE_SEL são ignorados"
        );
    }

    #[test]
    fn zen_applies_documented_model_offsets() {
        for (name, expected) in [
            ("AMD Ryzen 5 1600X Six-Core Processor", Some(25.0)),
            ("AMD Ryzen 7 1700X Eight-Core Processor", Some(25.0)),
            ("AMD Ryzen 7 1800X Eight-Core Processor", Some(25.0)),
            ("AMD Ryzen 7 2700X Eight-Core Processor", Some(35.0)),
            ("AMD Ryzen Threadripper 1950X 16-Core Processor", Some(18.0)),
            (
                "AMD Ryzen Threadripper 2990WX 32-Core Processor",
                Some(18.0),
            ),
            ("AMD Ryzen 7 5700X 8-Core Processor", Some(45.0)),
            ("AMD Ryzen 9 7950X 16-Core Processor", Some(45.0)),
        ] {
            assert_eq!(zen_celsius(0x2D00_0000, name), expected, "CPU {name}");
        }
    }

    #[test]
    fn zen_honors_range_select_bit_19() {
        // 600 * 0,125 = 75 °C; RANGE_SEL=1 usa a escala de -49 °C.
        assert_eq!(
            zen_celsius((600 << 21) | (1 << 19), "AMD Ryzen 7 5700X"),
            Some(26.0)
        );
        assert_eq!(
            zen_celsius((400 << 21) | (1 << 19), "AMD Ryzen 7 5700X"),
            Some(1.0)
        );
    }

    #[test]
    fn zen_plausible_range_is_1_to_125_celsius() {
        assert_eq!(zen_celsius(8 << 21, "AMD Ryzen 7 5700X"), Some(1.0));
        assert_eq!(zen_celsius(1000 << 21, "AMD Ryzen 7 5700X"), Some(125.0));
        assert_eq!(zen_celsius(1001 << 21, "AMD Ryzen 7 5700X"), None);
        assert_eq!(zen_celsius(2047 << 21, "AMD Ryzen 7 5700X"), None);
        // 45 °C com desconto de 20 °C fica em 25 °C; com RANGE_SEL e desconto
        // pode cair abaixo de 1 °C e ser descartado.
        assert_eq!(
            zen_celsius((400 << 21) | (1 << 19), "AMD Ryzen 7 1700X"),
            None,
            "1 °C - 20 °C fica fora da faixa"
        );
    }

    #[test]
    fn intel_celsius_converts_target_and_status() {
        assert_eq!(intel_celsius(100 << 16, 20 << 16), Some(80.0));
        assert_eq!(intel_celsius(100 << 16, 0), Some(100.0));
        assert_eq!(intel_celsius(100 << 16, (20 << 16) | 0xFFFF), Some(80.0));
        assert_eq!(intel_celsius((100 << 16) | 0xFFFF, 20 << 16), Some(80.0));
    }

    #[test]
    fn intel_celsius_rejects_zero_or_implausible_values() {
        assert_eq!(intel_celsius(0, 20 << 16), None, "tj_max zero");
        assert_eq!(intel_celsius(126 << 16, 0), None, "tj_max acima de 125");
        assert_eq!(intel_celsius(100 << 16, 100 << 16), None, "0 °C");
        assert_eq!(intel_celsius(100 << 16, 120 << 16), None, "negativo");
        assert_eq!(
            intel_celsius(100 << 16, 127 << 16),
            None,
            "offset de 7 bits"
        );
        assert_eq!(intel_celsius(5 << 16, 5 << 16), None, "0 °C");
        assert_eq!(intel_celsius(6 << 16, 5 << 16), Some(1.0));
        assert_eq!(intel_celsius(125 << 16, 0), Some(125.0));
    }

    #[test]
    fn plausible_range_is_inclusive_1_to_125() {
        for good in [1.0, 1.125, 45.0, 80.0, 125.0] {
            assert!(is_plausible_cpu_temp(good), "{good}");
        }
        for bad in [0.0, 0.125, -1.0, 125.001, 200.0, f32::NAN, f32::INFINITY] {
            assert!(!is_plausible_cpu_temp(bad), "{bad}");
        }
    }

    #[test]
    fn cpu_vendor_from_cpuid_id() {
        assert_eq!(vendor_from_id(*b"AuthenticAMD"), Some(CpuVendor::Amd));
        assert_eq!(vendor_from_id(*b"GenuineIntel"), Some(CpuVendor::Intel));
        assert_eq!(vendor_from_id(*b"HygonGenuine"), None);
        assert_eq!(vendor_from_id(*b"            "), None);
        assert_eq!(CpuVendor::Amd.to_string(), "amd");
        assert_eq!(CpuVendor::Intel.to_string(), "intel");
    }

    #[test]
    fn brand_string_is_trimmed_at_nul_and_spaces() {
        let raw = b"AMD Ryzen 7 5700X 8-Core Processor\0\0\0    ";
        assert_eq!(parse_brand(raw), "AMD Ryzen 7 5700X 8-Core Processor");
        assert_eq!(parse_brand(b"\0\0\0"), "");
        assert_eq!(
            parse_brand(b"  Intel(R) Core(TM) i7  "),
            "Intel(R) Core(TM) i7"
        );
    }

    #[test]
    fn cpu_read_error_maps_to_shared_status() {
        use monitor_core::cpu_ipc::CpuStatus;
        assert_eq!(
            CpuReadError::DriverMissing("x".into()).status(),
            CpuStatus::DriverMissing
        );
        assert_eq!(
            CpuReadError::UnsupportedCpu("x".into()).status(),
            CpuStatus::UnsupportedCpu
        );
        assert_eq!(
            CpuReadError::AccessDenied("x".into()).status(),
            CpuStatus::ReadError
        );
        assert_eq!(
            CpuReadError::Read("x".into()).status(),
            CpuStatus::ReadError
        );
    }
}
