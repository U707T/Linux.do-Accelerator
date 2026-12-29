// Archived from src/gui.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 3, target: use_declaration) =====
#[cfg(target_os = "macos")]
use std::sync::atomic::AtomicUsize;
// ===== removed (original line 10, target: use_declaration) =====
#[cfg(target_os = "linux")]
use std::{fs::OpenOptions, io::Write};
// ===== removed (original line 55, target: function_item) =====
#[cfg(target_os = "linux")]
fn use_native_wayland_frame() -> bool {
    // Always use the custom title bar on Linux so the in-window controls —
    // including the dedicated minimize-to-tray (↧) button — are available on
    // Wayland as well. Previously Wayland fell back to the native frame, which
    // has no tray button. Set LINUXDO_NATIVE_FRAME=1 to opt back into the
    // native Wayland frame.
    std::env::var_os("LINUXDO_NATIVE_FRAME").is_some()
}
// ===== removed (original line 82, target: let_declaration) =====
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let restored_window_position: Option<egui::Pos2> = read_saved_window_position(&config_path);
// ===== removed (original line 104, target: field_initializer) =====
        #[cfg(target_os = "linux")]
        event_loop_builder: linux_event_loop_builder(),
// ===== removed (original line 129, target: function_item) =====
#[cfg(target_os = "linux")]
fn linux_event_loop_builder() -> Option<eframe::EventLoopBuilderHook> {
    let has_x11 = std::env::var("DISPLAY")
        .map(|display| !display.is_empty())
        .unwrap_or(false);
    if !has_x11 || std::env::var_os("LINUXDO_WAYLAND").is_some() {
        return None;
    }

    Some(Box::new(|event_loop_builder| {
        use winit::platform::x11::EventLoopBuilderExtX11;
        event_loop_builder.with_x11();
    }))
}
// ===== removed (original line 144, target: function_item) =====
#[cfg(target_os = "linux")]
pub fn run_tray_shell(config_path: PathBuf, _ready_file: Option<PathBuf>) -> Result<()> {
    use ksni::blocking::TrayMethods;

    enum LinuxTrayShellCommand {
        Restore(&'static str),
        Quit(&'static str),
    }

    struct LinuxTrayShell {
        command_tx: mpsc::Sender<LinuxTrayShellCommand>,
        icon: ksni::Icon,
    }

    impl LinuxTrayShell {
        fn send_command(&self, command: LinuxTrayShellCommand) {
            let _ = self.command_tx.send(command);
        }
    }

    impl ksni::Tray for LinuxTrayShell {
        fn id(&self) -> String {
            "linuxdo-accelerator-tray-shell".into()
        }

        fn title(&self) -> String {
            APP_WINDOW_TITLE.into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            vec![self.icon.clone()]
        }

        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                title: APP_WINDOW_TITLE.into(),
                icon_pixmap: vec![self.icon.clone()],
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            self.send_command(LinuxTrayShellCommand::Restore(
                "tray-shell restore activated",
            ));
        }

        fn secondary_activate(&mut self, _x: i32, _y: i32) {
            self.send_command(LinuxTrayShellCommand::Restore(
                "tray-shell restore secondary activated",
            ));
        }

        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            use ksni::menu::{MenuItem as KsniMenuItem, StandardItem};

            vec![
                StandardItem {
                    label: "打开窗口".into(),
                    activate: Box::new(|tray: &mut Self| {
                        tray.send_command(LinuxTrayShellCommand::Restore(
                            "tray-shell restore menu clicked",
                        ))
                    }),
                    ..Default::default()
                }
                .into(),
                KsniMenuItem::Separator,
                StandardItem {
                    label: "退出程序".into(),
                    activate: Box::new(|tray: &mut Self| {
                        tray.send_command(LinuxTrayShellCommand::Quit(
                            "tray-shell quit menu clicked",
                        ))
                    }),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    log_linux_tray_event(&format!(
        "tray-shell start config={}",
        config_path.display()
    ));

    // Single-instance guard: if another tray-shell is already showing an icon,
    // exit instead of adding a duplicate. Each minimize spawns a tray-shell and
    // there is otherwise nothing capping how many run at once, so repeated
    // minimize/restore cycles can leave several live icons (each restoring its
    // own window). Fail-open: any read/parse failure falls through and shows the
    // icon, so this can never break minimize-to-tray.
    let tray_lock_path = std::env::temp_dir().join("linuxdo-accelerator-tray-shell.pid");
    if let Ok(content) = std::fs::read_to_string(&tray_lock_path) {
        if let Ok(existing_pid) = content.trim().parse::<u32>() {
            if existing_pid != std::process::id() && linux_tray_shell_pid_alive(existing_pid) {
                log_linux_tray_event(&format!(
                    "another tray-shell (pid {existing_pid}) is already running; exiting to avoid a duplicate icon"
                ));
                return Ok(());
            }
        }
    }
    let _ = std::fs::write(&tray_lock_path, std::process::id().to_string());

    let (command_tx, command_rx) = mpsc::channel();
    let tray_lease_stop = spawn_ui_lease_heartbeat(config_path.clone());
    let tray = LinuxTrayShell {
        command_tx,
        icon: linux_tray_icon_pixmap(),
    };
    let _tray_handle = tray.spawn().context("failed to create Linux tray icon")?;
    log_linux_tray_event("tray-shell icon visible");

    let restore_error = match command_rx.recv() {
        Ok(LinuxTrayShellCommand::Restore(source)) => {
            log_linux_tray_event(source);
            tray_lease_stop.store(true, Ordering::Relaxed);
            match spawn_ui_process(&config_path) {
                Ok(()) => None,
                Err(error) => {
                    log_linux_tray_event(&format!("tray-shell restore failed: {error:#}"));
                    Some(error)
                }
            }
        }
        Ok(LinuxTrayShellCommand::Quit(source)) => {
            log_linux_tray_event(source);
            tray_lease_stop.store(true, Ordering::Relaxed);
            None
        }
        Err(error) => {
            tray_lease_stop.store(true, Ordering::Relaxed);
            log_linux_tray_event(&format!("Linux tray command channel closed: {error}"));
            None
        }
    };

    // Drop our single-instance lock, then force the process to exit so the
    // tray-shell — and its tray icon — actually goes away after the handoff.
    // ksni's graceful shutdown can block on some desktops, which would otherwise
    // leave the process alive with a lingering, duplicate icon.
    let _ = std::fs::remove_file(&tray_lock_path);
    log_linux_tray_event("tray-shell exit");
    if let Some(error) = restore_error {
        return Err(error);
    }
    std::process::exit(0)
}
// ===== removed (original line 295, target: function_item) =====
#[cfg(target_os = "linux")]
fn linux_tray_shell_pid_alive(pid: u32) -> bool {
    // Confirm the PID belongs to a live linuxdo-accelerator tray-shell (not a
    // recycled PID). /proc/<pid>/cmdline holds the NUL-separated argv.
    std::fs::read_to_string(format!("/proc/{pid}/cmdline"))
        .map(|cmdline| cmdline.contains("linuxdo-accelerator") && cmdline.contains("tray-shell"))
        .unwrap_or(false)
}
// ===== removed (original line 327, target: expression_statement) =====
                #[cfg(target_os = "macos")]
                log_macos_tray_event(&format!(
                    "tray-shell create icon failed at {source}: {error:#}"
                ));
// ===== removed (original line 356, target: expression_statement) =====
            #[cfg(target_os = "macos")]
            {
                tray_icon_builder = tray_icon_builder.with_title("LDO");
            }
// ===== removed (original line 364, target: expression_statement) =====
            #[cfg(target_os = "macos")]
            log_macos_tray_event(&format!("tray-shell icon rect={:?}", tray_icon.rect()));
// ===== removed (original line 416, target: expression_statement) =====
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};

        event_loop_builder.with_activation_policy(ActivationPolicy::Accessory);
    }
// ===== removed (original line 469, target: static_item) =====
#[cfg(target_os = "macos")]
static MACOS_TRAY_CONFIG_PATH: std::sync::OnceLock<std::sync::Mutex<Option<PathBuf>>> =
    std::sync::OnceLock::new();
// ===== removed (original line 473, target: static_item) =====
#[cfg(target_os = "macos")]
static MACOS_TRAY_COMMAND_TX: std::sync::OnceLock<
    std::sync::Mutex<Option<mpsc::Sender<TrayCommand>>>,
> = std::sync::OnceLock::new();
// ===== removed (original line 478, target: static_item) =====
#[cfg(target_os = "macos")]
static MACOS_MAIN_WINDOW_HANDLE: AtomicUsize = AtomicUsize::new(0);
// ===== removed (original line 481, target: struct_item) =====
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct MacosNsPoint {
    x: f64,
    y: f64,
}
// ===== removed (original line 489, target: struct_item) =====
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct MacosNsSize {
    width: f64,
    height: f64,
}
// ===== removed (original line 497, target: struct_item) =====
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct MacosNsRect {
    origin: MacosNsPoint,
    size: MacosNsSize,
}
// ===== removed (original line 505, target: function_item) =====
#[cfg(target_os = "macos")]
pub fn run_tray_shell(config_path: PathBuf, ready_file: Option<PathBuf>) -> Result<()> {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};

    let tray_lock = match macos_acquire_tray_shell_lock(ready_file.as_deref())? {
        Some(lock) => lock,
        None => return Ok(()),
    };
    let heartbeat_config_path = config_path.clone();
    let config_slot = MACOS_TRAY_CONFIG_PATH.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut slot) = config_slot.lock() {
        *slot = Some(config_path);
    }

    let tray_lease_stop = spawn_ui_lease_heartbeat(heartbeat_config_path);

    unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, finishLaunching];

        let status_bar: *mut Object = msg_send![class!(NSStatusBar), systemStatusBar];
        let status_item = macos_create_status_item(status_bar);
        if status_item.is_null() {
            tray_lease_stop.store(true, Ordering::Relaxed);
            bail!("failed to create macOS status item");
        }
        macos_configure_status_item_visibility(status_item);

        let button: *mut Object = msg_send![status_item, button];
        if button.is_null() {
            tray_lease_stop.store(true, Ordering::Relaxed);
            bail!("failed to get macOS status item button");
        }

        let title = macos_nsstring("");
        let fallback_title = macos_nsstring("LDO");
        let tooltip = macos_nsstring("Linux.do Accelerator");
        let _: () = msg_send![button, setTitle: title];
        let _: () = msg_send![button, setToolTip: tooltip];
        let _: () = msg_send![button, setAccessibilityLabel: tooltip];
        let image = macos_create_status_logo_image();
        if !image.is_null() {
            let _: () = msg_send![image, setTemplate: true];
            let _: () = msg_send![button, setImage: image];
            let _: () = msg_send![button, setImagePosition: 1isize];
            let _: () = msg_send![button, setImageScaling: 3usize];
            log_macos_tray_event("native status item configured template app logo");
        } else {
            let _: () = msg_send![button, setTitle: fallback_title];
            log_macos_tray_event("native status item image unavailable, using compact title=LDO");
        }
        let _: () = msg_send![button, setHidden: false];
        let _: () = msg_send![button, setNeedsDisplay: true];

        let target_class = macos_tray_target_class();
        let target: *mut Object = msg_send![target_class, new];
        let _: () = msg_send![button, setTarget: target];
        let _: () = msg_send![button, setAction: sel!(restore:)];
        let _: () = msg_send![button, setEnabled: true];

        macos_log_status_item_state(status_item, button);
        log_macos_tray_event("native status item created compact icon");
        macos_signal_tray_ready(ready_file.as_deref(), "native status item ready");
        let _: () = msg_send![app, run];

        tray_lease_stop.store(true, Ordering::Relaxed);
        let _: () = msg_send![status_bar, removeStatusItem: status_item];
    }

    drop(tray_lock);
    log_macos_tray_event("native tray-shell exit");
    std::process::exit(0)
}
// ===== removed (original line 580, target: struct_item) =====
#[cfg(target_os = "macos")]
struct MacosTrayShellLock {
    path: Option<PathBuf>,
}
// ===== removed (original line 585, target: impl_item) =====
#[cfg(target_os = "macos")]
impl Drop for MacosTrayShellLock {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = fs::remove_file(path);
        }
    }
}
// ===== removed (original line 594, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_acquire_tray_shell_lock(ready_file: Option<&Path>) -> Result<Option<MacosTrayShellLock>> {
    use std::io::{ErrorKind, Write as _};

    let lock_path = macos_tray_shell_lock_path();
    for _ in 0..2 {
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(mut file) => {
                if let Err(error) = writeln!(file, "{}", std::process::id()) {
                    let _ = fs::remove_file(&lock_path);
                    log_macos_tray_event(&format!(
                        "native tray-shell lock write failed, continuing without lock: {error}"
                    ));
                    return Ok(Some(MacosTrayShellLock { path: None }));
                }
                log_macos_tray_event(&format!(
                    "native tray-shell lock acquired pid={}",
                    std::process::id()
                ));
                return Ok(Some(MacosTrayShellLock {
                    path: Some(lock_path),
                }));
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                if let Some(existing_pid) = macos_live_tray_shell_pid_from_lock(&lock_path) {
                    log_macos_tray_event(&format!(
                        "native tray-shell pid {existing_pid} is already running; exiting duplicate helper"
                    ));
                    macos_signal_tray_ready(ready_file, "duplicate helper acknowledged");
                    return Ok(None);
                }
                let _ = fs::remove_file(&lock_path);
            }
            Err(error) => {
                log_macos_tray_event(&format!(
                    "native tray-shell lock unavailable, continuing without lock: {error}"
                ));
                return Ok(Some(MacosTrayShellLock { path: None }));
            }
        }
    }

    log_macos_tray_event(
        "native tray-shell stale lock could not be replaced; continuing without lock",
    );
    Ok(Some(MacosTrayShellLock { path: None }))
}
// ===== removed (original line 646, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_existing_tray_shell_pid() -> Option<u32> {
    let lock_path = macos_tray_shell_lock_path();
    let pid = macos_live_tray_shell_pid_from_lock(&lock_path);
    if pid.is_none() {
        let _ = fs::remove_file(lock_path);
    }
    pid
}
// ===== removed (original line 656, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_live_tray_shell_pid_from_lock(path: &Path) -> Option<u32> {
    let existing_pid = fs::read_to_string(path)
        .ok()
        .and_then(|content| content.trim().parse::<u32>().ok())?;
    if existing_pid != std::process::id() && macos_tray_shell_pid_alive(existing_pid) {
        Some(existing_pid)
    } else {
        None
    }
}
// ===== removed (original line 668, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_tray_shell_pid_alive(pid: u32) -> bool {
    let pid_string = pid.to_string();
    let output = std::process::Command::new("/bin/ps")
        .args(["-ww", "-p", &pid_string, "-o", "command="])
        .output();
    output
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|command| {
            command.contains("tray-shell")
                && (command.contains("linuxdo-accelerator")
                    || command.contains("LinuxdoAcceleratorTray"))
        })
        .unwrap_or(false)
}
// ===== removed (original line 686, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_tray_shell_lock_path() -> PathBuf {
    std::env::temp_dir().join("linuxdo-accelerator-macos-tray-shell.pid")
}
// ===== removed (original line 691, target: function_item) =====
#[cfg(target_os = "macos")]
unsafe fn macos_create_status_logo_image() -> *mut objc::runtime::Object {
    use objc::{class, msg_send, sel, sel_impl};

    let icon = branding::icon_data(64);
    let width = icon.width as usize;
    let height = icon.height as usize;
    let bytes_per_row = width * 4;
    let color_space_name = unsafe { macos_nsstring("NSDeviceRGBColorSpace") };

    let bitmap_rep: *mut objc::runtime::Object =
        unsafe { msg_send![class!(NSBitmapImageRep), alloc] };
    let bitmap_rep: *mut objc::runtime::Object = unsafe {
        msg_send![
            bitmap_rep,
            initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>()
            pixelsWide: width
            pixelsHigh: height
            bitsPerSample: 8usize
            samplesPerPixel: 4usize
            hasAlpha: true
            isPlanar: false
            colorSpaceName: color_space_name
            bitmapFormat: 0usize
            bytesPerRow: bytes_per_row
            bitsPerPixel: 32usize
        ]
    };
    if bitmap_rep.is_null() {
        return std::ptr::null_mut();
    }

    let bitmap_data: *mut u8 = unsafe { msg_send![bitmap_rep, bitmapData] };
    if bitmap_data.is_null() {
        return std::ptr::null_mut();
    }
    unsafe {
        std::ptr::copy_nonoverlapping(icon.rgba.as_ptr(), bitmap_data, icon.rgba.len());
    }

    let image: *mut objc::runtime::Object = unsafe { msg_send![class!(NSImage), alloc] };
    let image: *mut objc::runtime::Object = unsafe {
        msg_send![
            image,
            initWithSize: MacosNsSize {
                width: 18.0,
                height: 18.0,
            }
        ]
    };
    if image.is_null() {
        return std::ptr::null_mut();
    }

    let _: () = unsafe { msg_send![image, addRepresentation: bitmap_rep] };
    let _: () = unsafe {
        msg_send![
            image,
            setSize: MacosNsSize {
                width: 18.0,
                height: 18.0,
            }
        ]
    };
    image
}
// ===== removed (original line 758, target: function_item) =====
#[cfg(target_os = "macos")]
unsafe fn macos_nsstring(value: &str) -> *mut objc::runtime::Object {
    use objc::{class, msg_send, sel, sel_impl};

    let ns_string: *mut objc::runtime::Object = msg_send![class!(NSString), alloc];
    msg_send![
        ns_string,
        initWithBytes: value.as_ptr()
        length: value.len()
        encoding: 4usize
    ]
}
// ===== removed (original line 771, target: function_item) =====
#[cfg(target_os = "macos")]
unsafe fn macos_create_status_item(
    status_bar: *mut objc::runtime::Object,
) -> *mut objc::runtime::Object {
    use objc::{msg_send, sel, sel_impl};

    let supports_insert_order: bool = unsafe {
        msg_send![status_bar, respondsToSelector: sel!(_statusItemWithLength:systemInsertOrder:)]
    };
    if supports_insert_order {
        // New status items are otherwise inserted at the left edge of the
        // status-item area. On crowded menu bars that can put the item under
        // the foreground app's menu text. A high system insert order keeps the
        // tray item with the visible menu extras on the right.
        let status_item: *mut objc::runtime::Object = unsafe {
            msg_send![status_bar, _statusItemWithLength: -2.0f64 systemInsertOrder: 10_000isize]
        };
        log_macos_tray_event("native status item using systemInsertOrder=10000");
        return status_item;
    }

    unsafe { msg_send![status_bar, statusItemWithLength: -2.0f64] }
}
// ===== removed (original line 795, target: function_item) =====
#[cfg(target_os = "macos")]
unsafe fn macos_configure_status_item_visibility(status_item: *mut objc::runtime::Object) {
    use objc::{msg_send, sel, sel_impl};

    let autosave_name = unsafe { macos_nsstring("io.linuxdo.accelerator.tray") };
    let supports_autosave: bool =
        unsafe { msg_send![status_item, respondsToSelector: sel!(setAutosaveName:)] };
    if supports_autosave {
        let _: () = unsafe { msg_send![status_item, setAutosaveName: autosave_name] };
    }

    let supports_behavior: bool =
        unsafe { msg_send![status_item, respondsToSelector: sel!(setBehavior:)] };
    if supports_behavior {
        // NSStatusItemBehaviorRemovalAllowed. This also makes the autosaved
        // visible/preferred-position state meaningful to SystemUIServer.
        let _: () = unsafe { msg_send![status_item, setBehavior: 2usize] };
    }

    let supports_drop_priority: bool =
        unsafe { msg_send![status_item, respondsToSelector: sel!(_setDropPriority:)] };
    if supports_drop_priority {
        let _: () = unsafe { msg_send![status_item, _setDropPriority: 1_000_000isize] };
    }

    let supports_overflow_priority: bool =
        unsafe { msg_send![status_item, respondsToSelector: sel!(_setOverflowSpecifierPriority:)] };
    if supports_overflow_priority {
        let _: () =
            unsafe { msg_send![status_item, _setOverflowSpecifierPriority: 1_000_000isize] };
    }

    let supports_visible: bool =
        unsafe { msg_send![status_item, respondsToSelector: sel!(setVisible:)] };
    if supports_visible {
        let _: () = unsafe { msg_send![status_item, setVisible: true] };
    }
}
// ===== removed (original line 834, target: function_item) =====
#[cfg(target_os = "macos")]
unsafe fn macos_set_status_item_visible(status_item: *mut objc::runtime::Object, visible: bool) {
    use objc::{msg_send, sel, sel_impl};

    if status_item.is_null() {
        return;
    }

    let supports_visible: bool =
        unsafe { msg_send![status_item, respondsToSelector: sel!(setVisible:)] };
    if supports_visible {
        let _: () = unsafe { msg_send![status_item, setVisible: visible] };
        return;
    }

    let button: *mut objc::runtime::Object = unsafe { msg_send![status_item, button] };
    if !button.is_null() {
        let _: () = unsafe { msg_send![button, setHidden: !visible] };
        let _: () = unsafe { msg_send![button, setNeedsDisplay: true] };
    }
}
// ===== removed (original line 856, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_store_tray_command_tx(sender: mpsc::Sender<TrayCommand>) {
    let slot = MACOS_TRAY_COMMAND_TX.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut slot) = slot.lock() {
        *slot = Some(sender);
    }
}
// ===== removed (original line 864, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_clear_tray_command_tx() {
    if let Some(slot) = MACOS_TRAY_COMMAND_TX.get() {
        if let Ok(mut slot) = slot.lock() {
            *slot = None;
        }
    }
}
// ===== removed (original line 873, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_send_tray_command(command: TrayCommand) -> bool {
    MACOS_TRAY_COMMAND_TX
        .get()
        .and_then(|slot| slot.lock().ok().and_then(|slot| slot.clone()))
        .is_some_and(|sender| sender.send(command).is_ok())
}
// ===== removed (original line 881, target: function_item) =====
#[cfg(target_os = "macos")]
fn build_macos_tray_state(ctx: &egui::Context) -> (Option<TrayState>, Receiver<TrayCommand>) {
    let (event_tx, event_rx) = mpsc::channel();
    macos_store_tray_command_tx(event_tx.clone());

    let menu = Menu::new();
    let show_item = MenuItem::with_id("tray-show", "打开窗口", true, None);
    let quit_item = MenuItem::with_id("tray-quit", "退出程序", true, None);
    if menu
        .append_items(&[&show_item, &PredefinedMenuItem::separator(), &quit_item])
        .is_err()
    {
        macos_clear_tray_command_tx();
        return (None, event_rx);
    }

    let tray_icon = match tray_window_icon() {
        Ok(icon) => TrayIconBuilder::new()
            .with_id("linuxdo-accelerator-macos-tray")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Linux.do Accelerator")
            .with_icon(icon)
            .with_icon_as_template(false)
            .build()
            .ok(),
        Err(_) => None,
    };

    let Some(tray_icon) = tray_icon else {
        macos_clear_tray_command_tx();
        log_macos_tray_event("tray-icon status item creation failed");
        return (None, event_rx);
    };

    let _ = tray_icon.set_visible(true);

    let show_id = show_item.id().clone();
    let quit_id = quit_item.id().clone();
    let event_tx_click = event_tx.clone();
    let ctx_menu = ctx.clone();
    let ctx_tray = ctx.clone();

    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == show_id {
            let _ = event_tx.send(TrayCommand::Restore);
            ctx_menu.request_repaint();
        } else if event.id == quit_id {
            let _ = event_tx.send(TrayCommand::Quit);
            ctx_menu.request_repaint();
        }
    }));

    TrayIconEvent::set_event_handler(Some(move |event| match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
        | TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => {
            let _ = event_tx_click.send(TrayCommand::Restore);
            ctx_tray.request_repaint();
        }
        _ => {}
    }));

    log_macos_tray_event("tray-icon status item created visible color icon");
    (
        Some(TrayState {
            tray_icon,
            visible: true,
        }),
        event_rx,
    )
}
// ===== removed (original line 960, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_write_tray_ready_file(path: &Path) -> Result<()> {
    fs::write(path, format!("ready pid={}\n", std::process::id()))
        .with_context(|| format!("failed to write macOS tray ready file {}", path.display()))
}
// ===== removed (original line 966, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_signal_tray_ready(path: Option<&Path>, source: &str) {
    let Some(path) = path else {
        return;
    };

    match macos_write_tray_ready_file(path) {
        Ok(()) => log_macos_tray_event(&format!("{source}: {}", path.display())),
        Err(error) => log_macos_tray_event(&format!("{source} signal failed: {error:#}")),
    }
}
// ===== removed (original line 978, target: function_item) =====
#[cfg(target_os = "macos")]
unsafe fn macos_log_status_item_state(
    status_item: *mut objc::runtime::Object,
    button: *mut objc::runtime::Object,
) {
    use objc::{msg_send, sel, sel_impl};

    let length: f64 = unsafe { msg_send![status_item, length] };
    let frame: MacosNsRect = unsafe { msg_send![button, frame] };
    let hidden: bool = unsafe { msg_send![button, isHidden] };
    let window: *mut objc::runtime::Object = unsafe { msg_send![button, window] };
    let window_null = window.is_null();
    let window_frame = if window_null {
        "none".to_string()
    } else {
        let frame: MacosNsRect = unsafe { msg_send![window, frame] };
        format!(
            "({:.1},{:.1},{:.1},{:.1})",
            frame.origin.x, frame.origin.y, frame.size.width, frame.size.height
        )
    };

    log_macos_tray_event(&format!(
        "native status item state length={length:.1} button_frame=({:.1},{:.1},{:.1},{:.1}) hidden={hidden} window_null={window_null} window_frame={window_frame}",
        frame.origin.x, frame.origin.y, frame.size.width, frame.size.height
    ));
}
// ===== removed (original line 1006, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_tray_target_class() -> &'static objc::runtime::Class {
    use objc::declare::ClassDecl;
    use objc::runtime::{Class, Object, Sel};
    use objc::{class, sel, sel_impl};

    if let Some(class) = Class::get("LinuxdoAcceleratorTrayTarget") {
        return class;
    }

    extern "C" fn restore(_this: &Object, _cmd: Sel, _sender: *mut Object) {
        macos_restore_from_native_tray();
    }

    let superclass = class!(NSObject);
    let mut declaration =
        ClassDecl::new("LinuxdoAcceleratorTrayTarget", superclass).expect("unique class name");
    unsafe {
        declaration.add_method(
            sel!(restore:),
            restore as extern "C" fn(&Object, Sel, *mut Object),
        );
    }
    declaration.register()
}
// ===== removed (original line 1032, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_restore_from_native_tray() {
    use objc::{class, msg_send, sel, sel_impl};

    log_macos_tray_event("native status item restore clicked");
    if macos_send_tray_command(TrayCommand::Restore) {
        macos_set_activation_policy_regular();
        macos_restore_app_window();
        return;
    }

    if let Some(config_path) = MACOS_TRAY_CONFIG_PATH
        .get()
        .and_then(|slot| slot.lock().ok().and_then(|slot| slot.clone()))
    {
        let _ = spawn_ui_process(&config_path);
    }

    unsafe {
        let app: *mut objc::runtime::Object = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, terminate: std::ptr::null_mut::<objc::runtime::Object>()];
    }
}
// ===== removed (original line 1083, target: field_declaration) =====
    #[cfg(target_os = "linux")]
    hidden_to_tray: bool,
