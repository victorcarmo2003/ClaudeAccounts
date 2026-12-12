//! Ícone na bandeja do sistema e controle de mostrar/esconder a janela (Win32).

use std::sync::atomic::{AtomicIsize, Ordering};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOW},
};

pub const ICON64: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon64.rgba"));
const ICON32: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon32.rgba"));

static HWND_VAL: AtomicIsize = AtomicIsize::new(0);

pub fn set_hwnd(h: isize) {
    HWND_VAL.store(h, Ordering::Relaxed);
}

fn hwnd() -> Option<HWND> {
    match HWND_VAL.load(Ordering::Relaxed) {
        0 => None,
        h => Some(h as HWND),
    }
}

pub fn show_window() {
    if let Some(h) = hwnd() {
        unsafe {
            ShowWindow(h, SW_SHOW);
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
    }
}

/// Se a janela foi minimizada, esconde (some da barra de tarefas e fica só na bandeja).
pub fn hide_if_minimized() {
    if let Some(h) = hwnd() {
        unsafe {
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_HIDE);
            }
        }
    }
}

pub fn create() -> Option<TrayIcon> {
    let menu = Menu::new();
    let open = MenuItem::with_id("open", "Abrir", true, None);
    let quit = MenuItem::with_id("quit", "Sair", true, None);
    menu.append_items(&[&open, &quit]).ok()?;
    let icon = Icon::from_rgba(ICON32.to_vec(), 32, 32).ok()?;

    TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
        if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = e {
            show_window();
        }
    }));
    MenuEvent::set_event_handler(Some(|e: MenuEvent| match e.id.0.as_str() {
        "open" => show_window(),
        "quit" => std::process::exit(0),
        _ => {}
    }));

    TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("Claude Accounts — duplo clique para abrir")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()
}
