//! IExplorerCommand shell extension for ffctx.
//!
//! Provides a two-level, file-type-aware context menu:
//!   转换为 -> suitable output formats
//!
//! Quality is fixed to `closest`.  The root command records the selected
//! item's extension in `GetTitle` (Explorer passes `IShellItemArray` there
//! on the same COM instance that later receives `EnumSubCommands`) and
//! enumerates only targets that make sense for that media kind.
//!
//! Registered under HKCU\Software\Classes\CLSID\{...} and exposed on
//! `*\shell` via `ExplorerCommandHandler`.  This works on the Windows build
//! where static registry cascades do not render.

use std::ffi::{c_void, OsString};
use std::os::windows::process::CommandExt;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::{implement, BOOL, GUID, HRESULT, Interface, PWSTR, Ref, Result as WinResult};
use windows::Win32::Foundation::{E_NOINTERFACE, HMODULE, MAX_PATH, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    IClassFactory, IClassFactory_Impl, IBindCtx,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::{
    IEnumExplorerCommand, IEnumExplorerCommand_Impl,
    IExplorerCommand, IExplorerCommand_Impl, IShellItem, IShellItemArray,
    SIGDN_FILESYSPATH,
};

/// CLSID of our command handler.  Keep in sync with menu.rs and installer.
pub const CLSID_FFCTX_COMMAND: GUID = GUID::from_values(
    0x7d4e8a31,
    0x9c62,
    0x4f1b,
    [0xa3, 0xd8, 0x52, 0x6e, 0x1a, 0x9c, 0x3f, 0x07],
);

static LOCKS: AtomicU32 = AtomicU32::new(0);
static DLL_HANDLE: AtomicU32 = AtomicU32::new(0);

/// Append a diagnostic line beside the loaded DLL, falling back to the
/// historical development log path if the DLL location cannot be determined.
fn log_line(method: &str, detail: &str) {
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let line = format!(
        "[{}] pid={} tid={:?} {} {}\n",
        ts,
        std::process::id(),
        std::thread::current().id(),
        method,
        detail
    );
    let mut paths = Vec::new();
    if let Some(dll) = dll_path() {
        paths.push(dll.with_file_name("ffctx_shell.log"));
    }
    paths.push(PathBuf::from(r"D:\ffmpeg-context-menu-converter\ffctx_shell.log"));
    for path in paths {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
            return;
        }
    }
}

fn dll_path() -> Option<PathBuf> {
    let raw = DLL_HANDLE.load(Ordering::SeqCst);
    if raw == 0 {
        return None;
    }
    let mut buffer = vec![0u16; MAX_PATH as usize * 4];
    let length = unsafe { GetModuleFileNameW(Some(HMODULE(raw as *mut c_void)), &mut buffer) };
    if length == 0 || length as usize >= buffer.len() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buffer[..length as usize])))
}

fn log_hr(method: &str, detail: &str, hr: HRESULT) {
    log_line(method, &format!("{detail} -> hr=0x{:08X}", hr.0 as u32));
}

