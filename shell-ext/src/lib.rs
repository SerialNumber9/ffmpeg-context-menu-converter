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

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::{implement, BOOL, GUID, HRESULT, Interface, PWSTR, Ref, Result as WinResult};
use windows::Win32::Foundation::{E_NOINTERFACE, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    IClassFactory, IClassFactory_Impl, IBindCtx,
};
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

/// Append a diagnostic line to D:\ffmpeg-context-menu-converter\ffctx_shell.log.
/// Every COM entry point logs so we can see exactly what Explorer calls.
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
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(r"D:\ffmpeg-context-menu-converter\ffctx_shell.log")
    {
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    }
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

fn exe_path() -> PathBuf {
    // This DLL runs inside explorer.exe, so current_exe() is Explorer — not
    // our CLI.  The installer writes ffctx-exe-path.txt beside this DLL;
    // prefer it over the legacy hard-coded development directory.
    let fallback = || {
        std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|parent| parent.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from(r"D:\ffmpeg-context-menu-converter"))
            .join("ffctx-v1.0.0.exe")
    };
    let dll = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|parent| parent.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from(r"D:\ffmpeg-context-menu-converter"));
    let marker = dll.join("ffctx-exe-path.txt");
    match std::fs::read_to_string(&marker) {
        Ok(text) if !text.trim().is_empty() => PathBuf::from(text.trim()),
        _ => fallback(),
    }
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
        let array = psiitemarray.ok()?;
        let count = unsafe { array.GetCount()? };
        let exe = exe_path();
        for index in 0..count {
            let item = unsafe { array.GetItemAt(index)? };
            let path = unsafe {
                let display = item.GetDisplayName(windows::Win32::UI::Shell::SIGDN_FILESYSPATH)?;
                let text = display.to_string().unwrap_or_default();
                PathBuf::from(text)
            };
            let mut command = std::process::Command::new(&exe);
            command
                .arg("convert")
                .arg("--%")
                .arg(&path)
                .arg(format)
                .arg(quality);
            let _ = command.spawn();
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
    _hinst: windows::Win32::Foundation::HINSTANCE,
    reason: u32,
    _reserved: *mut c_void,
) -> BOOL {
    // DLL_PROCESS_ATTACH = 1, DETACH = 0
    let _ = reason;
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
