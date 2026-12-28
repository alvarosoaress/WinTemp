//! Serviço Windows `MonitorDeBarraCpu`: lê a temperatura a cada 3 s e publica
//! na seção de memória compartilhada `Global\MonitorDeBarraCpuTemp_v1`.
//!
//! A seção é criada com SDDL `D:P(A;;GA;;;SY)(A;;GR;;;IU)`: SYSTEM tem
//! controle total e usuários interativos têm somente leitura.

use std::ffi::OsString;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use monitor_core::cpu_ipc::{self, CpuStatus, SHARED_BYTES, SHARED_NAME};
use windows::Win32::Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::core::{Error as WindowsError, PCWSTR};
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

use crate::pawnio::{OwnedHandle, SecurityAttributes, read_cpu_temp, to_wide, win32_code};

/// Nome do serviço no Gerenciador de Serviços (SCM).
pub const SERVICE_NAME: &str = "MonitorDeBarraCpu";
/// SDDL da seção compartilhada: SYSTEM com GA, usuários interativos com GR.
pub const SHARED_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GR;;;IU)";
const PUBLISH_INTERVAL_MS: u32 = 3_000;

define_windows_service!(ffi_service_main, service_main);

/// Registra o ponto de entrada e entrega o processo ao dispatcher do SCM.
pub fn start() -> windows_service::Result<()> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)
}

fn service_main(_arguments: Vec<OsString>) {
    // Sem console no serviço: falhas de inicialização ficam com o SCM e não
    // podem virar pânico. O laço em si não retorna erro.
    let _ = run_service();
}

/// Evento manual de parada compartilhado com o handler de controle do SCM.
struct StopEvent {
    handle: OwnedHandle,
}

// O HANDLE do evento pode ser usado de qualquer thread; o kernel serializa.
unsafe impl Send for StopEvent {}
unsafe impl Sync for StopEvent {}

impl StopEvent {
    fn create() -> windows::core::Result<Self> {
        let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }?;
        Ok(Self {
            handle: OwnedHandle(handle),
        })
    }

    fn signal(&self) {
        unsafe {
            let _ = SetEvent(self.handle.0);
        }
    }
}

/// Seção de memória compartilhada mapeada para escrita pelo serviço.
struct SharedPublisher {
    _mapping: OwnedHandle,
    view: *mut u8,
}

impl SharedPublisher {
    fn create(name: &str, sddl: &str) -> Result<Self, String> {
        let attributes = SecurityAttributes::from_sddl(sddl)
            .map_err(|error| format!("SDDL inválida ({sddl}): {error}"))?;
        let wide = to_wide(name);
        let mapping = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                Some(attributes.as_ptr()),
                PAGE_READWRITE,
                0,
                SHARED_BYTES as u32,
                PCWSTR(wide.as_ptr()),
            )
        }
        .map_err(|error| {
            format!(
                "CreateFileMappingW({name}) falhou (código {}): {error}",
                win32_code(&error)
            )
        })?;
        let mapping = OwnedHandle(mapping);

        let view = unsafe { MapViewOfFile(mapping.0, FILE_MAP_ALL_ACCESS, 0, 0, SHARED_BYTES) };
        if view.Value.is_null() {
            let error = WindowsError::from_thread();
            return Err(format!(
                "MapViewOfFile({name}) falhou (código {}): {error}",
                win32_code(&error)
            ));
        }
        Ok(Self {
            _mapping: mapping,
            view: view.Value.cast::<u8>(),
        })
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: a view cobre SHARED_BYTES e permanece mapeada enquanto self
        // existir; o drop desmapeia antes de fechar o mapeamento.
        unsafe { std::slice::from_raw_parts_mut(self.view, SHARED_BYTES) }
    }
}

impl Drop for SharedPublisher {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.view.cast(),
            });
        }
    }
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// Faz uma leitura e publica na seção. Nunca entra em pânico: qualquer falha
/// vira status de erro na memória compartilhada.
fn publish_once(publisher: &mut SharedPublisher) {
    let now = now_unix_ms();
    match read_cpu_temp() {
        Ok((temp_c, _vendor)) => {
            let temp_c_x10 = (temp_c * 10.0).round() as i32;
            cpu_ipc::publish_reading(publisher.bytes_mut(), temp_c_x10, now);
        }
        Err(error) => {
            let status = error.status();
            debug_assert!(matches!(
                status,
                CpuStatus::DriverMissing | CpuStatus::UnsupportedCpu | CpuStatus::ReadError
            ));
            cpu_ipc::publish_status(publisher.bytes_mut(), status, now);
        }
    }
}