fn alloc_wide(text: &str) -> WinResult<PWSTR> {
    let mut wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let ptr = wide.as_mut_ptr();
    std::mem::forget(wide);
    Ok(PWSTR(ptr))
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        _punkouter: Ref<'_, windows::core::IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> WinResult<()> {
        log_line("IClassFactory::CreateInstance", &format!("riid={:?}", unsafe { *(riid as *const GUID) }));
        unsafe {
            if riid.is_null() || ppvobject.is_null() {
                log_hr("IClassFactory::CreateInstance", "null args", HRESULT(0x80004003u32 as i32));
                return Err(windows::core::Error::from(HRESULT(0x80004003u32 as i32))); // E_POINTER
            }
            let cmd: IExplorerCommand = CommandNode::root().into();
            let ptr = cmd.into_raw();
            if *(riid as *const GUID) == IExplorerCommand::IID {
                *ppvobject = ptr as *mut c_void;
                log_hr("IClassFactory::CreateInstance", "created IExplorerCommand", S_OK);
                Ok(())
            } else {
                let _ = IExplorerCommand::from_raw(ptr);
                log_hr("IClassFactory::CreateInstance", "unsupported riid", E_NOINTERFACE);
                Err(E_NOINTERFACE.into())
            }
        }
    }

    fn LockServer(&self, flock: BOOL) -> WinResult<()> {
        log_line("IClassFactory::LockServer", &format!("lock={}", flock.as_bool()));
        if flock.as_bool() {
            LOCKS.fetch_add(1, Ordering::SeqCst);
        } else {
            LOCKS.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

/// One node in the command tree.  Leaf nodes invoke a conversion; parent
/// nodes return a flyout of suitable output formats.
#[derive(Clone, Debug)]
enum Kind {
    /// Flyout parent: "转换为".  Has subcommands and is not invocable.
    Root {
        selected_extension: Arc<Mutex<Option<String>>>,
    },
    /// A format leaf.  Quality is fixed to "closest".
    Leaf { format: &'static str, label: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MediaKind {
    Video,
    Audio,
    Image,
}

const VIDEO_FORMATS: &[(&str, &str)] = &[
    ("mp4", "MP4"),
    ("mkv", "MKV"),
    ("webm", "WebM"),
    // Video -> audio: extract the audio track (ffctx adds `-vn`).
    ("mp3", "MP3（提取音频）"),
    ("m4a", "M4A（提取音频）"),
    ("flac", "FLAC（提取音频）"),
    ("wav", "WAV（提取音频）"),
    ("ogg", "OGG（提取音频）"),
];

const AUDIO_FORMATS: &[(&str, &str)] = &[
    ("mp3", "MP3"),
    ("m4a", "M4A"),
    ("flac", "FLAC"),
    ("wav", "WAV"),
    ("ogg", "OGG"),
];

const IMAGE_FORMATS: &[(&str, &str)] = &[
    ("jpg", "JPG"),
    ("jpeg", "JPEG"),
    ("png", "PNG"),
    ("webp", "WEBP"),
];

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "wmv", "flv", "mpg", "mpeg",
    "ts", "mts", "m2ts", "3gp", "ogv",
];

const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "aac", "flac", "wav", "ogg", "oga", "opus", "wma", "aiff",
    "aif", "alac", "ape", "mid", "midi",
];

const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "bmp", "gif", "tif", "tiff", "ico", "heic",
    "heif", "avif", "svg", "raw", "cr2", "nef",
];

fn media_kind(extension: &str) -> Option<MediaKind> {
    let extension = extension.trim_start_matches('.').to_ascii_lowercase();
    if VIDEO_EXTENSIONS.contains(&extension.as_str()) {
        Some(MediaKind::Video)
    } else if AUDIO_EXTENSIONS.contains(&extension.as_str()) {
        Some(MediaKind::Audio)
    } else if IMAGE_EXTENSIONS.contains(&extension.as_str()) {
        Some(MediaKind::Image)
    } else {
        None
    }
}

fn formats_for(kind: MediaKind) -> &'static [(&'static str, &'static str)] {
    match kind {
        MediaKind::Video => VIDEO_FORMATS,
        MediaKind::Audio => AUDIO_FORMATS,
        MediaKind::Image => IMAGE_FORMATS,
    }
}

fn first_selected_extension(array: &Ref<'_, IShellItemArray>) -> Option<String> {
    let binding = array.as_ref();
    let array = binding.as_ref()?;
    let count = unsafe { array.GetCount().ok()? };
    if count == 0 {
        return None;
    }
    let item: IShellItem = unsafe { array.GetItemAt(0).ok()? };
    let display = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH).ok()? };
    let path = unsafe { display.to_string().unwrap_or_default() };
    let extension = PathBuf::from(path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if extension.is_empty() {
        None
    } else {
        Some(extension)
    }
}

#[implement(IExplorerCommand)]
struct CommandNode {
    kind: Kind,
}

impl CommandNode {
    fn root() -> Self {
        Self {
            kind: Kind::Root {
                selected_extension: Arc::new(Mutex::new(None)),
            },
        }
    }

