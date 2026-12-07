#![cfg_attr(windows, windows_subsystem = "windows")]

use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    io::{Read, Write},
    mem::size_of,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicI32, AtomicU64, Ordering},
        mpsc::{self, Sender},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
use std::collections::BTreeSet;
#[cfg(windows)]
use std::sync::atomic::AtomicBool;
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
};

use conpty_oxide::{
    blocking::{Child, Command},
    ConPtyBackend, PtyController, SessionOptions, Size,
};
use tauri::{image::Image, path::BaseDirectory, Emitter, Manager, State};
mod codex;
mod browser;
mod browser_keymap;
#[cfg(windows)]
mod browser_texture_stream;
mod caps_hook;
mod explorer;
mod home;
mod lua_automation;
mod lua_runtime;
mod mcp;
mod presets;
mod window_state;
#[cfg(all(windows, debug_assertions))]
mod automation_probe;

struct TerminalSession {
    child: Child,
    input: Sender<Vec<u8>>,
    output_ack: mpsc::SyncSender<()>,
    controller: PtyController,
    generation: u64,
}

static NEXT_SESSION_GENERATION: AtomicU64 = AtomicU64::new(1);

type SessionId = String;

#[derive(Default)]
struct TerminalState(Mutex<HashMap<SessionId, TerminalSession>>);

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalLaunch {
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    cwd: Option<String>,
    preset: Option<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ShellInfo {
    name: String,
    command: String,
}

#[derive(Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum LaunchRequest { Terminal { command: Option<String>, args: Vec<String>, cwd: Option<String>, preset: Option<String> }, Browser { url: String } }
struct LaunchState(LaunchRequest);

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalOutput {
    session_id: SessionId,
    data: Vec<u8>,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalExit {
    session_id: SessionId,
}

impl Drop for TerminalState {
    fn drop(&mut self) {
        if let Ok(sessions) = self.0.get_mut() {
            for (_, mut session) in sessions.drain() {
                let _ = session.child.kill();
            }
        }
    }
}

fn valid_session_id(session_id: &str) -> Result<(), String> {
    let valid = session_id.len() == 36 && session_id.chars().enumerate().all(|(index, character)| {
        matches!(index, 8 | 13 | 18 | 23) && character == '-'
            || !matches!(index, 8 | 13 | 18 | 23) && character.is_ascii_hexdigit()
    });
    if valid { Ok(()) } else { Err("session id is invalid".into()) }
}

fn target_argument_index(args: &[String]) -> Option<usize> {
    let mut index = 1;
    while index < args.len() {
        let argument = &args[index];
        match argument.as_str() {
            "--" => return (index + 1 < args.len()).then_some(index + 1),
            "-T" => index += 1,
            "-P" | "-S" | "--preset" => index += 2,
            _ => return Some(index),
        }
    }
    None
}

fn target_argument(args: &[String]) -> Option<&str> {
    target_argument_index(args).and_then(|index| args.get(index).map(String::as_str))
}

fn command_arguments(args: &[String]) -> Vec<String> {
    let Some(target_index) = target_argument_index(args) else { return Vec::new() };
    let mut result = Vec::new();
    let mut delimiter_seen = false;
    for argument in args.iter().skip(target_index + 1) {
        if !delimiter_seen && argument == "--" {
            delimiter_seen = true;
            continue;
        }
        result.push(argument.clone());
    }
    result
}

fn resolve_relative_path(cwd: &str, path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    if path.is_absolute() {
        path.to_path_buf()
    } else if path == Path::new(".") {
        PathBuf::from(cwd)
    } else {
        Path::new(cwd).join(path)
    }
}

fn terminal_launch(args: &[String], cwd: &str) -> (TerminalLaunch, bool) {
    let mut launch_in_tab = false;
    let mut explicit_cwd = None;
    let mut preset = None;
    let mut index = 1;
    while index < args.len() {
        let argument = &args[index];
        match argument.as_str() {
            "-T" => launch_in_tab = true,
            "-P" => explicit_cwd = args.get(index + 1).map(|path| resolve_relative_path(cwd, path).to_string_lossy().into_owned()),
            "-S" | "--preset" => preset = args.get(index + 1).map(|name| name.trim_matches(['\'', '"']).to_owned()),
            "--" => break,
            _ => break,
        }
        index += if matches!(argument.as_str(), "-P" | "-S" | "--preset") { 2 } else { 1 };
    }
    let target = target_argument(args);
    let target_path = target.map(|target| resolve_relative_path(cwd, target));
    let command = target_path.as_ref().filter(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .or_else(|| target.filter(|_| target_path.as_ref().is_none_or(|path| !path.is_dir())).map(str::to_owned));
    let cwd = explicit_cwd.or_else(|| target_path.filter(|path| path.is_dir()).map(|path| path.to_string_lossy().into_owned()));
    let args = if command.is_some() { command_arguments(args) } else { Vec::new() };
    (TerminalLaunch { command, args, cwd, preset }, launch_in_tab)
}

fn launch_request(args: &[String], cwd: &str) -> (LaunchRequest, bool) {
    if let Some(target) = target_argument(args) {
        if let Some(value) = browser::browser_target_url(target).ok().map(Into::into).or_else(|| {
            let path = resolve_relative_path(cwd, target);
            browser::local_file_url(&path).map(Into::into)
        }) {
            return (LaunchRequest::Browser { url: value }, false);
        }
    }
    let (terminal, tab) = terminal_launch(args, cwd);
    (LaunchRequest::Terminal { command: terminal.command, args: terminal.args, cwd: terminal.cwd, preset: terminal.preset }, tab)
}

fn valid_working_directory(cwd: Option<&str>) -> Result<(), String> {
    if cwd.is_none_or(|cwd| Path::new(cwd).is_dir()) { Ok(()) } else { Err("terminal working directory does not exist".into()) }
}

fn pty_size(cols: u16, rows: u16) -> Result<Size, String> {
    if !(20..=300).contains(&cols) || !(8..=150).contains(&rows) {
        return Err("terminal size is out of range".into());
    }
    Size::try_new(cols, rows).map_err(|error| error.to_string())
}

fn shell_on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|directory| directory.join(name)).find(|path| path.is_file())
}

fn powershell_name(name: &str, path: &Path) -> String {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    let mut command = std::process::Command::new(path);
    command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "$PSVersionTable.PSVersion.ToString()"]);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    command.stdout(std::process::Stdio::piped());
    command.stderr(std::process::Stdio::null());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => return name.to_owned(),
    };
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut stream) = stdout.take() {
            let _ = stream.read_to_end(&mut buf);
        }
        buf
    });
    let start = std::time::Instant::now();
    let timeout = std::time::Duration::from_millis(1500);
    let mut exited = false;
    while start.elapsed() < timeout {
        match child.try_wait() {
            Ok(Some(_status)) => {
                exited = true;
                break;
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(_) => break,
        }
    }
    if !exited {
        let _ = child.kill();
        let _ = child.wait();
        return name.to_owned();
    }
    let output = reader.join().unwrap_or_default();
    let version = String::from_utf8(output).ok().map(|output| output.trim().to_owned()).filter(|version| !version.is_empty());
    version.map_or_else(|| name.to_owned(), |version| format!("{name} {version}"))
}

fn powershell_core_installations() -> Vec<PathBuf> {
    let mut installations = Vec::new();
    for root in [std::env::var_os("ProgramFiles"), std::env::var_os("ProgramFiles(x86)")]
        .into_iter()
        .flatten()
        .map(PathBuf::from)
    {
        let ps_dir = root.join("PowerShell");
        if let Ok(entries) = std::fs::read_dir(&ps_dir) {
            let mut subdirs: Vec<PathBuf> = entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .collect();
            subdirs.sort();
            for subdir in subdirs {
                let pwsh = subdir.join("pwsh.exe");
                if pwsh.is_file() {
                    installations.push(pwsh);
                }
            }
        }
        let direct = ps_dir.join("pwsh.exe");
        if direct.is_file() {
            installations.push(direct);
        }
    }
    installations
}

#[tauri::command]
fn list_available_shells() -> Vec<ShellInfo> {
    let mut shells = Vec::new();
    let mut add = |name: String, path: Option<PathBuf>| {
        if let Some(path) = path.filter(|path| path.is_file()) {
            if !shells.iter().any(|shell: &ShellInfo| shell.command.eq_ignore_ascii_case(&path.to_string_lossy())) {
                shells.push(ShellInfo { name, command: path.to_string_lossy().into_owned() });
            }
        }
    };
    add("Command Prompt".into(), std::env::var_os("ComSpec").map(PathBuf::from));
    let windows_powershell = std::env::var_os("SystemRoot").map(|root| PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe")).or_else(|| shell_on_path("powershell.exe"));
    add(windows_powershell.as_ref().map_or_else(|| "Windows PowerShell".into(), |path| powershell_name("Windows PowerShell", path)), windows_powershell);
    for path in powershell_core_installations() {
        add(powershell_name("PowerShell", &path), Some(path));
    }
    let powershell = shell_on_path("pwsh.exe");
    add(powershell.as_ref().map_or_else(|| "PowerShell".into(), |path| powershell_name("PowerShell", path)), powershell);
    let git_bash = [std::env::var_os("ProgramFiles"), std::env::var_os("ProgramFiles(x86)"), std::env::var_os("LocalAppData")]
        .into_iter().flatten().map(PathBuf::from).map(|root| root.join("Git/bin/bash.exe"))
        .find(|path| path.is_file()).or_else(|| shell_on_path("bash.exe"));
    add("Git Bash".into(), git_bash);
    shells
}

fn bundled_conpty_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if cfg!(debug_assertions) {
        return Ok(dev_conpty_dir());
    }
    app.path()
        .resolve("conpty/x64", BaseDirectory::Resource)
        .map_err(|error| error.to_string())
}