// ===== removed (original line 1085, target: field_declaration) =====
    #[cfg(target_os = "linux")]
    last_minimized: bool,
// ===== removed (original line 1087, target: field_declaration) =====
    #[cfg(target_os = "macos")]
    hidden_to_tray: bool,
// ===== removed (original line 1089, target: field_declaration) =====
    #[cfg(target_os = "macos")]
    last_minimized: bool,
// ===== removed (original line 1091, target: field_declaration) =====
    #[cfg(target_os = "macos")]
    tray: Option<TrayState>,
// ===== removed (original line 1093, target: field_declaration) =====
    #[cfg(target_os = "macos")]
    tray_rx: Receiver<TrayCommand>,
// ===== removed (original line 1095, target: field_declaration) =====
    #[cfg(target_os = "macos")]
    window_handle: Option<usize>,
// ===== removed (original line 1120, target: struct_item) =====
#[cfg(target_os = "macos")]
struct TrayState {
    tray_icon: TrayIcon,
    visible: bool,
}
// ===== removed (original line 1126, target: impl_item) =====
#[cfg(target_os = "macos")]
impl TrayState {
    fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        let _ = self.tray_icon.set_visible(visible);
        self.visible = visible;
    }
}
// ===== removed (original line 1137, target: impl_item) =====
#[cfg(target_os = "macos")]
impl Drop for TrayState {
    fn drop(&mut self) {
        let _ = self.tray_icon.set_visible(false);
        TrayIconEvent::set_event_handler::<fn(TrayIconEvent)>(None);
        MenuEvent::set_event_handler::<fn(MenuEvent)>(None);
        macos_clear_tray_command_tx();
    }
}
// ===== removed (original line 1197, target: let_declaration) =====
        #[cfg(target_os = "macos")]
        let window_handle = capture_macos_window_handle(cc);
