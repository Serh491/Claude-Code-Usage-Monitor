//! Tracks Claude Desktop process/window state and triggers session token polls.
#![allow(unsafe_code, reason = "calls Win32 APIs through the windows crate")]

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_FILES, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, GWL_EXSTYLE, WM_CLOSE,
    WS_EX_TOOLWINDOW,
};

use super::{controller_for, lock_state};
use crate::app_settings::ClaudeVisibilityMode;
use crate::claude_session::SessionTokenTracker;
use crate::diagnose;
use crate::native_interop::{WM_APP_CLAUDE_VISIBILITY, WM_APP_CONTEXT_TOKENS_UPDATED};
use crate::providers::ProviderId;

const CLAUDE_WATCH_INTERVAL_MS: u64 = 500;
const TOKEN_POLL_EVERY_TICKS: u32 = 6;
const EXIT_CONFIRMATION_MISSES: u32 = 3;
const MIN_MAIN_WINDOW_SIZE: i32 = 100;

static CLAUDE_CONTEXT_TOKENS: AtomicU64 = AtomicU64::new(0);

pub(super) fn latest_context_tokens() -> u64 {
    CLAUDE_CONTEXT_TOKENS.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ClaudeDesktopSnapshot {
    process_running: bool,
    window_open: bool,
    window_foreground: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PolicyUpdate {
    should_hide: bool,
    should_exit: bool,
}

#[derive(Debug, Default)]
struct ClaudeDesktopPolicy {
    claude_ever_seen: bool,
    consecutive_absent: u32,
    was_visible: bool,
}

impl ClaudeDesktopPolicy {
    fn evaluate(
        &mut self,
        snapshot: ClaudeDesktopSnapshot,
        own_foreground: bool,
        mode: ClaudeVisibilityMode,
        exit_with_claude: bool,
    ) -> PolicyUpdate {
        if snapshot.process_running {
            self.claude_ever_seen = true;
            self.consecutive_absent = 0;
        } else if self.claude_ever_seen {
            self.consecutive_absent = self.consecutive_absent.saturating_add(1);
        }

        let should_exit = exit_with_claude
            && self.claude_ever_seen
            && self.consecutive_absent >= EXIT_CONFIRMATION_MISSES;

        let should_show = match mode {
            ClaudeVisibilityMode::Always => true,
            ClaudeVisibilityMode::WindowOpen => snapshot.window_open,
            ClaudeVisibilityMode::Foreground => {
                (snapshot.window_foreground && snapshot.window_open)
                    || (own_foreground && self.was_visible && snapshot.window_open)
            }
        };
        self.was_visible = should_show;

        PolicyUpdate {
            should_hide: !should_show,
            should_exit,
        }
    }
}

pub(super) fn initial_hidden_state(mode: ClaudeVisibilityMode) -> bool {
    if mode == ClaudeVisibilityMode::Always {
        return false;
    }
    let Some((snapshot, own_foreground)) = probe_claude_desktop() else {
        return false;
    };
    let should_show = match mode {
        ClaudeVisibilityMode::Always => true,
        ClaudeVisibilityMode::WindowOpen => snapshot.window_open,
        ClaudeVisibilityMode::Foreground => {
            snapshot.window_open && (snapshot.window_foreground || own_foreground)
        }
    };
    !should_show
}

pub(super) fn spawn_claude_desktop_watcher(initial_hidden: bool) {
    std::thread::spawn(move || {
        let mut policy = ClaudeDesktopPolicy {
            was_visible: !initial_hidden,
            ..ClaudeDesktopPolicy::default()
        };
        let mut last_hidden = initial_hidden;
        let mut last_tokens = 0_u64;
        let mut token_tracker = SessionTokenTracker::new();
        let mut force_token_poll = !initial_hidden;
        let mut tick = 0_u32;

        loop {
            let controller = controller_for(HWND::default());
            if controller.is_invalid() {
                return;
            }

            let (mode, exit_with_claude, claude_enabled) = {
                let state = lock_state();
                let Some(state) = state.as_ref() else {
                    return;
                };
                (
                    state.claude_visibility_mode,
                    state.exit_with_claude,
                    state.providers.contains(ProviderId::Claude),
                )
            };

            if mode != ClaudeVisibilityMode::Always || exit_with_claude {
                if let Some((snapshot, own_foreground)) = probe_claude_desktop() {
                    let update = policy.evaluate(snapshot, own_foreground, mode, exit_with_claude);
                    if update.should_exit {
                        diagnose::log("Claude Desktop exited; closing monitor via WM_CLOSE");
                        // SAFETY: PostMessageW takes the controller HWND by value and no pointers;
                        // Windows validates the handle.
                        unsafe {
                            let _ = PostMessageW(Some(controller), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                        return;
                    }
                    if update.should_hide != last_hidden {
                        last_hidden = update.should_hide;
                        if !last_hidden {
                            force_token_poll = true;
                        }
                        // SAFETY: PostMessageW takes the controller HWND by value and a plain
                        // visibility flag in WPARAM, with no pointers.
                        unsafe {
                            let _ = PostMessageW(
                                Some(controller),
                                WM_APP_CLAUDE_VISIBILITY,
                                WPARAM(usize::from(last_hidden)),
                                LPARAM(0),
                            );
                        }
                    }
                }
            } else if last_hidden {
                last_hidden = false;
                force_token_poll = true;
                // SAFETY: PostMessageW takes the controller HWND by value and WPARAM(0) with
                // no pointers.
                unsafe {
                    let _ = PostMessageW(
                        Some(controller),
                        WM_APP_CLAUDE_VISIBILITY,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }

            if claude_enabled
                && !last_hidden
                && (force_token_poll || tick.is_multiple_of(TOKEN_POLL_EVERY_TICKS))
            {
                let tokens = token_tracker.poll();
                force_token_poll = false;
                if tokens != last_tokens {
                    last_tokens = tokens;
                    CLAUDE_CONTEXT_TOKENS.store(tokens, Ordering::Relaxed);
                    // SAFETY: PostMessageW takes the controller HWND by value and no pointers;
                    // the updated value is published via CLAUDE_CONTEXT_TOKENS.
                    unsafe {
                        let _ = PostMessageW(
                            Some(controller),
                            WM_APP_CONTEXT_TOKENS_UPDATED,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            } else if !claude_enabled && last_tokens != 0 {
                last_tokens = 0;
                CLAUDE_CONTEXT_TOKENS.store(0, Ordering::Relaxed);
                // SAFETY: PostMessageW takes the controller HWND by value and no pointers.
                unsafe {
                    let _ = PostMessageW(
                        Some(controller),
                        WM_APP_CONTEXT_TOKENS_UPDATED,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }

            tick = tick.wrapping_add(1);
            std::thread::sleep(Duration::from_millis(CLAUDE_WATCH_INTERVAL_MS));
        }
    });
}

fn probe_claude_desktop() -> Option<(ClaudeDesktopSnapshot, bool)> {
    let pids = find_claude_pids()?;
    let fg_pid = foreground_process_id();
    let own_foreground = fg_pid == Some(std::process::id());
    if pids.is_empty() {
        return Some((ClaudeDesktopSnapshot::default(), own_foreground));
    }
    let window_open = has_open_main_window(&pids);
    let window_foreground = window_open && fg_pid.is_some_and(|pid| pids.contains(&pid));
    Some((
        ClaudeDesktopSnapshot {
            process_running: true,
            window_open,
            window_foreground,
        },
        own_foreground,
    ))
}

fn find_claude_pids() -> Option<Vec<u32>> {
    // SAFETY: `entry.dwSize` is set to the size of `PROCESSENTRY32W`, `entry` is a live local
    // struct, and `snapshot` is closed once after the enumeration loop finishes.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let result = (|| {
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            Process32FirstW(snapshot, &mut entry).ok()?;
            let mut pids = Vec::new();
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&ch| ch == 0)
                    .unwrap_or(entry.szExeFile.len());
                if String::from_utf16_lossy(&entry.szExeFile[..end])
                    .eq_ignore_ascii_case("claude.exe")
                {
                    pids.push(entry.th32ProcessID);
                }
                if let Err(error) = Process32NextW(snapshot, &mut entry) {
                    if error.code() != ERROR_NO_MORE_FILES.to_hresult() {
                        return None;
                    }
                    break;
                }
            }
            Some(pids)
        })();
        let _ = CloseHandle(snapshot);
        result
    }
}

fn foreground_process_id() -> Option<u32> {
    // SAFETY: `pid` is a live local u32 outliving the call; GetForegroundWindow returns a handle
    // validated by GetWindowThreadProcessId.
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.is_invalid() {
            return None;
        }
        let mut pid = 0_u32;
        GetWindowThreadProcessId(foreground, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

struct EnumWindowsContext<'a> {
    pids: &'a [u32],
    found_open: bool,
}

fn has_open_main_window(pids: &[u32]) -> bool {
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to the local `EnumWindowsContext` that outlives this
        // synchronous `EnumWindows` call and is not aliased elsewhere.
        let context = unsafe { &mut *(lparam.0 as *mut EnumWindowsContext<'_>) };
        let mut pid = 0_u32;
        // SAFETY: `pid` is a live local out-pointer; `hwnd` comes from EnumWindows.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if context.pids.contains(&pid) && is_open_main_window(hwnd) {
            context.found_open = true;
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut context = EnumWindowsContext {
        pids,
        found_open: false,
    };
    // SAFETY: `enum_proc` matches `WNDENUMPROC` and `context` outlives the synchronous call.
    unsafe {
        let _ = EnumWindows(
            Some(enum_proc),
            LPARAM(&mut context as *mut EnumWindowsContext<'_> as isize),
        );
    }
    context.found_open
}

fn is_open_main_window(hwnd: HWND) -> bool {
    // SAFETY: every Win32 query receives `hwnd` by value (validated by Windows) and writes only
    // to live local `cloaked` and `rect` buffers with exact sizes.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        if GetWindowLongW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as i32 != 0 {
            return false;
        }
        let mut cloaked = 0_u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast::<std::ffi::c_void>(),
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return false;
        }
        if GetWindowTextLengthW(hwnd) <= 0 {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        (rect.right - rect.left) >= MIN_MAIN_WINDOW_SIZE
            && (rect.bottom - rect.top) >= MIN_MAIN_WINDOW_SIZE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(
        process_running: bool,
        window_open: bool,
        window_foreground: bool,
    ) -> ClaudeDesktopSnapshot {
        ClaudeDesktopSnapshot {
            process_running,
            window_open,
            window_foreground,
        }
    }

    #[test]
    fn window_open_mode_waits_for_claude_and_hides_when_minimized_or_in_tray() {
        let mut policy = ClaudeDesktopPolicy::default();

        // Claude has not started yet: stay hidden, do not exit.
        let before_start = policy.evaluate(
            snapshot(false, false, false),
            false,
            ClaudeVisibilityMode::WindowOpen,
            true,
        );
        assert_eq!(
            before_start,
            PolicyUpdate {
                should_hide: true,
                should_exit: false,
            }
        );

        // Claude main window opens.
        let open = policy.evaluate(
            snapshot(true, true, false),
            false,
            ClaudeVisibilityMode::WindowOpen,
            true,
        );
        assert_eq!(
            open,
            PolicyUpdate {
                should_hide: false,
                should_exit: false,
            }
        );

        // User Alt+Tabs to another window while Claude stays unminimized: still visible.
        let background_open = policy.evaluate(
            snapshot(true, true, false),
            false,
            ClaudeVisibilityMode::WindowOpen,
            true,
        );
        assert!(!background_open.should_hide);

        // Minimized to taskbar or closed to tray: hide without exiting.
        let tray = policy.evaluate(
            snapshot(true, false, false),
            false,
            ClaudeVisibilityMode::WindowOpen,
            true,
        );
        assert_eq!(
            tray,
            PolicyUpdate {
                should_hide: true,
                should_exit: false,
            }
        );
    }

    #[test]
    fn foreground_mode_tracks_focus_and_preserves_own_context_menu() {
        let mut policy = ClaudeDesktopPolicy::default();

        // Focused Claude window shows the widget.
        let active = policy.evaluate(
            snapshot(true, true, true),
            false,
            ClaudeVisibilityMode::Foreground,
            true,
        );
        assert!(!active.should_hide);

        // Clicking widget / context menu keeps widget visible while Claude stays open.
        let own_menu = policy.evaluate(
            snapshot(true, true, false),
            true,
            ClaudeVisibilityMode::Foreground,
            true,
        );
        assert!(!own_menu.should_hide);

        // Switching to another app hides widget.
        let other_app = policy.evaluate(
            snapshot(true, true, false),
            false,
            ClaudeVisibilityMode::Foreground,
            true,
        );
        assert!(other_app.should_hide);

        // Clicking widget when it was already hidden does not falsely show it.
        let hidden_own_focus = policy.evaluate(
            snapshot(true, true, false),
            true,
            ClaudeVisibilityMode::Foreground,
            true,
        );
        assert!(hidden_own_focus.should_hide);
    }

    #[test]
    fn exit_requires_consecutive_misses_after_seeing_claude_and_resets_on_restart() {
        let mut policy = ClaudeDesktopPolicy::default();
        policy.evaluate(
            snapshot(true, true, true),
            false,
            ClaudeVisibilityMode::WindowOpen,
            true,
        );

        // Brief single-tick absence (e.g. Electron restart) must not exit yet.
        let miss_1 = policy.evaluate(
            snapshot(false, false, false),
            false,
            ClaudeVisibilityMode::WindowOpen,
            true,
        );
        assert!(!miss_1.should_exit);

        let miss_2 = policy.evaluate(
            snapshot(false, false, false),
            false,
            ClaudeVisibilityMode::WindowOpen,
            true,
        );
        assert!(!miss_2.should_exit);

        // Claude reappears before 3rd miss: absence counter resets.
        let recovered = policy.evaluate(
            snapshot(true, false, false),
            false,
            ClaudeVisibilityMode::WindowOpen,
            true,
        );
        assert!(!recovered.should_exit);

        // Three consecutive misses trigger exit.
        for expected in [false, false, true] {
            let step = policy.evaluate(
                snapshot(false, false, false),
                false,
                ClaudeVisibilityMode::WindowOpen,
                true,
            );
            assert_eq!(step.should_exit, expected);
        }

        // Disabled exit_with_claude never requests exit.
        let no_exit = policy.evaluate(
            snapshot(false, false, false),
            false,
            ClaudeVisibilityMode::WindowOpen,
            false,
        );
        assert!(!no_exit.should_exit);

        // Always mode never hides even when no Claude window is open.
        let always = policy.evaluate(
            snapshot(false, false, false),
            false,
            ClaudeVisibilityMode::Always,
            false,
        );
        assert!(!always.should_hide);
    }
}