fn dev_conpty_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/conpty/x64")
}

fn spawn_terminal(app: &tauri::AppHandle, shell: &OsStr, args: &[String], cwd: Option<&str>, size: Size) -> Result<conpty_oxide::blocking::Session, String> {
    let mut command = Command::new(shell);
    command.args(args);
    if std::env::var_os("TERM")
        .is_none_or(|value| value.to_string_lossy().eq_ignore_ascii_case("dumb"))
    {
        command.env("TERM", "xterm-256color");
    }
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    } else if let Some(home) = std::env::var_os("USERPROFILE") {
        command.current_dir(home);
    }
    let backend = ConPtyBackend::from_dir(bundled_conpty_dir(app)?).map_err(|error| error.to_string())?;
    command.spawn_with(SessionOptions::new().size(size).backend(backend)).map_err(|error| error.to_string())
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ProcessContext {
    process_name: Option<String>,
    process_names: Vec<String>,
}

fn process_context(parent_pid: u32, processes: &[(u32, u32, String)]) -> ProcessContext {
    // shortcut: keep at most 128 names; raise this if a supported console tree exceeds it.
    const MAX_CONSOLE_PROCESSES: usize = 128;

    let mut children = HashMap::<u32, Vec<(u32, String)>>::new();
    let mut root_name = None;
    for (process_id, parent_id, name) in processes {
        if *process_id == parent_pid {
            root_name = Some(name.clone());
        } else {
            children
                .entry(*parent_id)
                .or_default()
                .push((*process_id, name.clone()));
        }
    }
    for siblings in children.values_mut() {
        siblings.sort_unstable_by_key(|(process_id, _)| *process_id);
    }

    let mut process_names = root_name.into_iter().collect::<Vec<_>>();
    let mut parents = vec![parent_pid];
    let mut visited = HashSet::from([parent_pid]);
    let mut process_name = None;
    while !parents.is_empty() && process_names.len() < MAX_CONSOLE_PROCESSES {
        let mut descendants = parents
            .iter()
            .filter_map(|parent| children.get(parent))
            .flatten()
            .filter(|(process_id, _)| visited.insert(*process_id))
            .cloned()
            .collect::<Vec<_>>();
        descendants.sort_unstable_by_key(|(process_id, _)| *process_id);
        if descendants.is_empty() {
            break;
        }
        let remaining = MAX_CONSOLE_PROCESSES - process_names.len();
        descendants.truncate(remaining);
        // shortcut: deepest, latest-PID descendant proxies for the active console app; replace if background trees cause mismatches.
        process_name = descendants.last().map(|(_, name)| name.clone());
        process_names.extend(descendants.iter().map(|(_, name)| name.clone()));
        parents = descendants.into_iter().map(|(process_id, _)| process_id).collect();
    }
    ProcessContext {
        process_name: process_name.or_else(|| process_names.last().cloned()),
        process_names,
    }
}

#[cfg(windows)]
fn child_process_context(parent_pid: u32) -> ProcessContext {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return ProcessContext::default();
    }
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut processes = Vec::new();
    let mut has_entry = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while has_entry {
        let end = entry.szExeFile.iter().position(|&unit| unit == 0).unwrap_or(entry.szExeFile.len());
        processes.push((entry.th32ProcessID, entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..end])));
        has_entry = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    unsafe { CloseHandle(snapshot) };
    process_context(parent_pid, &processes)
}

#[cfg(not(windows))]
fn child_process_context(_parent_pid: u32) -> ProcessContext {
    ProcessContext::default()
}

#[cfg(windows)]
unsafe extern "system" fn collect_font(
    logfont: *const windows_sys::Win32::Graphics::Gdi::LOGFONTW,
    _metric: *const windows_sys::Win32::Graphics::Gdi::TEXTMETRICW,
    _font_type: u32,
    param: windows_sys::Win32::Foundation::LPARAM,
) -> i32 {
    let face_name = unsafe { &(*logfont).lfFaceName };
    let length = face_name.iter().position(|&unit| unit == 0).unwrap_or(face_name.len());
    let name = String::from_utf16_lossy(&face_name[..length]);
    if !name.is_empty() && !name.starts_with('@') {
        unsafe { &mut *(param as *mut BTreeSet<String>) }.insert(name);
    }
    1
}

#[tauri::command]
fn list_monospace_fonts() -> Vec<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC, EnumFontFamiliesExW, DEFAULT_CHARSET, LOGFONTW};

        let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
        if dc.is_null() {
            return vec!["Consolas".into()];
        }
        let mut fonts = BTreeSet::new();
        let mut filter = LOGFONTW::default();
        filter.lfCharSet = DEFAULT_CHARSET;
        unsafe {
            EnumFontFamiliesExW(
                dc,
                &filter,
                Some(collect_font),
                &mut fonts as *mut BTreeSet<String> as isize,
                0,
            );
            DeleteDC(dc);
        }
        fonts.into_iter().collect()
    }
    #[cfg(not(windows))]
    {
        vec!["Consolas".into()]
    }
}

#[tauri::command]
fn initial_terminal_launch(state: State<LaunchState>) -> LaunchRequest {
    state.0.clone()
}

#[tauri::command]
fn operating_system() -> String {
    std::process::Command::new("cmd.exe").args(["/d", "/s", "/c", "ver"]).output()
        .ok().map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|version| !version.is_empty()).unwrap_or_else(|| std::env::consts::OS.to_owned())
}

#[cfg(windows)]
const SUMMON_HOTKEY_ID: i32 = 1;
#[cfg(windows)]
static GLOBAL_HOTKEYS: std::sync::Mutex<Vec<(i32, String, u32, u32)>> = std::sync::Mutex::new(Vec::new());
#[cfg(windows)]
static NEXT_GLOBAL_HOTKEY_ID: AtomicI32 = AtomicI32::new(100);
#[cfg(windows)]
static SLIDE_FROM_TOP_ENABLED: AtomicBool = AtomicBool::new(true);
#[cfg(windows)]
static SUMMON_ANIMATION_GENERATION: AtomicU64 = AtomicU64::new(0);
#[cfg(windows)]
static SUMMON_HIDING: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static SUMMON_SHOWING: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static SUMMON_TARGET_X: AtomicI32 = AtomicI32::new(i32::MIN);
#[cfg(windows)]
static SUMMON_TARGET_Y: AtomicI32 = AtomicI32::new(i32::MIN);
#[cfg(windows)]
static SUMMON_WAS_MAXIMIZED: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static SUMMON_NORMAL_PLACEMENT: std::sync::Mutex<Option<windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT>> = std::sync::Mutex::new(None);

#[cfg(windows)]
fn retain_summon_normal_placement(
    current: windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT,
) -> windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT {
    let mut saved = SUMMON_NORMAL_PLACEMENT.lock().unwrap_or_else(|error| error.into_inner());
    *saved.get_or_insert(current)
}

#[cfg(windows)]
fn screen_rect_to_workspace(rect: windows_sys::Win32::Foundation::RECT, monitor: &windows_sys::Win32::Graphics::Gdi::MONITORINFO) -> windows_sys::Win32::Foundation::RECT {
    let offset_x = monitor.rcWork.left - monitor.rcMonitor.left;
    let offset_y = monitor.rcWork.top - monitor.rcMonitor.top;
    windows_sys::Win32::Foundation::RECT {
        left: rect.left - offset_x,
        top: rect.top - offset_y,
        right: rect.right - offset_x,
        bottom: rect.bottom - offset_y,
    }
}

#[cfg(windows)]
fn workspace_rect_to_screen(rect: windows_sys::Win32::Foundation::RECT, monitor: &windows_sys::Win32::Graphics::Gdi::MONITORINFO) -> windows_sys::Win32::Foundation::RECT {
    let offset_x = monitor.rcWork.left - monitor.rcMonitor.left;
    let offset_y = monitor.rcWork.top - monitor.rcMonitor.top;
    windows_sys::Win32::Foundation::RECT {
        left: rect.left + offset_x,
        top: rect.top + offset_y,
        right: rect.right + offset_x,
        bottom: rect.bottom + offset_y,
    }
}

#[cfg(windows)]
fn summon_maximized_placement(
    mut placement: windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT,
    target_x: i32,
    target_y: i32,
    monitor: &windows_sys::Win32::Graphics::Gdi::MONITORINFO,
) -> windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOWMAXIMIZED, WPF_RESTORETOMAXIMIZED};

    let normal = workspace_rect_to_screen(placement.rcNormalPosition, monitor);
    let width = normal.right - normal.left;
    let height = normal.bottom - normal.top;
    if !summon_target_is_visible(normal.left, normal.top, width, height, monitor.rcWork, true) {
        placement.rcNormalPosition = screen_rect_to_workspace(
            windows_sys::Win32::Foundation::RECT {
                left: target_x,
                top: target_y,
                right: target_x + width,
                bottom: target_y + height,
            },
            monitor,
        );
    }
    placement.flags &= !WPF_RESTORETOMAXIMIZED;
    placement.showCmd = SW_SHOWMAXIMIZED as u32;
    placement
}

#[cfg(windows)]
fn summon_target_is_visible(x: i32, y: i32, width: i32, height: i32, work: windows_sys::Win32::Foundation::RECT, require_origin: bool) -> bool {
    if require_origin {
        let x = i64::from(x);
        let y = i64::from(y);
        let width = i64::from(width);
        let height = i64::from(height);
        let visible_width = (x + width).min(i64::from(work.right)) - x.max(i64::from(work.left));
        let visible_height = (y + height).min(i64::from(work.bottom)) - y.max(i64::from(work.top));
        width > 0 && height > 0 && visible_width * 100 >= width * 95 && visible_height * 100 >= height * 95
    } else {
        x + width > work.left && x < work.right && y + height > work.top && y < work.bottom
    }
}