// ===== removed (original line 1199, target: expression_statement) =====
        #[cfg(target_os = "macos")]
        macos_store_main_window_handle(window_handle);
// ===== removed (original line 1201, target: let_declaration) =====
        #[cfg(target_os = "macos")]
        let (tray, tray_rx) = build_macos_tray_state(&cc.egui_ctx);
// ===== removed (original line 1229, target: field_initializer) =====
            #[cfg(target_os = "linux")]
            hidden_to_tray: false,
// ===== removed (original line 1231, target: field_initializer) =====
            #[cfg(target_os = "linux")]
            last_minimized: false,
// ===== removed (original line 1233, target: field_initializer) =====
            #[cfg(target_os = "macos")]
            hidden_to_tray: false,
// ===== removed (original line 1235, target: field_initializer) =====
            #[cfg(target_os = "macos")]
            last_minimized: false,
// ===== removed (original line 1237, target: shorthand_field_initializer) =====
            #[cfg(target_os = "macos")]
            tray,
// ===== removed (original line 1239, target: shorthand_field_initializer) =====
            #[cfg(target_os = "macos")]
            tray_rx,
// ===== removed (original line 1241, target: shorthand_field_initializer) =====
            #[cfg(target_os = "macos")]
            window_handle,
// ===== removed (original line 2003, target: let_declaration) =====
            #[cfg(not(target_os = "windows"))]
            let autostart_note =
                "勾选后系统登录时会自动拉起本程序并申请权限启动加速；首次启动仍需要在系统弹窗中确认管理员/UAC 授权。";
