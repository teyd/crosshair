//! Windows. It reads the state of a button now and then instead of hooking into the mouse, which
//! would sit between the mouse and the game.
#![allow(unsafe_code)]

use rune_win32::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use rune_win32::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use rune_win32::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use rune_win32::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetSystemMetrics, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};
use rune_win32::core::BOOL;

use super::{Button, Plan, Program, Send};

/// Whether the left and right buttons are swapped, for `GetSystemMetrics`.
const SM_SWAPBUTTON: i32 = 23;

pub struct System;

impl System {
    pub fn new(_: Option<Send>) -> Self {
        Self
    }

    #[allow(clippy::unused_self)]
    pub fn prepare(&mut self, _: &Plan) {}

    #[allow(clippy::unused_self)]
    pub fn polls_buttons(&self) -> bool {
        true
    }

    #[allow(clippy::unused_self)]
    pub fn front(&mut self) -> Option<Program> {
        // SAFETY: it takes nothing, and the result is only handed to calls that check it.
        program(unsafe { GetForegroundWindow() }, false)
    }

    #[allow(clippy::unused_self)]
    pub fn open(&mut self) -> Vec<Program> {
        unsafe extern "system" fn add(window: HWND, windows: LPARAM) -> BOOL {
            // SAFETY: `windows` is the vector below, which outlives the call and isn't used beside it.
            unsafe { (*(windows as *mut Vec<HWND>)).push(window) };
            1
        }
        let mut windows: Vec<HWND> = Vec::new();
        // SAFETY: `add` runs only during the call and gets a pointer to a living vector.
        unsafe { EnumWindows(Some(add), &raw mut windows as LPARAM) };
        // SAFETY: a window that is gone by now is simply not visible.
        windows.retain(|w| unsafe { IsWindowVisible(*w) } != 0);
        windows.into_iter().filter_map(|w| program(w, true)).filter(|p| !p.title.is_empty()).collect()
    }

    #[allow(clippy::unused_self)]
    pub fn pressed(&mut self, button: Button) -> bool {
        // SAFETY: both only read a state.
        unsafe {
            let key = match button {
                // This asks for the real button, wherever the user has put the right click.
                Button::Right if GetSystemMetrics(SM_SWAPBUTTON) != 0 => 1,
                Button::Right => 2,
                Button::Middle => 4,
                Button::Back => 5,
                Button::Forward => 6,
            };
            GetAsyncKeyState(key) < 0
        }
    }
}

fn program(window: HWND, titled: bool) -> Option<Program> {
    if window.is_null() {
        return None;
    }
    let mut pid = 0;
    // SAFETY: `pid` is writable, and a window that is gone leaves it at 0.
    unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    let mut title = String::new();
    if titled {
        let mut buffer = [0_u16; 256];
        // SAFETY: the length is the buffer's.
        let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
        title = String::from_utf16_lossy(&buffer[..usize::try_from(length).unwrap_or_default()]);
    }
    let mut buffer = [0_u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: the handle is checked and closed once, and the length is the buffer's.
    let found = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let found = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &raw mut length);
        CloseHandle(process);
        found
    };
    let path = String::from_utf16_lossy(&buffer[..length as usize]);
    let name = path.rsplit('\\').next().filter(|name| found != 0 && !name.is_empty())?;
    Some(Program { name: name.into(), alias: None, title, icon: titled.then(|| path.clone().into()) })
}