#[cfg(all(windows, test))]
fn summon_hotkey() -> (u32, u32) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_NOREPEAT, MOD_WIN, VK_OEM_3};
    (MOD_WIN | MOD_NOREPEAT, VK_OEM_3 as u32)
}

#[cfg(windows)]
fn system_font_bytes(family: &str) -> Result<Option<Vec<u8>>, String> {
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, GetFontData, GetTextFaceW,
        SelectObject, DEFAULT_CHARSET, GDI_ERROR,
    };

    let face_name = family.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return Err("could not create a font device context".into());
        }
        let font = CreateFontW(0, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, 0, 0, face_name.as_ptr());
        if font.is_null() {
            DeleteDC(dc);
            return Err("could not select the requested font".into());
        }
        let previous = SelectObject(dc, font as _);
        if previous.is_null() {
            DeleteObject(font as _);
            DeleteDC(dc);
            return Err("could not select the requested font".into());
        }
        let mut selected_face = [0u16; 64];
        let selected_length = GetTextFaceW(dc, selected_face.len() as i32, selected_face.as_mut_ptr());
        let selected_length = selected_face[..selected_length as usize]
            .iter().position(|&unit| unit == 0).unwrap_or(selected_length as usize);
        let matches_requested = selected_length > 0
            && String::from_utf16_lossy(&selected_face[..selected_length]).eq_ignore_ascii_case(family);
        let size = GetFontData(dc, 0, 0, std::ptr::null_mut(), 0);
        let result = if !matches_requested || size == GDI_ERROR as u32 {
            // Bitmap .fon faces are installed system fonts, but have no SFNT
            // data for FontFace. Canvas can still select them by family name.
            Ok(None)
        } else if size > 64 * 1024 * 1024 {
            Err("font data is too large".into())
        } else {
            let mut bytes = vec![0; size as usize];
            if GetFontData(dc, 0, 0, bytes.as_mut_ptr().cast(), size) == GDI_ERROR as u32 {
                Ok(None)
            } else {
                Ok(Some(bytes))
            }
        };
        SelectObject(dc, previous);
        DeleteObject(font as _);
        DeleteDC(dc);
        result
    }
}

#[tauri::command]
fn load_monospace_font(family: String) -> Result<Option<Vec<u8>>, String> {
    #[cfg(windows)]
    return system_font_bytes(&family);
    #[cfg(not(windows))]
    {
        let _ = family;
        Err("system font loading is only available on Windows".into())
    }
}

#[cfg(windows)]
fn is_window_active(window: &tauri::WebviewWindow) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, GetForegroundWindow, GA_ROOTOWNER};
    if let Ok(hwnd) = window.hwnd() {
        // Native browser tabs are owned popup windows, so GA_ROOT identifies the
        // browser tab instead of the application window while the tab has focus.
        unsafe { GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) == hwnd.0 as _ }
    } else {
        false
    }
}

#[cfg(windows)]
fn focus_webview(window: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindow, IsWindowVisible, GW_CHILD, GW_HWNDNEXT};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;

    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let mut child = GetWindow(hwnd.0 as _, GW_CHILD);
            while !child.is_null() {
                if IsWindowVisible(child) != 0 {
                    let _ = SetFocus(child);
                    break;
                }
                child = GetWindow(child, GW_HWNDNEXT);
            }
        }
    }
}

#[cfg(windows)]
fn click_webview(window: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        mouse_event, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindow, GetWindowRect, IsWindowVisible, SetCursorPos, GW_CHILD,
        GW_HWNDNEXT,
    };

    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let mut child = GetWindow(hwnd.0 as _, GW_CHILD);
            while !child.is_null() {
                if IsWindowVisible(child) != 0 {
                    let mut rect = windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 };
                    let mut cursor = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
                    if GetWindowRect(child, &mut rect) != 0 && GetCursorPos(&mut cursor) != 0 {
                        // WebView2 ignores PostMessage mouse events after activation. This real middle-click
                        // is intentional: do not replace it with SetFocus, DOM focus, or PostMessage.
                        SetCursorPos((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
                        mouse_event(MOUSEEVENTF_MIDDLEDOWN, 0, 0, 0, 0);
                        mouse_event(MOUSEEVENTF_MIDDLEUP, 0, 0, 0, 0);
                        SetCursorPos(cursor.x, cursor.y);
                    }
                    break;
                }
                child = GetWindow(child, GW_HWNDNEXT);
            }
        }
    }
}

#[cfg(windows)]
fn is_focus_activation(message: u32, wparam: usize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{WA_ACTIVE, WA_CLICKACTIVE, WM_ACTIVATE};
    message == WM_ACTIVATE && matches!(wparam as u32 & 0xffff, WA_ACTIVE | WA_CLICKACTIVE)
}

#[cfg(windows)]
fn main_webview_is_active(window: &tauri::WebviewWindow) -> bool {
    !window.app_handle().state::<browser::BrowserState>().has_active_browser()
}

