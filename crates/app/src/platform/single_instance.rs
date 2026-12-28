//! Instância única por sessão: mutex `Local\MonitorDeBarra.Instance` e aviso à janela de controle.

use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
};
use windows::core::PCWSTR;

use crate::control::{CONTROL_CLASS_NAME, WM_APP_OPEN_PANEL};

const MUTEX_NAME: &str = r"Local\MonitorDeBarra.Instance";
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Mutex da instância primária. Fecha o mutex no drop.
#[derive(Debug)]
pub struct PrimaryGuard {
    mutex: HANDLE,
}

unsafe impl Send for PrimaryGuard {}

impl Drop for PrimaryGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.mutex);
        }
    }
}

/// Indica que outra instância já está ativa e esta deve apenas sair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecondaryHandled;

/// Garante que só uma instância rode por sessão.
///
/// Se já houver uma instância primária, uma segunda instância sem `silent` procura a janela
/// `MonitorDeBarra.Control` por até 2 s, libera o foco para o processo dela e envia
/// `WM_APP_OPEN_PANEL`. Com `silent`, só sai.
pub fn ensure_primary(silent: bool) -> Result<PrimaryGuard, SecondaryHandled> {
    let name: Vec<u16> = MUTEX_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mutex = match unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) } {
        Ok(handle) => handle,
        Err(error) => {
            crate::debug_log(&format!("instância única: CreateMutexW falhou: {error}"));
            return Err(SecondaryHandled);
        }
    };

    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already_exists {
        unsafe {
            let _ = CloseHandle(mutex);
        }
        if !silent {
            notify_primary();
        }
        return Err(SecondaryHandled);
    }

    Ok(PrimaryGuard { mutex })
}

fn notify_primary() {
    let class: Vec<u16> = CONTROL_CLASS_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let deadline = Instant::now() + NOTIFY_TIMEOUT;

    loop {
        if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) }
            && !hwnd.0.is_null()
        {
            let mut pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
            }
            if pid != 0 {
                let _ = unsafe { AllowSetForegroundWindow(pid) };
            }
            let _ = unsafe { PostMessageW(Some(hwnd), WM_APP_OPEN_PANEL, WPARAM(0), LPARAM(0)) };
            return;
        }

        if Instant::now() >= deadline {
            crate::debug_log("instância única: janela de controle não encontrada em 2 s");
            return;
        }
        sleep(POLL_INTERVAL);
    }
}
