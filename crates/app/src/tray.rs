//! Ícone de bandeja nativo com `Shell_NotifyIconW`, dica e menu de contexto.

use std::mem::size_of;
use std::ptr::without_provenance;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFY_ICON_DATA_FLAGS, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, IDI_APPLICATION, LoadIconW,
    MF_SEPARATOR, MF_STRING, PostMessageW, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
};
use windows::core::{PCWSTR, w};

use crate::control::WM_APP_TRAY;

/// Identificador do ícone na bandeja.
pub const TRAY_ICON_ID: u32 = 1;

const MENU_OPEN: usize = 1;
const MENU_REFRESH: usize = 2;
const MENU_EXIT: usize = 3;
const TOOLTIP: &str = "Monitor de Barra";
const ICON_RESOURCE_ID: usize = 1;

/// Ações pedidas pelo usuário na bandeja.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    OpenPanel,
    RefreshNow,
    Exit,
}

/// Ícone da bandeja registrado para a janela de controle.
#[derive(Debug)]
pub struct Tray {
    hwnd: HWND,
    added: bool,
}

impl Tray {
    /// Registra o ícone com `NIM_ADD`. O recurso de ícone embutido tem ID 1.
    pub fn new(hwnd: HWND) -> windows::core::Result<Self> {
        let icon = tray_icon();
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NOTIFY_ICON_DATA_FLAGS(NIF_MESSAGE.0 | NIF_ICON.0 | NIF_TIP.0),
            uCallbackMessage: WM_APP_TRAY,
            hIcon: icon,
            ..Default::default()
        };
        copy_wide(&mut data.szTip, TOOLTIP);

        if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(Self { hwnd, added: true })
    }

    /// Trata a mensagem de callback da bandeja (`lparam` = evento do mouse).
    pub fn on_callback(&self, lparam: LPARAM) -> Option<TrayAction> {
        let event = (lparam.0 as u32) & 0xFFFF;
        match event {
            WM_LBUTTONUP => Some(TrayAction::OpenPanel),
            WM_RBUTTONUP => self.show_menu(),
            _ => None,
        }
    }

    fn show_menu(&self) -> Option<TrayAction> {
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Abrir configurações"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_REFRESH, w!("Atualizar agora"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Sair"));

            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            let _ = SetForegroundWindow(self.hwnd);

            let flags = TPM_RETURNCMD.0 | TPM_NONOTIFY.0 | TPM_RIGHTBUTTON.0;
            let chosen =
                TrackPopupMenuEx(menu, flags, point.x, point.y, self.hwnd, None).0 as usize;

            // Documentado pela Microsoft: garante que o menu feche ao clicar fora.
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);

            match chosen {
                MENU_OPEN => Some(TrayAction::OpenPanel),
                MENU_REFRESH => Some(TrayAction::RefreshNow),
                MENU_EXIT => Some(TrayAction::Exit),
                _ => None,
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if self.added {
            self.added = false;
            let data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            }
        }
    }
}

fn tray_icon() -> HICON {
    if let Ok(module) = unsafe { GetModuleHandleW(None) } {
        let instance = HINSTANCE(module.0);
        let resource = PCWSTR(without_provenance(ICON_RESOURCE_ID));
        if let Ok(icon) = unsafe { LoadIconW(Some(instance), resource) } {
            return icon;
        }
    }
    unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() }
}

fn copy_wide(destination: &mut [u16], text: &str) {
    if destination.is_empty() {
        return;
    }
    let encoded: Vec<u16> = text.encode_utf16().collect();
    let count = encoded.len().min(destination.len() - 1);
    destination[..count].copy_from_slice(&encoded[..count]);
    destination[count] = 0;
}