#[cfg(windows)]
fn slide_summon_window(window: &tauri::WebviewWindow, showing: bool) {
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, GetWindowRect, SetWindowPlacement, SetWindowPos, WINDOWPLACEMENT, SWP_NOACTIVATE,
        SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, ShowWindow, SW_HIDE, SW_RESTORE,
        SW_SHOWMAXIMIZED, SW_SHOWNORMAL, WPF_RESTORETOMAXIMIZED,
    };

    let Ok(hwnd) = window.hwnd() else { return; };
    let hwnd = hwnd.0 as usize;
    let mut rect = windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        flags: 0,
        showCmd: 0,
        ptMinPosition: windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
        ptMaxPosition: windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
        rcNormalPosition: windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 },
    };
    let mut monitor = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, rcMonitor: windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 }, rcWork: windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 }, dwFlags: 0 };
    unsafe {
        if GetWindowRect(hwnd as _, &mut rect) == 0 || GetWindowPlacement(hwnd as _, &mut placement) == 0 { return; }
        let monitor_handle = MonitorFromWindow(hwnd as _, MONITOR_DEFAULTTONEAREST);
        if monitor_handle.is_null() || GetMonitorInfoW(monitor_handle, &mut monitor) == 0 { return; }
    }

    let preserve_saved_target = !showing && SUMMON_SHOWING.load(Ordering::SeqCst);
    let saved_x = SUMMON_TARGET_X.load(Ordering::SeqCst);
    let saved_y = SUMMON_TARGET_Y.load(Ordering::SeqCst);
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let restore_maximized = SUMMON_WAS_MAXIMIZED.load(Ordering::SeqCst)
        || placement.showCmd == SW_SHOWMAXIMIZED as u32;
    let terminal_maximized = restore_maximized && main_webview_is_active(window);
    let normal = workspace_rect_to_screen(placement.rcNormalPosition, &monitor);
    let normal_is_visible = summon_target_is_visible(
        normal.left,
        normal.top,
        normal.right - normal.left,
        normal.bottom - normal.top,
        monitor.rcWork,
        terminal_maximized,
    );
    let default_x = if normal_is_visible { normal.left } else { monitor.rcWork.left + 32 };
    let default_y = if normal_is_visible { normal.top } else { monitor.rcWork.top + 32 };
    let original_maximized_placement = if restore_maximized {
        Some(retain_summon_normal_placement(placement))
    } else {
        None
    };
    let saved_is_visible = saved_x != i32::MIN && saved_y != i32::MIN
        && summon_target_is_visible(saved_x, saved_y, width, height, monitor.rcWork, terminal_maximized);
    let target_x = if !showing && !preserve_saved_target {
        SUMMON_TARGET_X.store(rect.left, Ordering::SeqCst); rect.left
    } else if saved_is_visible { saved_x } else { default_x };
    let target_y = if !showing && !preserve_saved_target {
        SUMMON_TARGET_Y.store(rect.top, Ordering::SeqCst); rect.top
    } else if saved_is_visible { saved_y } else { default_y };
    let hidden_y = monitor.rcMonitor.top - height + 8;
    let from = if showing { hidden_y } else { rect.top };
    let to = if showing { target_y } else { hidden_y };
    if terminal_maximized && showing {
        unsafe {
            SetWindowPos(
                hwnd as _, std::ptr::null_mut(), target_x, from, width, height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    } else if terminal_maximized {
        let mut animation_placement = placement;
        animation_placement.flags &= !WPF_RESTORETOMAXIMIZED;
        animation_placement.rcNormalPosition = screen_rect_to_workspace(
            windows_sys::Win32::Foundation::RECT {
                left: target_x,
                top: from,
                right: target_x + width,
                bottom: from + height,
            },
            &monitor,
        );
        unsafe { SetWindowPlacement(hwnd as _, &animation_placement); }
    }
    let generation = SUMMON_ANIMATION_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    if showing {
        SUMMON_SHOWING.store(true, Ordering::SeqCst);
        SUMMON_HIDING.store(false, Ordering::SeqCst);
        unsafe {
            ShowWindow(hwnd as _, if terminal_maximized { SW_SHOWNORMAL } else { SW_RESTORE });
            SetWindowPos(
                hwnd as _, std::ptr::null_mut(), target_x, from,
                if restore_maximized { width } else { 0 },
                if restore_maximized { height } else { 0 },
                SWP_NOACTIVATE | if restore_maximized { 0 } else { SWP_NOSIZE } | SWP_NOZORDER | SWP_SHOWWINDOW,
            );
        }
        let _ = window.set_focus();
        focus_webview(window);
    } else {
        SUMMON_WAS_MAXIMIZED.store(restore_maximized, Ordering::SeqCst);
        SUMMON_SHOWING.store(false, Ordering::SeqCst);
        SUMMON_HIDING.store(true, Ordering::SeqCst);
        if restore_maximized {
            unsafe {
                ShowWindow(hwnd as _, if terminal_maximized { SW_SHOWNORMAL } else { SW_RESTORE });
                SetWindowPos(
                    hwnd as _, std::ptr::null_mut(), target_x, from, width, height,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        }
    }

    let window = window.clone();
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let duration = std::time::Duration::from_millis(180);
        loop {
            if SUMMON_ANIMATION_GENERATION.load(Ordering::SeqCst) != generation { return; }
            let progress = (started.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
            let eased = 1.0 - (1.0 - progress).powi(3);
            let y = from + ((to - from) as f32 * eased) as i32;
            unsafe {
                SetWindowPos(
                    hwnd as _, std::ptr::null_mut(), target_x, y,
                    if restore_maximized { width } else { 0 },
                    if restore_maximized { height } else { 0 },
                    SWP_NOACTIVATE | if restore_maximized { 0 } else { SWP_NOSIZE } | SWP_NOZORDER,
                );
            }
            if progress >= 1.0 { break; }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        if SUMMON_ANIMATION_GENERATION.load(Ordering::SeqCst) != generation { return; }
        if !showing {
            unsafe {
                ShowWindow(hwnd as _, SW_HIDE);
            }
        } else {
            if restore_maximized {
                let final_window = window.clone();
                let _ = window.run_on_main_thread(move || {
                    if SUMMON_ANIMATION_GENERATION.load(Ordering::SeqCst) != generation { return; }
                    if let Some(placement) = original_maximized_placement {
                        let placement = if terminal_maximized {
                            summon_maximized_placement(placement, target_x, target_y, &monitor)
                        } else {
                            let mut placement = placement;
                            placement.showCmd = SW_SHOWMAXIMIZED as u32;
                            placement
                        };
                        // Maximize first so restoring normal placement does not briefly resize the client area.
                        unsafe { ShowWindow(hwnd as _, SW_SHOWMAXIMIZED); }
                        if unsafe { SetWindowPlacement(hwnd as _, &placement) } != 0 {
                            *SUMMON_NORMAL_PLACEMENT.lock().unwrap_or_else(|error| error.into_inner()) = None;
                            SUMMON_WAS_MAXIMIZED.store(false, Ordering::SeqCst);
                        } else {
                            unsafe { ShowWindow(hwnd as _, SW_SHOWMAXIMIZED); }
                        }
                    }
                    SUMMON_SHOWING.store(false, Ordering::SeqCst);
                    focus_webview(&final_window);
                    let _ = final_window.app_handle().emit("window-summoned", ());
                });
            } else {
                SUMMON_SHOWING.store(false, Ordering::SeqCst);
                focus_webview(&window);
                let _ = window.app_handle().emit("window-summoned", ());
            }
        }
    });
}

#[cfg(not(windows))]
fn is_window_active(window: &tauri::WebviewWindow) -> bool {
    window.is_focused().unwrap_or(false)
}

#[cfg(not(windows))]
fn focus_webview(window: &tauri::WebviewWindow) {}

fn restore_and_focus_window(window: &tauri::WebviewWindow) {
    #[cfg(windows)]
    if should_animate_window_restore(
        SLIDE_FROM_TOP_ENABLED.load(Ordering::SeqCst),
        window.is_visible().unwrap_or(true),
        SUMMON_HIDING.load(Ordering::SeqCst),
    ) {
        slide_summon_window(window, true);
        return;
    }
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    focus_webview(window);
    let _ = window.app_handle().emit("window-summoned", ());
    let window_clone = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        focus_webview(&window_clone);
    });
}

fn should_animate_window_restore(slide_from_top: bool, visible: bool, hiding: bool) -> bool {
    slide_from_top && (!visible || hiding)
}

fn toggle_summon_window(window: &tauri::WebviewWindow) {
    #[cfg(windows)]
    if SLIDE_FROM_TOP_ENABLED.load(Ordering::SeqCst) {
        if window.is_visible().unwrap_or(false) && is_window_active(window) {
            slide_summon_window(window, false);
        } else {
            slide_summon_window(window, true);
        }
        return;
    }
    if window.is_visible().unwrap_or(false) && is_window_active(window) {
        let _ = window.hide();
    } else {
        restore_and_focus_window(window);
    }
}

#[cfg(windows)]
static PREV_WNDPROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
#[cfg(windows)]
static MAIN_WINDOW: std::sync::OnceLock<tauri::WebviewWindow> = std::sync::OnceLock::new();

#[cfg(windows)]
unsafe extern "system" fn window_subclass_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, WM_ENTERSIZEMOVE, WM_HOTKEY, WM_SIZE, SIZE_MINIMIZED, SIZE_RESTORED,
        SIZE_MAXIMIZED, WM_SYSCOMMAND, SC_MINIMIZE,
    };

    static WAS_MINIMIZED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    if msg == WM_HOTKEY && wparam == SUMMON_HOTKEY_ID as usize {
        if let Some(window) = MAIN_WINDOW.get() {
            toggle_summon_window(window);
        }
        return 0;
    }

    if msg == WM_HOTKEY {
        let command = GLOBAL_HOTKEYS.lock().ok().and_then(|bindings| bindings.iter().find(|binding| binding.0 == wparam as i32).map(|binding| binding.1.clone()));
        if let (Some(command), Some(window)) = (command, MAIN_WINDOW.get()) {
            if command == "window.toggle_visibility" {
                toggle_summon_window(window);
            } else if command == "window.show_gallery" {
                restore_and_focus_window(window);
                let _ = window.app_handle().emit("global-show-gallery", ());
            }
            return 0;
        }
    }

    if msg == WM_ENTERSIZEMOVE {
        if let Some(window) = MAIN_WINDOW.get() {
            if let Some(state) = window.app_handle().try_state::<std::sync::Arc<window_state::WindowState>>() {
                state.user_move_started();
            }
        }
    }

    if !SUMMON_HIDING.load(std::sync::atomic::Ordering::SeqCst)
        && msg == WM_SYSCOMMAND && ((wparam & 0xFFF0) as u32) == SC_MINIMIZE {
        WAS_MINIMIZED.store(true, std::sync::atomic::Ordering::SeqCst);
    } else if !SUMMON_HIDING.load(std::sync::atomic::Ordering::SeqCst) && msg == WM_SIZE {
        if wparam == SIZE_MINIMIZED as usize {
            WAS_MINIMIZED.store(true, std::sync::atomic::Ordering::SeqCst);
        } else if (wparam == SIZE_RESTORED as usize || wparam == SIZE_MAXIMIZED as usize)
            && WAS_MINIMIZED.swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            if let Some(window) = MAIN_WINDOW.get() {
                restore_and_focus_window(window);
            }
        }
    }

    let prev = PREV_WNDPROC.load(std::sync::atomic::Ordering::SeqCst);
    // SAFETY: `prev` is the original window procedure returned by SetWindowLongPtrW.
    let result = unsafe { CallWindowProcW(std::mem::transmute(prev), hwnd, msg, wparam, lparam) };

    if is_focus_activation(msg, wparam) {
        if let Some(window) = MAIN_WINDOW.get() {
            let window_clone = window.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(10));
                if is_window_active(&window_clone) && main_webview_is_active(&window_clone) {
                    focus_webview(&window_clone);
                    if !SUMMON_SHOWING.load(Ordering::SeqCst) { click_webview(&window_clone); }
                    let _ = window_clone.app_handle().emit("window-summoned", ());
                }
            });
        }
    }

    result
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct GlobalHotkeyBinding {
    command: String,
    modifiers: u32,
    key: u32,
}

#[cfg(windows)]
static PREPARED_GLOBAL_HOTKEYS: std::sync::Mutex<Option<(Vec<(i32, String, u32, u32)>, Vec<i32>)>> = std::sync::Mutex::new(None);

#[tauri::command]
fn prepare_global_hotkeys(app: tauri::AppHandle, bindings: Vec<GlobalHotkeyBinding>) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut prepared = PREPARED_GLOBAL_HOTKEYS.lock().map_err(|_| "global hotkeys unavailable")?;
        if prepared.is_some() { return Err("global hotkey update already pending".into()); }
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT};
        let hwnd = app.get_webview_window("main").ok_or("main window is unavailable")?.hwnd().map_err(|error| error.to_string())?;
        let current = GLOBAL_HOTKEYS.lock().map_err(|_| "global hotkeys unavailable")?;
        let mut candidate: Vec<(i32, String, u32, u32)> = Vec::new();
        let mut added = Vec::new();
        for binding in bindings {
            if !matches!(binding.command.as_str(), "window.toggle_visibility" | "window.show_gallery") || binding.key == 0 || binding.key > 255 || binding.modifiers & !0x000f != 0 || candidate.iter().any(|entry| entry.2 == binding.modifiers && entry.3 == binding.key) {
                for id in added { unsafe { UnregisterHotKey(hwnd.0 as _, id); } }
                return Err("invalid or duplicate global hotkey".into());
            }
            let id = if let Some(entry) = current.iter().find(|entry| entry.2 == binding.modifiers && entry.3 == binding.key) { entry.0 } else {
                let id = NEXT_GLOBAL_HOTKEY_ID.fetch_add(1, Ordering::Relaxed);
                if unsafe { RegisterHotKey(hwnd.0 as _, id, binding.modifiers | MOD_NOREPEAT, binding.key) } == 0 {
                    let error = std::io::Error::last_os_error();
                    for id in added { unsafe { UnregisterHotKey(hwnd.0 as _, id); } }
                    return Err(format!("Could not register {}: {error}", binding.command));
                }
                added.push(id);
                id
            };
            candidate.push((id, binding.command, binding.modifiers, binding.key));
        }
        *prepared = Some((candidate, added));
    }
    #[cfg(not(windows))]
    let _ = (app, bindings);
    Ok(())
}