    fn leaf(format: &'static str, label: &'static str) -> Self {
        Self {
            kind: Kind::Leaf { format, label },
        }
    }

}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn registry_string(path: &str, value: &str) -> Option<String> {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_VALUE_TYPE, REG_SZ,
    };
    let mut key = HKEY::default();
    let path = wide_string(path);
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, windows::core::PCWSTR(path.as_ptr()), Some(0), KEY_READ, &mut key).is_err() {
            return None;
        }
        let mut value_name = wide_string(value);
        let mut kind = REG_VALUE_TYPE(0);
        let mut size = 0u32;
        if RegQueryValueExW(
            key,
            windows::core::PCWSTR(value_name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        )
        .is_err()
            || kind != REG_SZ
            || size == 0
        {
            let _ = RegCloseKey(key);
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        let result = RegQueryValueExW(
            key,
            windows::core::PCWSTR(value_name.as_mut_ptr()),
            None,
            None,
            Some(bytes.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if result.is_err() {
            return None;
        }
        let units = size as usize / 2;
        if units == 0 {
            return None;
        }
        let words: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .collect();
        Some(OsString::from_wide(&words[..units.min(words.len())]).to_string_lossy().into_owned())
    }
}

fn registered_dll_path() -> Option<PathBuf> {
    registry_string(
        r"Software\Classes\CLSID\{7d4e8a31-9c62-4f1b-a3d8-526e1a9c3f07}\InprocServer32",
        "",
    )
        .map(PathBuf::from)
        .filter(|path| path.is_file())
}

fn exe_path() -> PathBuf {
    // The shell extension runs inside explorer.exe, so current_exe() is not
    // our CLI.  Use this DLL's own module path first, then the COM registry,
    // and only then the historical development directory.
    let install_dir = dll_path()
        .and_then(|path| path.parent().map(|parent| parent.to_path_buf()))
        .or_else(|| registered_dll_path().and_then(|path| path.parent().map(|parent| parent.to_path_buf())))
        .unwrap_or_else(|| PathBuf::from(r"D:\ffmpeg-context-menu-converter"));
    let marker = install_dir.join("ffctx-exe-path.txt");
    let from_marker = std::fs::read_to_string(&marker)
        .ok()
        .map(|text| PathBuf::from(text.trim()))
        .filter(|path| path.is_file());
    from_marker.unwrap_or_else(|| install_dir.join("ffctx-v1.0.0.exe"))
}

fn command_display(command: &std::process::Command) -> String {
    let mut parts = vec![command.get_program().to_string_lossy().into_owned()];
    parts.extend(command.get_args().map(|arg| arg.to_string_lossy().into_owned()));
    parts
        .into_iter()
        .map(|part| {
            if part.contains(' ') {
                format!("\"{part}\"")
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl IExplorerCommand_Impl for CommandNode_Impl {
    fn GetTitle(&self, psiitemarray: Ref<'_, IShellItemArray>) -> WinResult<PWSTR> {
        if let Kind::Root { selected_extension } = &self.kind {
            // Explorer calls GetTitle on the same root instance that later
            // receives EnumSubCommands, and this is the first method where
            // it passes the selected IShellItemArray.
            if let Some(extension) = first_selected_extension(&psiitemarray) {
                log_line(
                    "IExplorerCommand::GetTitle",
                    &format!("cached selected extension={extension}"),
                );
                if let Ok(mut cache) = selected_extension.lock() {
                    *cache = Some(extension);
                }
            }
        }
        log_line("IExplorerCommand::GetTitle", &format!("kind={:?} has_array={}", self.kind, psiitemarray.is_some()));
        let title = match &self.kind {
            Kind::Root { .. } => "转换为",
            Kind::Leaf { label, .. } => *label,
        };
        alloc_wide(title)
    }

    fn GetIcon(&self, _psiitemarray: Ref<'_, IShellItemArray>) -> WinResult<PWSTR> {
        log_line("IExplorerCommand::GetIcon", &format!("kind={:?}", self.kind));
        // Returning an empty string lets Explorer choose no icon.
        alloc_wide("")
    }

    fn GetToolTip(&self, _psiitemarray: Ref<'_, IShellItemArray>) -> WinResult<PWSTR> {
        log_line("IExplorerCommand::GetToolTip", &format!("kind={:?}", self.kind));
        alloc_wide("使用 ffctx 转换音视频格式")
    }

    fn GetCanonicalName(&self) -> WinResult<GUID> {
        log_line("IExplorerCommand::GetCanonicalName", &format!("kind={:?}", self.kind));
        Ok(match &self.kind {
            Kind::Root { .. } => GUID::from_values(
                0x7d4e8a31, 0x9c62, 0x4f1b, [0xa3, 0xd8, 0x52, 0x6e, 0x1a, 0x9c, 0x3f, 0x08],
            ),
            Kind::Leaf { .. } => GUID::from_values(
                0x7d4e8a31, 0x9c62, 0x4f1b, [0xa3, 0xd8, 0x52, 0x6e, 0x1a, 0x9c, 0x3f, 0x10],
            ),
        })
    }

    fn GetState(
        &self,
        _psiitemarray: Ref<'_, IShellItemArray>,
        _foktobeslow: BOOL,
    ) -> WinResult<u32> {
        log_line("IExplorerCommand::GetState", &format!("kind={:?} ok_to_be_slow={}", self.kind, _foktobeslow.as_bool()));
        // ECS_ENABLED = 0; available even with no selection for parents.
        Ok(0)
    }

    fn Invoke(
        &self,
        psiitemarray: Ref<'_, IShellItemArray>,
        _pbc: Ref<'_, IBindCtx>,
    ) -> WinResult<()> {
        log_line("IExplorerCommand::Invoke", &format!("kind={:?} has_array={}", self.kind, psiitemarray.is_some()));
        let format = match &self.kind {
            Kind::Leaf { format, .. } => *format,
            // Parent flyout is not invocable.
            Kind::Root { .. } => return Ok(()),
        };
        let quality = "closest";
        let binding = psiitemarray.as_ref();
        let Some(array) = binding.as_ref() else {
            log_line("IExplorerCommand::Invoke", "null IShellItemArray");
            return Err(windows::core::Error::from(HRESULT(0x80004003u32 as i32)));
        };
        let count = unsafe { array.GetCount()? };
        let exe = exe_path();
        log_line(
            "IExplorerCommand::Invoke",
            &format!("item_count={count} exe={} exe_exists={}", exe.display(), exe.is_file()),
        );
        for index in 0..count {
            let item = match unsafe { array.GetItemAt(index) } {
                Ok(item) => item,
                Err(error) => {
                    log_line("IExplorerCommand::Invoke", &format!("GetItemAt({index}) failed: {error:?}"));
                    return Err(error);
                }
            };
            let path = unsafe {
                match item.GetDisplayName(SIGDN_FILESYSPATH) {
                    Ok(display) => PathBuf::from(display.to_string().unwrap_or_default()),
                    Err(error) => {
                        log_line("IExplorerCommand::Invoke", &format!("GetDisplayName({index}) failed: {error:?}"));
                        return Err(error);
                    }
                }
            };
            log_line(
                "IExplorerCommand::Invoke",
                &format!("source[{index}]={} exists={}", path.display(), path.is_file()),
            );
            let mut command = std::process::Command::new(&exe);
            // Explorer is a GUI process; suppress any console inherited by
            // the CLI so no black window flashes on the context-menu click.
            // CREATE_NO_WINDOW still lets the child inherit stdio handles and
            // console environment, so paths and output handling are unchanged.
            command.creation_flags(CREATE_NO_WINDOW.0);            command
                .arg("convert")
                .arg("--%")
                .arg(&path)
                .arg(format)
                .arg(quality);
            log_line(
                "IExplorerCommand::Invoke",
                &format!("spawning[{index}]={}", command_display(&command)),
            );
            match command.spawn() {
                Ok(child) => log_line(
                    "IExplorerCommand::Invoke",
                    &format!("spawn[{index}] succeeded pid={}", child.id()),
                ),
                Err(error) => {
                    let code = error.raw_os_error().unwrap_or(0);
                    log_line(
                        "IExplorerCommand::Invoke",
                        &format!("spawn[{index}] FAILED error={error} os_error={code}"),
                    );
                    return Err(error.into());
                }
            }
        }
        Ok(())
    }

    fn GetFlags(&self) -> WinResult<u32> {
        // ECF_HASSUBCOMMANDS (0x1) is REQUIRED for Explorer to call
        // EnumSubCommands.  Without it Explorer treats the command as a leaf
        // and calls Invoke directly (confirmed by ffctx_shell.log).
        let flags = match &self.kind {
            Kind::Root { .. } => 0x1u32, // ECF_HASSUBCOMMANDS
            Kind::Leaf { .. } => 0u32,
        };
        log_line("IExplorerCommand::GetFlags", &format!("kind={:?} -> 0x{flags:X}", self.kind));
        Ok(flags)
    }

    fn EnumSubCommands(&self) -> WinResult<IEnumExplorerCommand> {
        log_line("IExplorerCommand::EnumSubCommands", &format!("kind={:?}", self.kind));
        let commands: Vec<IExplorerCommand> = match &self.kind {
            // Two-level menu: root enumerates only format leaves suitable
            // for the selected file type.  Quality is fixed to "closest".
            Kind::Root { selected_extension } => {
                let extension = selected_extension
                    .lock()
                    .ok()
                    .and_then(|value| value.clone())
                    .unwrap_or_default();
                match media_kind(&extension) {
                    Some(kind) => {
                        log_line(
                            "IExplorerCommand::EnumSubCommands",
                            &format!("extension={extension:?} media_kind={kind:?}"),
                        );
                        formats_for(kind)
                            .iter()
                            .map(|(format, label)| CommandNode::leaf(format, label).into())
                            .collect()
                    }
                    None => {
                        log_line(
                            "IExplorerCommand::EnumSubCommands",
                            &format!("unsupported or unknown extension={extension:?}"),
                        );
                        Vec::new()
                    }
                }
            }
            Kind::Leaf { .. } => Vec::new(),
        };
        log_line("IExplorerCommand::EnumSubCommands", &format!("returning {} children", commands.len()));
        Ok(CommandEnum::new(commands).into())
    }
}

#[implement(IEnumExplorerCommand)]
struct CommandEnum {
    commands: Vec<IExplorerCommand>,
    position: Mutex<usize>,
}

impl CommandEnum {
    fn new(commands: Vec<IExplorerCommand>) -> Self {
        Self {
            commands,
            position: Mutex::new(0),
        }
    }
}

impl IEnumExplorerCommand_Impl for CommandEnum_Impl {
    fn Next(
        &self,
        celt: u32,
        puicommand: *mut Option<IExplorerCommand>,
        pceltfetched: *mut u32,
    ) -> HRESULT {
        log_line("IEnumExplorerCommand::Next", &format!("celt={celt} out_null={}", puicommand.is_null()));
        unsafe {
            if puicommand.is_null() {
                log_hr("IEnumExplorerCommand::Next", "null out", HRESULT(0x80004003u32 as i32));
                return HRESULT(0x80004003u32 as i32);
            }
            let mut fetched = 0u32;
            // Always clear the caller's out slot first.  Explorer reuses the
            // same slot across Next(celt=1) calls; leaving a stale pointer in
            // it makes the last object appear over and over.
            *puicommand = None;
            let mut pos = match self.position.lock() {
                Ok(guard) => guard,
                Err(_) => return HRESULT(0x80004005u32 as i32),
            };
            while fetched < celt && *pos < self.commands.len() {
                let cmd = self.commands[*pos].clone();
                *puicommand.add(fetched as usize) = Some(cmd);
                *pos += 1;
                fetched += 1;
            }
            if !pceltfetched.is_null() {
                *pceltfetched = fetched;
            }
            let hr = if fetched < celt { S_FALSE } else { S_OK };
            log_line(
                "IEnumExplorerCommand::Next",
                &format!("pos={} fetched={celt}->{} hr=0x{:08X}", *pos, fetched, hr.0 as u32),
            );
            hr
        }
    }

    fn Skip(&self, celt: u32) -> WinResult<()> {
        log_line("IEnumExplorerCommand::Skip", &format!("celt={celt}"));
        let mut pos = self.position.lock().map_err(|_| windows::core::Error::from(HRESULT(0x80004005u32 as i32)))?;
        *pos = (*pos + celt as usize).min(self.commands.len());
        Ok(())
    }

    fn Reset(&self) -> WinResult<()> {
        log_line("IEnumExplorerCommand::Reset", "reset");
        let mut pos = self.position.lock().map_err(|_| windows::core::Error::from(HRESULT(0x80004005u32 as i32)))?;
        *pos = 0;
        Ok(())
    }

    fn Clone(&self) -> WinResult<IEnumExplorerCommand> {
        log_line("IEnumExplorerCommand::Clone", &format!("commands={}", self.commands.len()));
        Ok(CommandEnum::new(self.commands.clone()).into())
    }
}

#[no_mangle]
pub extern "system" fn DllMain(
    hinst: windows::Win32::Foundation::HINSTANCE,
    reason: u32,
    _reserved: *mut c_void,
) -> BOOL {
    // DLL_PROCESS_ATTACH = 1, DETACH = 0
    if reason == 1 {
        DLL_HANDLE.store(hinst.0 as u32, Ordering::SeqCst);
    }
    BOOL(1)
}

#[no_mangle]
pub extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    unsafe {
        log_line("DllGetClassObject", &format!("rclsid={:?} riid={:?}", *(rclsid as *const GUID), *(riid as *const GUID)));
        if rclsid.is_null() || riid.is_null() || ppv.is_null() {
            log_hr("DllGetClassObject", "null args", HRESULT(0x80004003u32 as i32));
            return HRESULT(0x80004003u32 as i32);
        }
        if *rclsid != CLSID_FFCTX_COMMAND {
            return HRESULT(0x80040111u32 as i32); // CLASS_E_CLASSNOTAVAILABLE
        }
        let factory: IClassFactory = Factory.into();
        let ptr = factory.into_raw();
        if *(riid as *const GUID) == IClassFactory::IID || *(riid as *const GUID) == GUID::zeroed() {
            *ppv = ptr as *mut c_void;
            log_hr("DllGetClassObject", "returned IClassFactory", S_OK);
            S_OK
        } else {
            let _ = IClassFactory::from_raw(ptr);
            log_hr("DllGetClassObject", "unsupported riid", E_NOINTERFACE);
            E_NOINTERFACE
        }
    }
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    let locks = LOCKS.load(Ordering::SeqCst);
    log_line("DllCanUnloadNow", &format!("locks={locks}"));
    if locks == 0 {
        S_OK
    } else {
        S_FALSE
    }
}