// ===== removed (original line 2472, target: function_item) =====
    #[cfg(target_os = "linux")]
    fn minimize_to_tray(&mut self, ctx: &egui::Context) {
        // Guard against re-entry: once we've handed off to a tray-shell process,
        // ignore further presses. Otherwise, if the window has not finished
        // closing yet, each extra click on the ↧ button spawns another tray-shell
        // (multiple icons, each of which restores its own window).
        if self.hidden_to_tray {
            return;
        }
        self.save_window_position(ctx);
        match spawn_tray_shell(&self.config_path) {
            Ok(()) => {
                self.hidden_to_tray = true;
                self.last_minimized = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(error) => {
                self.hidden_to_tray = false;
                self.last_minimized = true;
                self.feedback = format!("托盘最小化失败，已退回系统最小化: {error}");
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                ctx.request_repaint();
            }
        }
    }
// ===== removed (original line 2498, target: function_item) =====
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn save_window_position(&self, ctx: &egui::Context) {
        let position =
            ctx.input(|input| input.viewport().outer_rect.map(|outer_rect| outer_rect.min));
        if let Some(position) = position {
            let _ = write_saved_window_position(&self.config_path, position);
        }
    }
// ===== removed (original line 2507, target: function_item) =====
    #[cfg(target_os = "macos")]
    fn minimize_to_tray(&mut self, ctx: &egui::Context) {
        if self.hidden_to_tray {
            return;
        }
        self.save_window_position(ctx);
        if let Some(tray) = &mut self.tray {
            tray.set_visible(true);
            log_macos_tray_event("in-process minimize: tray item visible, hiding window");
            self.hidden_to_tray = true;
            self.last_minimized = true;
            macos_set_activation_policy_accessory();
            if !macos_hide_app_window(self.window_handle) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
            ctx.request_repaint();
            return;
        }

        // Fallback for unusual AppKit failures: keep the older helper-based
        // tray path available even though the normal path is now in-process.
        match spawn_macos_tray_shell(&self.config_path) {
            Ok(()) => {
                self.hidden_to_tray = true;
                self.last_minimized = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(error) => {
                self.hidden_to_tray = false;
                self.last_minimized = true;
                self.feedback = format!("托盘最小化失败，已退回系统最小化: {error}");
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                ctx.request_repaint();
            }
        }
    }
// ===== removed (original line 2544, target: function_item) =====
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    fn minimize_to_tray(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
// ===== removed (original line 2572, target: function_item) =====
    #[cfg(not(target_os = "windows"))]
    fn handle_close_request(&mut self, _ctx: &egui::Context) {}
// ===== removed (original line 2624, target: function_item) =====
    #[cfg(target_os = "macos")]
    fn restore_from_tray(&mut self, ctx: &egui::Context) {
        self.hidden_to_tray = false;
        self.last_minimized = true;
        // The macOS status item is kept resident. Hiding it on restore can make
        // a later tray minimize unrecoverable if SystemUIServer ignores the
        // next setVisible(true).
        log_macos_tray_event("in-process restore: showing window");
        macos_set_activation_policy_regular();
        macos_restore_app_window();
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }
// ===== removed (original line 2661, target: expression_statement) =====
                    #[cfg(target_os = "macos")]
                    if let Some(tray) = &mut self.tray {
                        tray.set_visible(false);
                    }
// ===== removed (original line 2920, target: expression_statement) =====
    #[cfg(target_os = "macos")]
    if matches!(action, GuiAction::Start) {
        service::prepare_certificate(Some(config_path.to_path_buf()))
            .with_context(|| "macOS certificate preparation failed")?;
    }
// ===== removed (original line 2937, target: expression_statement) =====
    #[cfg(unix)]
    {
        use crate::autostart;
        use crate::helper_ipc;

        let cli_binary = locate_action_binary()?;
        if !autostart::is_privileged_helper_installed() {
            autostart::install_privileged_helper(&cli_binary, config_path)
                .context("failed to install privileged helper")?;
        } else {
            // Plist exists but the service might not be loaded (e.g. after reboot).
            // Ensure the socket exists by loading the daemon if needed.
            let socket = helper_ipc::socket_path();
            if !socket.exists() {
                let _ = autostart::ensure_privileged_helper_running(config_path);
            }
        }

        // Wait for the socket to appear (helper may take a moment to start).
        let socket = helper_ipc::socket_path();
        if !socket.exists() {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !socket.exists() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(200));
            }
        }
        let request = match action {
            GuiAction::Start => helper_ipc::HelperRequest::Start {
                config_path: config_path.to_path_buf(),
            },
            GuiAction::Stop => helper_ipc::HelperRequest::Stop {
                config_path: config_path.to_path_buf(),
            },
        };

        match helper_ipc::send_request(&socket, &request) {
            Ok(resp) if resp.success => {
                // Fall through to the polling loop below.
            }
            Ok(resp) => {
                if let Ok(paths) = service::resolve_paths(Some(config_path.to_path_buf())) {
                    let _ = append_runtime_log(
                        &paths,
                        "ERROR",
                        action.subcommand(),
                        &format!("helper 操作失败：{}", resp.message),
                    );
                }
                bail!("{}", resp.message);
            }
            Err(error) => {
                // Socket communication failed — fall back to platform elevation.
                if let Ok(paths) = service::resolve_paths(Some(config_path.to_path_buf())) {
                    let _ = append_runtime_log(
                        &paths,
                        "WARN",
                        action.subcommand(),
                        &format!("helper socket 连接失败，回退到提权：{error}"),
                    );
                }
                let args = vec![
                    "--config".to_string(),
                    config_path.to_string_lossy().into_owned(),
                    action.subcommand().to_string(),
                ];
                run_elevated(&cli_binary, &args)?;
            }
        }
    }
// ===== removed (original line 3136, target: function_item) =====
#[cfg(target_os = "linux")]
fn spawn_tray_shell(config_path: &Path) -> Result<()> {
    let gui_binary = locate_gui_binary()?;
    let args = vec![
        "--config".to_string(),
        config_path.to_string_lossy().into_owned(),
        "tray-shell".to_string(),
    ];
    #[cfg(target_os = "linux")]
    log_linux_tray_event(&format!(
        "spawn tray-shell exe={} config={}",
        gui_binary.display(),
        config_path.display()
    ));
    spawn_detached(&gui_binary, &args).context("failed to start tray shell")?;
    Ok(())
}
// ===== removed (original line 3154, target: function_item) =====
#[cfg(target_os = "macos")]
fn spawn_macos_tray_shell(config_path: &Path) -> Result<()> {
    let helper_app = macos_tray_helper_app_path()
        .context("failed to locate LinuxdoAcceleratorTray.app in this application bundle")?;
    if !helper_app.exists() {
        bail!("macOS tray helper is missing: {}", helper_app.display());
    }
    if let Some(existing_pid) = macos_existing_tray_shell_pid() {
        log_macos_tray_event(&format!(
            "macOS tray helper already running pid={existing_pid}; reusing existing tray icon"
        ));
        return Ok(());
    }

    let ready_file = macos_tray_ready_file_path();
    let _ = fs::remove_file(&ready_file);
    let open_binary = PathBuf::from("/usr/bin/open");
    let args = vec![
        "-n".to_string(),
        helper_app.to_string_lossy().into_owned(),
        "--args".to_string(),
        "--config".to_string(),
        config_path.to_string_lossy().into_owned(),
        "--tray-ready-file".to_string(),
        ready_file.to_string_lossy().into_owned(),
        "tray-shell".to_string(),
    ];
    log_macos_tray_event(&format!(
        "spawn helper tray app={} config={} ready_file={}",
        helper_app.display(),
        config_path.display(),
        ready_file.display()
    ));
    spawn_detached(&open_binary, &args).context("failed to start macOS tray helper")?;
    wait_for_macos_tray_ready(&ready_file)?;
    let _ = fs::remove_file(&ready_file);
    Ok(())
}
// ===== removed (original line 3193, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_tray_ready_file_path() -> PathBuf {
    let timestamp = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default();
    std::env::temp_dir().join(format!(
        "linuxdo-macos-tray-ready-{}-{timestamp}.txt",
        std::process::id()
    ))
}
// ===== removed (original line 3205, target: function_item) =====
#[cfg(target_os = "macos")]
fn wait_for_macos_tray_ready(path: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if path.exists() {
            log_macos_tray_event(&format!(
                "helper tray ready file observed={}",
                path.display()
            ));
            return Ok(());
        }
        thread::sleep(Duration::from_millis(30));
    }

    bail!(
        "macOS tray helper did not become ready within 3 seconds: {}",
        path.display()
    )
}
// ===== removed (original line 3227, target: expression_statement) =====
    #[cfg(target_os = "linux")]
    if use_native_wayland_frame() {
        let desktop_launcher = PathBuf::from("/usr/bin/gtk-launch");
        let args = vec!["linuxdo-accelerator".to_string()];
        log_linux_tray_event(&format!(
            "spawn ui via launcher exe={} config={}",
            desktop_launcher.display(),
            config_path.display()
        ));
        spawn_detached(&desktop_launcher, &args).context("failed to reopen UI")?;
        return Ok(());
    }