#[tauri::command]
fn commit_global_hotkeys(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
        let hwnd = app.get_webview_window("main").ok_or("main window is unavailable")?.hwnd().map_err(|error| error.to_string())?;
        let mut prepared = PREPARED_GLOBAL_HOTKEYS.lock().map_err(|_| "global hotkeys unavailable")?;
        let mut current = GLOBAL_HOTKEYS.lock().map_err(|_| "global hotkeys unavailable")?;
        let Some((candidate, _)) = prepared.take() else { return Ok(()); };
        for entry in current.iter() { if !candidate.iter().any(|next| next.0 == entry.0) { unsafe { UnregisterHotKey(hwnd.0 as _, entry.0); } } }
        *current = candidate;
    }
    #[cfg(not(windows))]
    let _ = app;
    Ok(())
}

#[tauri::command]
fn abort_global_hotkeys(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
        let hwnd = app.get_webview_window("main").ok_or("main window is unavailable")?.hwnd().map_err(|error| error.to_string())?;
        let pending = PREPARED_GLOBAL_HOTKEYS.lock().map_err(|_| "global hotkeys unavailable")?.take();
        if let Some((_, added)) = pending { for id in added { unsafe { UnregisterHotKey(hwnd.0 as _, id); } } }
    }
    #[cfg(not(windows))]
    let _ = app;
    Ok(())
}

#[tauri::command]
fn set_global_hotkeys(app: tauri::AppHandle, bindings: Vec<GlobalHotkeyBinding>) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT};
        let pending = PREPARED_GLOBAL_HOTKEYS.lock().map_err(|_| "global hotkeys unavailable")?;
        if pending.is_some() { return Err("global hotkey update already pending".into()); }
        let window = app.get_webview_window("main").ok_or("main window is unavailable")?;
        let hwnd = window.hwnd().map_err(|error| error.to_string())?;
        let mut current = GLOBAL_HOTKEYS.lock().map_err(|_| "global hotkeys unavailable")?;
        let mut candidate = Vec::new();
        let mut added = Vec::new();
        for binding in bindings {
            if !matches!(binding.command.as_str(), "window.toggle_visibility" | "window.show_gallery") || binding.key == 0 || binding.key > 255 || binding.modifiers & !0x000f != 0 || candidate.iter().any(|entry: &(i32, String, u32, u32)| entry.2 == binding.modifiers && entry.3 == binding.key) {
                for id in added { unsafe { UnregisterHotKey(hwnd.0 as _, id); } }
                return Err("invalid or duplicate global hotkey".into());
            }
            let existing = current.iter().find(|entry| entry.2 == binding.modifiers && entry.3 == binding.key);
            let id = if let Some(entry) = existing { entry.0 } else {
                let id = NEXT_GLOBAL_HOTKEY_ID.fetch_add(1, Ordering::Relaxed);
                if unsafe { RegisterHotKey(hwnd.0 as _, id, binding.modifiers | MOD_NOREPEAT, binding.key) } == 0 {
                    let error = std::io::Error::last_os_error();
                    for id in added { unsafe { UnregisterHotKey(hwnd.0 as _, id); } }
                    return Err(format!("Could not register {}: {error}", binding.command));
                }
                added.push(id);
                id
            };
            candidate.push((id, binding.command, binding.modifiers, binding.key));
        }
        for entry in current.iter() {
            if !candidate.iter().any(|next| next.0 == entry.0) { unsafe { UnregisterHotKey(hwnd.0 as _, entry.0); } }
        }
        *current = candidate;
    }
    #[cfg(not(windows))]
    let _ = (app, bindings);
    Ok(())
}

#[cfg(windows)]
fn setup_window_restore_listener(window: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowLongPtrW, GWLP_WNDPROC};
    let _ = MAIN_WINDOW.set(window.clone());
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let prev = SetWindowLongPtrW(hwnd.0 as _, GWLP_WNDPROC, window_subclass_proc as *const () as usize as isize);
            PREV_WNDPROC.store(prev, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let window = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if is_window_active(&window) && main_webview_is_active(&window) {
            focus_webview(&window);
            click_webview(&window);
            let _ = window.app_handle().emit("window-summoned", ());
        }
    });
}

#[tauri::command]
fn set_global_hotkey_enabled(app: tauri::AppHandle, enabled: bool, slide_from_top: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        SLIDE_FROM_TOP_ENABLED.store(slide_from_top, Ordering::SeqCst);
        let _ = (app, enabled);
    }
    #[cfg(not(windows))]
    let _ = (app, enabled, slide_from_top);
    Ok(())
}

#[tauri::command]
fn start_terminal(app: tauri::AppHandle, state: State<TerminalState>, session_id: SessionId, cols: u16, rows: u16, launch: Option<TerminalLaunch>) -> Result<String, String> {
    valid_session_id(&session_id)?;
    let size = pty_size(cols, rows)?;
    if state.0.lock().map_err(|_| "terminal state is unavailable")?.contains_key(&session_id) {
        return Err("terminal session already exists".into());
    }

    let launch = launch.unwrap_or_default();
    valid_working_directory(launch.cwd.as_deref())?;
    let fallback_shell = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
    let requested_shell = launch.command.map(OsString::from);
    let (conpty_session, shell) = match spawn_terminal(&app, requested_shell.as_deref().unwrap_or(&fallback_shell), &launch.args, launch.cwd.as_deref(), size) {
        Ok(session) => (session, requested_shell.unwrap_or(fallback_shell)),
        Err(error) => return Err(error),
    };
    let shell_name = Path::new(&shell).file_name().and_then(|name| name.to_str()).unwrap_or("cmd.exe").to_owned();
    let conpty_oxide::blocking::SessionParts { mut child, output: mut reader, input: mut writer, controller, .. } = conpty_session.into_parts();
    let generation = NEXT_SESSION_GENERATION.fetch_add(1, Ordering::Relaxed);
    let (input_sender, input_receiver) = mpsc::channel::<Vec<u8>>();
    let (output_ack_sender, output_ack_receiver) = mpsc::sync_channel::<()>(1);
    {
        let mut sessions = state.0.lock().map_err(|_| "terminal state is unavailable")?;
        if sessions.contains_key(&session_id) {
            let _ = child.kill();
            return Err("terminal session already exists".into());
        }
        sessions.insert(session_id.clone(), TerminalSession { child, input: input_sender, output_ack: output_ack_sender, controller, generation });
    }
    thread::spawn(move || {
        while let Ok(input) = input_receiver.recv() {
            if writer.write_all(&input).and_then(|_| writer.flush()).is_err() {
                break;
            }
        }
    });
    let (output_sender, output_receiver) = mpsc::sync_channel::<Vec<u8>>(8);
    thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(count) = reader.read(&mut buffer) {
            if count == 0 {
                break;
            }
            if output_sender.send(buffer[..count].to_vec()).is_err() {
                break;
            }
        }
    });
    let reader_session_id = session_id.clone();
    let reader_generation = generation;
    thread::spawn(move || {
        let mut output = Vec::with_capacity(32 * 1024);
        while let Ok(chunk) = output_receiver.recv() {
            output.extend(chunk);
            let deadline = Instant::now() + Duration::from_millis(16);
            while output.len() < 32 * 1024 {
                match output_receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(chunk) => output.extend(chunk),
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            if Instant::now() < deadline {
                thread::sleep(deadline.saturating_duration_since(Instant::now()));
            }
            if app.emit("terminal-output", TerminalOutput { session_id: reader_session_id.clone(), data: std::mem::take(&mut output) }).is_err() || output_ack_receiver.recv().is_err() {
                break;
            }
        }
        let mut exited = false;
        if let Ok(mut sessions) = app.state::<TerminalState>().0.lock() {
            if sessions.get(&reader_session_id).map(|session| session.generation) == Some(reader_generation) {
                sessions.remove(&reader_session_id);
                exited = true;
            }
        }
        if exited {
            let _ = app.emit("terminal-exit", TerminalExit { session_id: reader_session_id });
        }
    });
    Ok(shell_name)
}

#[tauri::command]
fn write_terminal(state: State<TerminalState>, session_id: SessionId, input: String) -> Result<(), String> {
    valid_session_id(&session_id)?;
    let sender = state.0.lock().map_err(|_| "terminal state is unavailable")?
        .get(&session_id).ok_or("terminal is not running")?.input.clone();
    sender.send(input.into_bytes()).map_err(|_| "terminal is not running".into())
}

#[tauri::command]
fn resize_terminal(state: State<TerminalState>, session_id: SessionId, cols: u16, rows: u16) -> Result<(), String> {
    valid_session_id(&session_id)?;
    let size = pty_size(cols, rows)?;
    let mut sessions = state.0.lock().map_err(|_| "terminal state is unavailable")?;
    let session = sessions.get_mut(&session_id).ok_or("terminal is not running")?;
    session.controller.resize(size).map_err(|error| error.to_string())
}

#[tauri::command]
fn active_terminal_process(state: State<TerminalState>, session_id: SessionId) -> Result<ProcessContext, String> {
    valid_session_id(&session_id)?;
    let process_id = state.0.lock().map_err(|_| "terminal state is unavailable")?
        .get(&session_id).ok_or("terminal is not running")?.child.id();
    Ok(child_process_context(process_id))
}