fn run_service() -> Result<(), String> {
    let stop_event =
        Arc::new(StopEvent::create().map_err(|error| format!("CreateEventW falhou: {error}"))?);
    let event_for_handler = Arc::clone(&stop_event);
    let event_handler = move |control_event| -> ServiceControlHandlerResult {
        match control_event {
            ServiceControl::Stop => {
                event_for_handler.signal();
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        }
    };
    let status_handle = service_control_handler::register(SERVICE_NAME, event_handler)
        .map_err(|error| format!("RegisterServiceCtrlHandlerExW falhou: {error}"))?;

    let set_status = |state: ServiceState,
                      controls: ServiceControlAccept,
                      exit_code: ServiceExitCode,
                      checkpoint: u32,
                      wait_hint: Duration|
     -> Result<(), String> {
        status_handle
            .set_service_status(ServiceStatus {
                service_type: ServiceType::OWN_PROCESS,
                current_state: state,
                controls_accepted: controls,
                exit_code,
                checkpoint,
                wait_hint,
                process_id: None,
            })
            .map_err(|error| format!("SetServiceStatus falhou: {error}"))
    };

    set_status(
        ServiceState::StartPending,
        ServiceControlAccept::empty(),
        ServiceExitCode::NO_ERROR,
        1,
        Duration::from_secs(3),
    )?;

    let mut publisher = match SharedPublisher::create(SHARED_NAME, SHARED_SDDL) {
        Ok(publisher) => publisher,
        Err(error) => {
            let _ = set_status(
                ServiceState::Stopped,
                ServiceControlAccept::empty(),
                ServiceExitCode::ServiceSpecific(1),
                0,
                Duration::ZERO,
            );
            return Err(error);
        }
    };

    set_status(
        ServiceState::Running,
        ServiceControlAccept::STOP,
        ServiceExitCode::NO_ERROR,
        0,
        Duration::ZERO,
    )?;

    loop {
        publish_once(&mut publisher);
        let wait = unsafe { WaitForSingleObject(stop_event.handle.0, PUBLISH_INTERVAL_MS) };
        if wait == WAIT_OBJECT_0 {
            break;
        }
        // WAIT_TIMEOUT (258) segue para o próximo ciclo; qualquer outro
        // resultado também tenta de novo, sem laço ocupado.
    }

    let _ = set_status(
        ServiceState::StopPending,
        ServiceControlAccept::STOP,
        ServiceExitCode::NO_ERROR,
        1,
        Duration::from_secs(3),
    );
    let _ = set_status(
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
        ServiceExitCode::NO_ERROR,
        0,
        Duration::ZERO,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use monitor_core::cpu_ipc::{CpuIpcError, DEFAULT_MAX_AGE_MS, decode_shared, publish_reading};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Memory::{FILE_MAP_READ, OpenFileMappingW};

    use super::*;

    static NEXT_ID: AtomicU32 = AtomicU32::new(0);

    fn unique_test_name(prefix: &str) -> String {
        let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
        format!(
            "Local\\MonitorDeBarraCpuTemp{prefix}_{}_{}",
            std::process::id(),
            id
        )
    }

    #[test]
    fn service_name_and_sddl_match_spec() {
        assert_eq!(SERVICE_NAME, "MonitorDeBarraCpu");
        assert_eq!(SHARED_NAME, "Global\\MonitorDeBarraCpuTemp_v1");
        assert_eq!(SHARED_SDDL, "D:P(A;;GA;;;SY)(A;;GR;;;IU)");
        assert!(SecurityAttributes::from_sddl(SHARED_SDDL).is_ok());
    }

    #[test]
    fn shared_publisher_roundtrip_through_second_mapping() {
        let name = unique_test_name("Publisher");
        // SDDL de teste equivalente à de produção e mais AU para o usuário
        // atual abrir a seção para leitura em qualquer sessão.
        let test_sddl = "D:P(A;;GA;;;SY)(A;;GR;;;IU)(A;;GA;;;AU)";
        let mut publisher = SharedPublisher::create(&name, test_sddl).expect("criar seção");
        publish_reading(publisher.bytes_mut(), 555, 1_000_000);

        let wide = to_wide(&name);
        let mapping = unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(wide.as_ptr())) }
            .expect("abrir seção só para leitura");
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, SHARED_BYTES) };
        assert!(!view.Value.is_null(), "mapear seção para leitura");
        let result = {
            let bytes =
                unsafe { std::slice::from_raw_parts(view.Value.cast::<u8>(), SHARED_BYTES) };
            decode_shared(bytes, 1_001_000, DEFAULT_MAX_AGE_MS)
        };
        unsafe {
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(mapping);
        }

        let reading = result.expect("leitura publicada");
        assert_eq!(reading.temp_c, 55.5);
        assert_eq!(reading.at_unix_ms, 1_000_000);

        drop(publisher);
        let reopened = unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(wide.as_ptr())) };
        assert!(
            reopened.is_err(),
            "seção some quando o publicador é liberado"
        );
    }

    #[test]
    fn shared_publisher_publishes_error_status() {
        let name = unique_test_name("Status");
        let test_sddl = "D:P(A;;GA;;;SY)(A;;GR;;;IU)(A;;GA;;;AU)";
        let mut publisher = SharedPublisher::create(&name, test_sddl).expect("criar seção");
        cpu_ipc::publish_status(publisher.bytes_mut(), CpuStatus::DriverMissing, 1_000_000);
        assert_eq!(
            decode_shared(publisher.bytes_mut(), 1_000_000, DEFAULT_MAX_AGE_MS),
            Err(CpuIpcError::DriverMissing)
        );
    }
}