// ===== removed (original line 3240, target: expression_statement) =====
    #[cfg(target_os = "macos")]
    {
        let main_app = macos_main_app_bundle_path()
            .context("failed to locate main macOS application bundle")?;
        let open_binary = PathBuf::from("/usr/bin/open");
        let args = vec![
            "-n".to_string(),
            main_app.to_string_lossy().into_owned(),
            "--args".to_string(),
            "--config".to_string(),
            config_path.to_string_lossy().into_owned(),
            "gui".to_string(),
        ];
        log_macos_tray_event(&format!(
            "spawn ui via main app={} config={}",
            main_app.display(),
            config_path.display()
        ));
        spawn_detached(&open_binary, &args).context("failed to reopen UI")?;
        return Ok(());
    }
// ===== removed (original line 3270, target: expression_statement) =====
        #[cfg(target_os = "linux")]
        log_linux_tray_event(&format!(
            "spawn ui exe={} config={}",
            gui_binary.display(),
            config_path.display()
        ));
// ===== removed (original line 3281, target: function_item) =====
#[cfg(target_os = "linux")]
fn log_linux_tray_event(message: &str) {
    let path = std::env::temp_dir().join("linuxdo-tray.log");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{message}");
    }
}
// ===== removed (original line 3289, target: function_item) =====
#[cfg(target_os = "macos")]
fn log_macos_tray_event(message: &str) {
    use std::io::Write as _;

    let path = std::env::temp_dir().join("linuxdo-macos-tray.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{message}");
    }
}
// ===== removed (original line 3303, target: function_item) =====
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn read_saved_window_position(config_path: &Path) -> Option<egui::Pos2> {
    let window = service::resolve_paths(Some(config_path.to_path_buf()))
        .ok()
        .and_then(|paths| state::read_ui_window(&paths).ok().flatten())?;
    if window.outer_x.is_finite() && window.outer_y.is_finite() {
        Some(egui::pos2(window.outer_x, window.outer_y))
    } else {
        None
    }
}
// ===== removed (original line 3315, target: function_item) =====
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn write_saved_window_position(config_path: &Path, position: egui::Pos2) -> Result<()> {
    if !position.x.is_finite() || !position.y.is_finite() {
        return Ok(());
    }
    let paths = service::resolve_paths(Some(config_path.to_path_buf()))?;
    state::write_ui_window(&paths, position.x, position.y)
}
// ===== removed (original line 3332, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_main_app_bundle_path() -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    current
        .ancestors()
        .filter(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
        })
        .last()
        .map(Path::to_path_buf)
}
// ===== removed (original line 3346, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_tray_helper_app_path() -> Option<PathBuf> {
    Some(
        macos_main_app_bundle_path()?
            .join("Contents")
            .join("Helpers")
            .join("LinuxdoAcceleratorTray.app"),
    )
}
// ===== removed (original line 3457, target: function_item) =====
#[cfg(target_os = "macos")]
fn preferred_system_font_families() -> &'static [&'static str] {
    &["PingFang SC", "Hiragino Sans GB"]
}
// ===== removed (original line 3462, target: function_item) =====
#[cfg(target_os = "linux")]
fn preferred_system_font_families() -> &'static [&'static str] {
    &[
        "Noto Sans CJK SC",
        "Noto Sans SC",
        "WenQuanYi Micro Hei",
        "Source Han Sans SC",
        "Droid Sans Fallback",
    ]
}
// ===== removed (original line 3957, target: function_item) =====
#[cfg(target_os = "linux")]
fn linux_tray_icon_pixmap() -> ksni::Icon {
    let icon = branding::icon_data(64);
    let mut data = icon.rgba;
    for pixel in data.chunks_exact_mut(4) {
        pixel.rotate_right(1);
    }
    ksni::Icon {
        width: icon.width as i32,
        height: icon.height as i32,
        data,
    }
}
// ===== removed (original line 3979, target: function_item) =====
#[cfg(target_os = "macos")]
fn capture_macos_window_handle(cc: &eframe::CreationContext<'_>) -> Option<usize> {
    use objc::{msg_send, sel, sel_impl};

    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::AppKit(handle) => unsafe {
            let ns_view = handle.ns_view.as_ptr() as *mut objc::runtime::Object;
            let ns_window: *mut objc::runtime::Object = msg_send![ns_view, window];
            (!ns_window.is_null()).then_some(ns_window as usize)
        },
        _ => None,
    }
}
// ===== removed (original line 3993, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_store_main_window_handle(window_handle: Option<usize>) {
    MACOS_MAIN_WINDOW_HANDLE.store(window_handle.unwrap_or_default(), Ordering::Relaxed);
}
// ===== removed (original line 3998, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_main_window_ptr(window_handle: Option<usize>) -> *mut objc::runtime::Object {
    window_handle.unwrap_or_else(|| MACOS_MAIN_WINDOW_HANDLE.load(Ordering::Relaxed))
        as *mut objc::runtime::Object
}
// ===== removed (original line 4004, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_hide_app_window(window_handle: Option<usize>) -> bool {
    use objc::{msg_send, sel, sel_impl};

    let window = macos_main_window_ptr(window_handle);
    if window.is_null() {
        return false;
    }

    unsafe {
        let _: () = msg_send![window, orderOut: std::ptr::null_mut::<objc::runtime::Object>()];
    }
    true
}
// ===== removed (original line 4019, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_restore_app_window() -> bool {
    use objc::{class, msg_send, sel, sel_impl};

    let window = macos_main_window_ptr(None);
    unsafe {
        let app: *mut objc::runtime::Object = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, activateIgnoringOtherApps: true];
        if window.is_null() {
            return false;
        }
        let _: () = msg_send![window, deminiaturize: std::ptr::null_mut::<objc::runtime::Object>()];
        let _: () =
            msg_send![window, makeKeyAndOrderFront: std::ptr::null_mut::<objc::runtime::Object>()];
    }
    true
}
// ===== removed (original line 4037, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_set_activation_policy_regular() {
    macos_set_activation_policy(0);
}
// ===== removed (original line 4042, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_set_activation_policy_accessory() {
    macos_set_activation_policy(1);
}
// ===== removed (original line 4047, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_set_activation_policy(policy: isize) {
    use objc::{class, msg_send, sel, sel_impl};

    unsafe {
        let app: *mut objc::runtime::Object = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![app, setActivationPolicy: policy];
    }
}
// ===== removed (original line 4082, target: function_item) =====
#[cfg(not(target_os = "windows"))]
#[allow(dead_code)]
fn schedule_windows_shortcut_icon_refresh(_config_path: &Path) {}