#[tauri::command]
fn close_terminal(state: State<TerminalState>, session_id: SessionId) -> Result<(), String> {
    valid_session_id(&session_id)?;
    let session = state.0.lock().map_err(|_| "terminal state is unavailable")?.remove(&session_id);
    if let Some(mut session) = session {
        let _ = session.child.kill();
    }
    Ok(())
}

#[tauri::command]
fn confirm_close_with_sessions(app: tauri::AppHandle) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO,
        };

        let text: Vec<u16> = "Open terminal sessions will be closed.\n\nClose Scanline Term?\0".encode_utf16().collect();
        let title: Vec<u16> = "Scanline Term\0".encode_utf16().collect();
        let hwnd = app.get_webview_window("main").and_then(|window| window.hwnd().ok()).map(|hwnd| hwnd.0 as _).unwrap_or(std::ptr::null_mut());
        unsafe { MessageBoxW(hwnd, text.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES }
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        true
    }
}

fn main() {
    #[cfg(windows)]
    browser_texture_stream::enable_webview2_feature();
    let cwd = std::env::current_dir().unwrap_or_default();
    let (launch, _) = launch_request(&std::env::args().collect::<Vec<_>>(), &cwd.to_string_lossy());
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(TerminalState::default())
        .manage(browser::BrowserState::default())
        .manage(browser_keymap::BrowserKeymapState::default())
        .manage(codex::CodexState::default())
        .manage(mcp::McpState::default())
        .manage(LaunchState(launch))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let icon = Image::from_bytes(include_bytes!("../icons/32x32 - Copy.png"))?;
            let window = app.get_webview_window("main").ok_or("main window is unavailable")?;
            window.set_icon(icon)?;
            #[cfg(windows)]
            {
                let app_handle = app.handle().clone();
                window.on_window_event(move |event| {
                    if matches!(event, tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_)) {
                        browser::refresh_native_browser_bounds(&app_handle);
                    }
                });
            }
            #[cfg(windows)]
            setup_window_restore_listener(&window);
            window_state::WindowState::setup(app.handle())?;
            caps_hook::setup(app.handle(), &window);
            #[cfg(all(windows, debug_assertions))]
            automation_probe::setup(app.handle(), &window);
            let lua_automation = lua_automation::LuaAutomation::new(app.handle().clone(), &window)
                .unwrap_or_else(|error| {
                    eprintln!("Lua automation unavailable: {error}");
                    lua_automation::LuaAutomation::unavailable(error)
                });
            app.manage(lua_automation);
            Ok(())
        })
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            let (launch, launch_in_tab) = launch_request(&args, &cwd);
            match launch { LaunchRequest::Browser { .. } => { let _ = app.emit("browser-launch", launch); }, LaunchRequest::Terminal { command, args, cwd, preset } if launch_in_tab => { let _ = app.emit("terminal-launch", TerminalLaunch { command, args, cwd, preset }); }, _ => {} }
            if let Some(window) = app.get_webview_window("main") {
                restore_and_focus_window(&window);
            }
        }))
        .invoke_handler(tauri::generate_handler![browser_keymap::set_browser_keymap, start_terminal, write_terminal, ack_terminal_output, resize_terminal, active_terminal_process, close_terminal, confirm_close_with_sessions, list_monospace_fonts, load_monospace_font, list_available_shells, initial_terminal_launch, operating_system, set_global_hotkey_enabled, set_global_hotkeys, prepare_global_hotkeys, commit_global_hotkeys, abort_global_hotkeys, explorer::set_explorer_integration, window_state::restore_window_state, caps_hook::caps_policy_ack, caps_hook::term_caps_offer, caps_hook::term_caps_ack, caps_hook::term_caps_revoke, lua_automation::lua_automation_start, lua_automation::lua_automation_update, lua_automation::lua_automation_status, lua_automation::lua_automation_reload, lua_automation::lua_automation_prepare_reload, lua_automation::lua_automation_commit_reload, lua_automation::lua_automation_abort_reload, lua_automation::load_managed_settings, lua_automation::save_managed_settings, browser::create_browser, browser::navigate_browser, browser::open_browser_address, browser::browser_history, browser::browser_devtools, browser::set_active_browser, browser::close_browser, home::load_home_config, home::save_home_config, presets::list_presets, presets::load_preset, presets::save_preset, codex::codex_start, codex::codex_send, codex::codex_stop, mcp::mcp_set_enabled, mcp::mcp_respond,
            #[cfg(windows)] browser_texture_stream::start_browser_texture_stream,
            #[cfg(windows)] browser_texture_stream::stop_browser_texture_stream,
            #[cfg(windows)] browser::browser_texture_stream_available,
            #[cfg(windows)] browser::capture_gallery_browser,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Scanline Term")
        .run(|_app_handle, _event| {
            if matches!(_event, tauri::RunEvent::Exit) {
                #[cfg(windows)]
                browser_texture_stream::stop_all_browser_texture_streams();
                if let (Some(state), Some(window)) = (_app_handle.try_state::<std::sync::Arc<window_state::WindowState>>(), _app_handle.get_webview_window("main")) {
                    state.save_current(&window);
                }
                if let Some(hook) = _app_handle.try_state::<caps_hook::CapsHook>() {
                    hook.stop_accepting();
                }
                if let Some(automation) = _app_handle.try_state::<lua_automation::LuaAutomation>() {
                    automation.shutdown();
                }
                #[cfg(all(windows, debug_assertions))]
                if let Some(probe) = _app_handle.try_state::<automation_probe::Probe>() {
                    probe.shutdown();
                }
                if let Some(hook) = _app_handle.try_state::<caps_hook::CapsHook>() {
                    hook.shutdown();
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{
        process_context, dev_conpty_dir, launch_request, powershell_name, pty_size, summon_hotkey,
        should_animate_window_restore, target_argument, terminal_launch, valid_session_id,
        valid_working_directory, LaunchRequest,
    };
    #[cfg(windows)]
    use super::{is_focus_activation, retain_summon_normal_placement, screen_rect_to_workspace, summon_maximized_placement, summon_target_is_visible, system_font_bytes, workspace_rect_to_screen, SUMMON_NORMAL_PLACEMENT};

    #[test]
    fn powershell_name_resolves_or_falls_back_without_hanging() {
        let non_existent = std::path::Path::new("C:\\definitely_not_a_powershell_executable_path.exe");
        assert_eq!(powershell_name("PowerShell", non_existent), "PowerShell");
    }

    #[test]
    fn uses_win_backquote_for_global_summon() {
        assert_eq!(summon_hotkey(), (0x4008, 0xC0));
    }

    #[cfg(windows)]
    #[test]
    fn maximized_summon_retains_original_normal_placement_across_animation_restarts() {
        use windows_sys::Win32::{
            Foundation::{POINT, RECT},
            UI::WindowsAndMessaging::WINDOWPLACEMENT,
        };

        let placement = |left, top| WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            flags: 0,
            showCmd: 3,
            ptMinPosition: POINT { x: 0, y: 0 },
            ptMaxPosition: POINT { x: 0, y: 0 },
            rcNormalPosition: RECT { left, top, right: left + 800, bottom: top + 600 },
        };
        *SUMMON_NORMAL_PLACEMENT.lock().unwrap_or_else(|error| error.into_inner()) = None;

        let original = retain_summon_normal_placement(placement(120, 80));
        let after_restart = retain_summon_normal_placement(placement(0, 0));
        assert_eq!(original.rcNormalPosition.left, 120);
        assert_eq!(original.rcNormalPosition.top, 80);
        assert_eq!(after_restart.rcNormalPosition.left, 120);
        assert_eq!(after_restart.rcNormalPosition.top, 80);

        *SUMMON_NORMAL_PLACEMENT.lock().unwrap_or_else(|error| error.into_inner()) = None;
    }

    #[cfg(windows)]
    #[test]
    fn maximized_animation_uses_current_screen_bounds_as_restored_workspace_bounds() {
        use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::MONITORINFO};

        let monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT { left: -1920, top: 0, right: 0, bottom: 1080 },
            rcWork: RECT { left: -1840, top: 40, right: 0, bottom: 1080 },
            dwFlags: 0,
        };
        let screen = RECT { left: -1840, top: 40, right: 0, bottom: 1080 };
        let workspace = screen_rect_to_workspace(screen, &monitor);

        assert_eq!(workspace.left, -1920);
        assert_eq!(workspace.top, 0);
        assert_eq!(workspace.right, -80);
        assert_eq!(workspace.bottom, 1040);

        let screen_again = workspace_rect_to_screen(workspace, &monitor);
        assert_eq!(screen_again.left, screen.left);
        assert_eq!(screen_again.top, screen.top);
        assert_eq!(screen_again.right, screen.right);
        assert_eq!(screen_again.bottom, screen.bottom);
        assert!(summon_target_is_visible(screen_again.left, screen_again.top, screen_again.right - screen_again.left, screen_again.bottom - screen_again.top, monitor.rcWork, true));
    }

    #[cfg(windows)]
    #[test]
    fn terminal_summon_rejects_targets_with_only_a_sliver_in_frame() {
        use windows_sys::Win32::Foundation::RECT;

        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        assert!(summon_target_is_visible(-8, -8, 1936, 1066, work, true));
        assert!(!summon_target_is_visible(0, -963, 1456, 999, work, true));
        assert!(summon_target_is_visible(0, -963, 1456, 999, work, false));
        assert!(!summon_target_is_visible(0, -1058, 1936, 1066, work, true));
        assert!(summon_target_is_visible(0, -1058, 1936, 1066, work, false));
    }

    #[cfg(windows)]
    #[test]
    fn maximized_summon_repositions_an_offscreen_normal_placement_before_restore() {
        use windows_sys::Win32::{
            Foundation::{POINT, RECT},
            Graphics::Gdi::MONITORINFO,
            UI::WindowsAndMessaging::{WINDOWPLACEMENT, SW_SHOWMAXIMIZED, WPF_RESTORETOMAXIMIZED},
        };

        let monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
            rcWork: RECT { left: 0, top: 0, right: 1920, bottom: 1040 },
            dwFlags: 0,
        };
        let placement = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            flags: WPF_RESTORETOMAXIMIZED,
            showCmd: 1,
            ptMinPosition: POINT { x: 0, y: 0 },
            ptMaxPosition: POINT { x: 0, y: 0 },
            rcNormalPosition: RECT { left: -8, top: -560, right: 1928, bottom: 506 },
        };

        let restored = summon_maximized_placement(placement, 32, 32, &monitor);

        assert_eq!(restored.showCmd, SW_SHOWMAXIMIZED as u32);
        assert_eq!(restored.flags & WPF_RESTORETOMAXIMIZED, 0);
        assert_eq!(restored.rcNormalPosition.left, 32);
        assert_eq!(restored.rcNormalPosition.top, 32);
        assert_eq!(restored.rcNormalPosition.right, 1968);
        assert_eq!(restored.rcNormalPosition.bottom, 1098);
    }

    #[test]
    fn animates_restore_for_a_summoned_or_hiding_window_only_when_enabled() {
        assert!(should_animate_window_restore(true, false, false));
        assert!(should_animate_window_restore(true, true, true));
        assert!(!should_animate_window_restore(true, true, false));
        assert!(!should_animate_window_restore(false, false, false));
    }

    #[cfg(windows)]
    #[test]
    fn native_focus_click_runs_only_for_window_activation() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{WA_ACTIVE, WA_CLICKACTIVE, WM_ACTIVATE, WM_SETFOCUS};
        assert!(is_focus_activation(WM_ACTIVATE, WA_ACTIVE as usize));
        assert!(is_focus_activation(WM_ACTIVATE, WA_CLICKACTIVE as usize));
        assert!(!is_focus_activation(WM_SETFOCUS, 0));
        assert!(!is_focus_activation(WM_ACTIVATE, 0));
    }

    #[test]
    fn limits_terminal_dimensions() {
        assert!(pty_size(80, 30).is_ok());
        assert!(pty_size(0, 30).is_err());
        assert!(pty_size(80, 151).is_err());
    }

    #[test]
    fn validates_frontend_session_ids() {
        assert!(valid_session_id("5ed6dbb8-3ed9-459a-8aa3-3c7a9e6cb064").is_ok());
        assert!(valid_session_id("not-a-session-id").is_err());
    }

    #[test]
    fn unrelated_process_has_no_child() {
        assert_eq!(process_context(u32::MAX, &[]), super::ProcessContext::default());
    }

    #[test]
    fn process_context_tracks_nested_console_programs_and_selects_the_deepest() {
        let processes = vec![
            (10, 1, "pwsh.exe".into()),
            (20, 10, "Far.exe".into()),
            (30, 10, "background.exe".into()),
            (40, 20, "nvim.exe".into()),
        ];

        assert_eq!(process_context(10, &processes), super::ProcessContext {
            process_name: Some("nvim.exe".into()),
            process_names: vec!["pwsh.exe".into(), "Far.exe".into(), "background.exe".into(), "nvim.exe".into()],
        });
    }

    #[test]
    fn process_context_falls_back_to_the_launched_process_when_it_has_no_children() {
        let processes = vec![(10, 1, "Far.exe".into())];

        assert_eq!(process_context(10, &processes), super::ProcessContext {
            process_name: Some("Far.exe".into()),
            process_names: vec!["Far.exe".into()],
        });
    }

    #[test]
    fn parses_target_argument_preserving_options() {
        let args = vec!["scanline-term".into(), "-T".into(), "-P".into(), "C:\\temp".into(), "pwsh".into()];
        assert_eq!(target_argument(&args), Some("pwsh"));

        let args = vec!["scanline-term".into(), "-P".into(), "C:\\temp".into(), "-T".into()];
        assert_eq!(target_argument(&args), None);

        let args = vec!["scanline-term".into(), "https://example.com".into(), "-T".into()];
        assert_eq!(target_argument(&args), Some("https://example.com"));
    }

    #[test]
    fn routes_browser_and_terminal_launch_requests() {
        let args = vec!["scanline-term".into(), "-T".into(), "-P".into(), "C:\\temp".into(), "https://example.com".into()];
        let (request, in_tab) = launch_request(&args, "C:\\work");
        assert!(!in_tab);
        match request {
            LaunchRequest::Browser { url } => assert_eq!(url, "https://example.com/"),
            _ => panic!("expected browser launch request"),
        }

        let args = vec!["scanline-term".into(), "-T".into(), "-P".into(), "C:\\temp".into(), "pwsh".into()];
        let (request, in_tab) = launch_request(&args, "C:\\work");
        assert!(in_tab);
        match request {
            LaunchRequest::Terminal { command, args, cwd, preset } => {
                assert_eq!(command.as_deref(), Some("pwsh"));
                assert!(args.is_empty());
                assert_eq!(cwd.as_deref(), Some("C:\\temp"));
                assert_eq!(preset, None);
            }
            _ => panic!("expected terminal launch request"),
        }
    }

    #[test]
    fn routes_existing_local_files_to_the_browser() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let test_dir =
            std::env::temp_dir().join(format!("scanline-term-launch-test-{}", timestamp));
        std::fs::create_dir(&test_dir).unwrap();

        for extension in ["htm", "html", "PDF", "txt"] {
            let file = test_dir.join(format!("test.{extension}"));
            std::fs::write(&file, "<h1>test</h1>").unwrap();
            let args = vec!["scanline-term".into(), "-T".into(), file.to_string_lossy().into_owned()];
            let (request, in_tab) = launch_request(&args, "C:\\work");
            assert!(!in_tab);
            match request {
                LaunchRequest::Browser { url } => assert!(url.starts_with("file:///")),
                _ => panic!("expected browser launch request"),
            }

            let args = vec!["scanline-term".into(), url::Url::from_file_path(&file).unwrap().into()];
            let (request, in_tab) = launch_request(&args, "C:\\work");
            assert!(!in_tab);
            assert!(matches!(request, LaunchRequest::Browser { .. }));
        }
        std::fs::remove_dir_all(test_dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn reads_registered_monospace_font_data() {
        assert!(!system_font_bytes("Consolas").unwrap().expect("Consolas must expose SFNT data").is_empty());
    }

    #[test]
    fn parses_terminal_launch_arguments() {
        let args = vec!["scanline-term".into(), "-T".into(), "-P".into(), "C:\\temp".into(), "pwsh".into(), "-NoLogo".into(), "-Command".into(), "Write-Host hello".into(), "-P".into(), "literal".into(), "-T".into()];
        let (launch, in_tab) = terminal_launch(&args, "C:\\work");
        assert_eq!(launch.command.as_deref(), Some("pwsh"));
        assert_eq!(launch.args, ["-NoLogo", "-Command", "Write-Host hello", "-P", "literal", "-T"]);
        assert_eq!(launch.cwd.as_deref(), Some("C:\\temp"));
        assert!(in_tab);
    }

    #[test]
    fn parses_a_quoted_preset_for_terminal_launches_only() {
        let args = vec!["scanline-term".into(), "-T".into(), "--preset".into(), "'DEC VT-100 (1978)'".into(), "pwsh".into()];
        let (launch, in_tab) = terminal_launch(&args, "C:\\work");
        assert_eq!(launch.preset.as_deref(), Some("DEC VT-100 (1978)"));
        assert!(in_tab);

        let args = vec!["scanline-term".into(), "-S".into(), "amber".into(), "https://example.com".into()];
        let (request, in_tab) = launch_request(&args, "C:\\work");
        assert!(matches!(request, LaunchRequest::Browser { .. }));
        assert!(!in_tab);
    }

    #[test]
    fn stops_launch_option_parsing_at_delimiter() {
        let args = vec!["scanline-term".into(), "-T".into(), "--".into(), "pwsh".into(), "-P".into(), "literal".into(), "-T".into()];
        let (launch, in_tab) = terminal_launch(&args, "C:\\work");
        assert_eq!(launch.command.as_deref(), Some("pwsh"));
        assert_eq!(launch.args, ["-P", "literal", "-T"]);
        assert_eq!(launch.cwd, None);
        assert!(in_tab);
    }

    #[test]
    fn treats_a_directory_as_shell_working_directory() {
        let directory = std::env::temp_dir();
        let args = vec!["scanline-term".into(), directory.to_string_lossy().into_owned()];
        let (launch, in_tab) = terminal_launch(&args, "C:\\work");
        assert_eq!(launch.command, None);
        assert_eq!(launch.cwd.as_deref(), directory.to_str());
        assert!(!in_tab);
    }

    #[test]
    fn rejects_a_missing_working_directory() {
        assert!(valid_working_directory(Some("C:\\definitely-missing-scanline-term-directory")).is_err());
    }

    #[test]
    fn resolves_relative_working_directory_against_caller_cwd() {
        let args = vec!["scanline-term".into(), "-T".into(), "-P".into(), ".".into(), "hx.exe".into(), "myfile".into()];
        let (launch, in_tab) = terminal_launch(&args, "C:\\work");
        assert_eq!(launch.command.as_deref(), Some("hx.exe"));
        assert_eq!(launch.args, ["myfile"]);
        assert_eq!(launch.cwd.as_deref(), Some("C:\\work"));
        assert!(in_tab);

        let args = vec!["scanline-term".into(), "-T".into(), "-P".into(), "subfolder".into(), "pwsh".into()];
        let (launch, in_tab) = terminal_launch(&args, "C:\\work");
        let expected = std::path::Path::new("C:\\work").join("subfolder");
        assert_eq!(launch.cwd.as_deref(), expected.to_str());
        assert!(in_tab);
    }

    #[cfg(windows)]
    #[test]
    fn bundled_conpty_streams_win32_input_request() {
        use std::{
            io::{Read, Write},
            sync::mpsc,
            thread,
            time::Duration,
        };

        use conpty_oxide::{blocking::Command, ConPtyBackend, SessionOptions};

        let backend = ConPtyBackend::from_dir(dev_conpty_dir()).unwrap();
        let mut command = Command::new("cmd.exe");
        let session = command.spawn_with(SessionOptions::new().size(pty_size(80, 30).unwrap()).backend(backend)).unwrap();
        let conpty_oxide::blocking::SessionParts { child: _child, output: mut reader, input: mut writer, .. } = session.into_parts();
        writer.write_all(b"echo scanline-conpty\r").unwrap();
        writer.flush().unwrap();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            loop {
                let mut bytes = [0; 1024];
                match reader.read(&mut bytes) {
                    Ok(0) => break,
                    Ok(count) if sender.send(Ok(bytes[..count].to_vec())).is_err() => break,
                    Ok(_) => {}
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        break;
                    }
                }
            }
        });
        let mut output = Vec::new();
        while !String::from_utf8_lossy(&output).contains("scanline-conpty") {
            output.extend(receiver.recv_timeout(Duration::from_secs(5)).unwrap().unwrap());
        }
        let output = String::from_utf8_lossy(&output);
        assert!(output.contains("\x1b[?9001h"));
    }

    #[cfg(windows)]
    #[test]
    fn win32_input_mode_delivers_function_key() {
        use std::{io::{Read, Write}, sync::mpsc, thread, time::Duration};

        use conpty_oxide::{blocking::Command, ConPtyBackend, SessionOptions};

        let backend = ConPtyBackend::from_dir(dev_conpty_dir()).unwrap();
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-Command", "$key=[Console]::ReadKey($true); [Console]::WriteLine($key.Key)"]);
        let session = command.spawn_with(SessionOptions::new().size(pty_size(80, 30).unwrap()).backend(backend)).unwrap();
        let conpty_oxide::blocking::SessionParts { child: _child, output: mut reader, input: mut writer, .. } = session.into_parts();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || loop {
            let mut bytes = [0; 1024];
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(count) if sender.send(Ok(bytes[..count].to_vec())).is_err() => break,
                Ok(_) => {}
                Err(error) => {
                    let _ = sender.send(Err(error));
                    break;
                }
            }
        });
        writer.write_all(b"\x1b[112;59;0;1;0;1_").unwrap();
        writer.flush().unwrap();
        let mut output = Vec::new();
        while !String::from_utf8_lossy(&output).contains("F1") {
            output.extend(receiver.recv_timeout(Duration::from_secs(5)).unwrap().unwrap());
        }
    }

    #[cfg(windows)]
    #[test]
    fn win32_input_mode_delivers_unicode_character() {
        use std::{io::{Read, Write}, sync::mpsc, thread, time::Duration};

        use conpty_oxide::{blocking::Command, ConPtyBackend, SessionOptions};

        let backend = ConPtyBackend::from_dir(dev_conpty_dir()).unwrap();
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-Command", "$key=[Console]::ReadKey($true); [Console]::WriteLine(('CHAR:' + [int]$key.KeyChar))"]);
        let session = command.spawn_with(SessionOptions::new().size(pty_size(80, 30).unwrap()).backend(backend)).unwrap();
        let conpty_oxide::blocking::SessionParts { child: _child, output: mut reader, input: mut writer, .. } = session.into_parts();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || loop {
            let mut bytes = [0; 1024];
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(count) if sender.send(Ok(bytes[..count].to_vec())).is_err() => break,
                Ok(_) => {}
                Err(error) => {
                    let _ = sender.send(Err(error));
                    break;
                }
            }
        });
        writer.write_all(b"\x1b[0;0;233;1;0;1_").unwrap();
        writer.flush().unwrap();
        let mut output = Vec::new();
        while !String::from_utf8_lossy(&output).contains("CHAR:233") {
            output.extend(receiver.recv_timeout(Duration::from_secs(5)).unwrap().unwrap());
        }
    }

    #[cfg(windows)]
    #[test]
    fn win32_input_mode_preserves_repeated_text_in_powershell_readline() {
        use std::{
            io::{Read, Write},
            sync::mpsc,
            thread,
            time::{Duration, Instant},
        };

        use conpty_oxide::{blocking::Command, ConPtyBackend, SessionOptions};

        let backend = ConPtyBackend::from_dir(dev_conpty_dir()).unwrap();
        let mut command = Command::new("powershell.exe");
        command.args(["-NoLogo"]);
        let session = command
            .spawn_with(SessionOptions::new().size(pty_size(120, 30).unwrap()).backend(backend))
            .unwrap();
        let conpty_oxide::blocking::SessionParts {
            child: _child,
            output: mut reader,
            input: mut writer,
            ..
        } = session.into_parts();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || loop {
            let mut bytes = [0; 4096];
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(count) if sender.send(bytes[..count].to_vec()).is_err() => break,
                Ok(_) => {}
                Err(_) => break,
            }
        });

        let mut output = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !String::from_utf8_lossy(&output).contains("\x1b[?9001h") {
            let timeout = deadline.saturating_duration_since(Instant::now());
            assert!(!timeout.is_zero(), "PowerShell did not request Win32 Input Mode");
            output.extend(receiver.recv_timeout(timeout).expect("PowerShell startup timed out"));
        }

        let pattern = "A&&B data/app.db ID=9876543210 AND x=XYZ|";
        let body = format!("{}{}", pattern.repeat(3400 / pattern.len()), &pattern[..3400 % pattern.len()]);
        assert_eq!(body.len(), 3400);
        let command = format!("Write-Output ('__SCANLINE_RESULT__' + '{body}' + '__END__')");
        let expected = format!("__SCANLINE_RESULT__{body}__END__");
        assert!(!command.contains(&expected));
        let mut input = String::new();
        for unit in command.encode_utf16() {
            input.push_str(&format!("\x1b[0;0;{unit};1;0;1_\x1b[0;0;0;0;0;1_"));
        }
        writer.write_all(input.as_bytes()).unwrap();
        writer.flush().unwrap();

        let deadline = Instant::now() + Duration::from_secs(10);
        while !String::from_utf8_lossy(&output).contains("__END__'") {
            let timeout = deadline.saturating_duration_since(Instant::now());
            assert!(!timeout.is_zero(), "PowerShell did not echo the full input line");
            output.extend(receiver.recv_timeout(timeout).expect("PowerShell input echo timed out"));
        }

        writer.write_all(b"\x1b[13;28;13;1;0;1_\x1b[13;28;0;0;0;1_").unwrap();
        writer.flush().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !String::from_utf8_lossy(&output).contains(&expected) {
            let timeout = deadline.saturating_duration_since(Instant::now());
            assert!(!timeout.is_zero(), "PowerShell did not return the exact input text");
            output.extend(receiver.recv_timeout(timeout).expect("PowerShell result timed out"));
        }
    }

    #[cfg(windows)]
    #[test]
    fn ctrl_c_interrupts_a_conpty_child() {
        use std::{io::{Read, Write}, sync::mpsc, thread, time::{Duration, Instant}};

        use conpty_oxide::{blocking::Command, ConPtyBackend, SessionOptions};

        let backend = ConPtyBackend::from_dir(dev_conpty_dir()).unwrap();
        let mut command = Command::new("ping.exe");
        command.args(["-t", "127.0.0.1"]);
        let session = command.spawn_with(SessionOptions::new().size(pty_size(80, 30).unwrap()).backend(backend)).unwrap();
        let conpty_oxide::blocking::SessionParts { mut child, output: mut reader, input: mut writer, .. } = session.into_parts();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || loop {
            let mut bytes = [0; 1024];
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(count) if sender.send(bytes[..count].to_vec()).is_err() => break,
                Ok(_) => {}
                Err(_) => break,
            }
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut output = Vec::new();
        while !String::from_utf8_lossy(&output).contains("TTL=") {
            let timeout = deadline.saturating_duration_since(Instant::now());
            assert!(!timeout.is_zero(), "ping did not produce output before the deadline");
            output.extend(receiver.recv_timeout(timeout).expect("ping output did not arrive before the deadline"));
        }
        writer.write_all(b"\x03").unwrap();
        writer.flush().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(child.try_wait().unwrap().is_some(), "Ctrl-C did not interrupt the ConPTY child");
    }

    #[test]
    fn terminal_output_ack_protocol_buffers_and_coalesces() {
        use std::sync::mpsc;

        let (ack_sender, ack_receiver) = mpsc::sync_channel::<()>(1);
        assert!(ack_sender.try_send(()).is_ok());
        assert!(matches!(ack_sender.try_send(()), Err(mpsc::TrySendError::Full(()))));
        assert!(ack_receiver.recv().is_ok());
        assert!(ack_sender.try_send(()).is_ok());
        drop(ack_receiver);
        assert!(matches!(ack_sender.try_send(()), Err(mpsc::TrySendError::Disconnected(()))));
    }
}

#[tauri::command]
fn ack_terminal_output(state: State<TerminalState>, session_id: SessionId) -> Result<(), String> {
    valid_session_id(&session_id)?;
    let sender = state.0.lock().map_err(|_| "terminal state is unavailable")?
        .get(&session_id).map(|session| session.output_ack.clone());
    if let Some(sender) = sender {
        let _ = sender.try_send(());
    }
    Ok(())
}

// Force rebuild
