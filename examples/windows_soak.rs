//! Release acceptance harness. Default: private window station and clipboard.
//! The exact final argument `interactive` explicitly permits foreground windows
//! and overwriting the shared clipboard for an exclusive-PC validation period.
//! No automatic fallback, hooks, SendInput, network, prior clipboard reads or
//! profile uploads. Physical paste/focus and a11y need separate E2E evidence.
#[cfg(not(all(windows, not(feature = "portable"))))]
fn main() {
    panic!("requires native Windows");
}

#[cfg(all(windows, not(feature = "portable")))]
mod native {
    use clipcat::{
        clip_image::ClipImage,
        clipboard::{b64_decode, b64_encode},
    };
    use serde_json::{json, Value};
    use std::{
        ffi::c_void,
        fs::{self, File, OpenOptions},
        io::{BufWriter, Write},
        mem::{size_of, zeroed},
        path::{Path, PathBuf},
        ptr::{null, null_mut},
        sync::{
            atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
            Arc, Mutex,
        },
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::*,
        System::{
            DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*, Registry::*, Threading::*,
        },
        UI::WindowsAndMessaging::*,
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum IsolationMode {
        Private,
        Interactive,
    }
    fn isolation_mode(args: &[String]) -> Result<IsolationMode, &'static str> {
        match args.len() {
            6 => Ok(IsolationMode::Private),
            7 if args[6] == "interactive" => Ok(IsolationMode::Interactive),
            _ => Err("usage: windows_soak BINARY OUTPUT SECONDS WARMUP_SECONDS normal|constrained [interactive]"),
        }
    }
    static CHECK_SHARED_CLIPBOARD: AtomicBool = AtomicBool::new(false);
    static FOREIGN_CLIPBOARD: AtomicBool = AtomicBool::new(false);
    struct RegisteredChild {
        pid: u32,
        handle: usize,
    }
    static CHILD: Mutex<Option<RegisteredChild>> = Mutex::new(None);
    static COMMAND_LOG: Mutex<Option<BufWriter<File>>> = Mutex::new(None);
    static SOURCE_DESTROY_NOTIFICATIONS: AtomicU64 = AtomicU64::new(0);
    static MAX_MUTATING_DISPATCH_US: AtomicU64 = AtomicU64::new(0);
    static MUTATING_DISPATCH_OVER_100MS: AtomicU64 = AtomicU64::new(0);
    static CURRENT_CYCLE: AtomicU64 = AtomicU64::new(0);
    static CURRENT_STAGE: AtomicU32 = AtomicU32::new(0);
    static EDITOR_EMPTY_PASTES: AtomicU64 = AtomicU64::new(0);
    static EDITOR_BUSY_OPENS: AtomicU64 = AtomicU64::new(0);
    static SECONDARY_BUSY_OPENS: AtomicU64 = AtomicU64::new(0);
    #[derive(Clone, Copy)]
    struct ActiveCommand {
        message: u32,
        wparam: usize,
        cycle: u64,
        stage: u32,
        start_utc_us: u64,
    }
    static ACTIVE_COMMAND: Mutex<Option<ActiveCommand>> = Mutex::new(None);
    fn utc_us() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_micros() as u64
    }
    fn active_command_value(command: Option<ActiveCommand>) -> Value {
        command.map_or(Value::Null,|c|json!({"message":c.message,"wparam":c.wparam,"cycle":c.cycle,"stage":c.stage,"start_utc_us":c.start_utc_us}))
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct CoreIsolation {
        initial: usize,
        helper: usize,
        app: usize,
    }
    fn select_core_isolation(initial: usize) -> Option<CoreIsolation> {
        if initial.count_ones() < 2 {
            return None;
        }
        let app = initial & initial.wrapping_neg();
        Some(CoreIsolation {
            initial,
            helper: initial & !app,
            app,
        })
    }
    unsafe fn isolate_observer_cores(out: &Path) -> CoreIsolation {
        let mut initial = 0;
        let mut system = 0;
        check(
            GetProcessAffinityMask(GetCurrentProcess(), &mut initial, &mut system),
            "initial available helper cores",
        );
        let cores = select_core_isolation(initial)
            .expect("constrained isolation requires at least two available logical CPUs");
        check(
            SetProcessAffinityMask(GetCurrentProcess(), cores.helper),
            "exclude reserved app CPU from all helper threads",
        );
        let mut actual = 0;
        check(
            GetProcessAffinityMask(GetCurrentProcess(), &mut actual, &mut system),
            "verify helper CPU isolation",
        );
        assert_eq!(
            actual, cores.helper,
            "helper affinity isolation must apply exactly"
        );
        fs::write(out.join("core-isolation.json"),json!({"initial_available_mask":cores.initial,"helper_actual_mask":actual,
            "reserved_app_mask":cores.app,"system_mask":system,"helper_excludes_app_core":actual & cores.app ==0}).to_string()).unwrap();
        cores
    }
    unsafe fn thread_cpu_ms(thread: HANDLE) -> Option<f64> {
        let mut times: [FILETIME; 4] = zeroed();
        (GetThreadTimes(
            thread,
            &mut times[0],
            &mut times[1],
            &mut times[2],
            &mut times[3],
        ) != 0)
            .then(|| {
                times[2..]
                    .iter()
                    .map(|t| {
                        (((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64) as f64
                            / 10000.0
                    })
                    .sum()
            })
    }
    unsafe fn affinity_context(process: HANDLE) -> Value {
        let mut mask = 0;
        let mut system = 0;
        if GetProcessAffinityMask(process, &mut mask, &mut system) == 0 {
            return json!({"query_error":GetLastError()});
        }
        json!({"process_mask":mask,"system_mask":system,"priority_class":GetPriorityClass(process)})
    }
    fn heartbeat_missed(responded: bool, elapsed: Duration) -> bool {
        !responded || elapsed > Duration::from_millis(100)
    }
    const CHECKPOINT_FORMAT: &str = "ClipCat Synthetic Soak Ownership";
    fn ownership_checkpoint(format: u32) -> Vec<(u32, Vec<u8>)> {
        assert!(
            (0xc000..=0xffff).contains(&format),
            "registered checkpoint format"
        );
        vec![(
            format,
            b"ClipCat synthetic ownership checkpoint v1\0".to_vec(),
        )]
    }
    fn check_clipboard_ownership() {
        if !CHECK_SHARED_CLIPBOARD.load(Ordering::Acquire) {
            return;
        }
        unsafe {
            // Ownership metadata only: do not open or inspect foreign contents.
            let owner = GetClipboardOwner();
            let mut pid = 0;
            if !owner.is_null() {
                GetWindowThreadProcessId(owner, &mut pid);
            }
            let child = CHILD.lock().unwrap_or_else(|poison| poison.into_inner());
            let ours = pid == std::process::id()
                || pid != 0 && child.as_ref().is_some_and(|child| child.pid == pid);
            if !ours || FOREIGN_CLIPBOARD.load(Ordering::Acquire) {
                let sequence = GetClipboardSequenceNumber();
                let locker = GetOpenClipboardWindow();
                FOREIGN_CLIPBOARD.store(true, Ordering::Release);
                if let Some(child) = child.as_ref() {
                    // Drop clears and closes this exact handle under the same
                    // mutex, so it cannot be closed/reused during this call.
                    TerminateProcess(child.handle as HANDLE, 1);
                }
                drop(child);
                panic!("foreign clipboard ownership detected: owner={owner:p} pid={pid} sequence={sequence} locker={locker:p}; owned child stopped; clipboard contents were not inspected; keep profile local");
            }
        }
    }
    struct OwnershipWatchdog {
        stop: Arc<AtomicBool>,
        join: Option<thread::JoinHandle<()>>,
    }
    impl OwnershipWatchdog {
        fn start(probe: impl Fn() + Send + 'static) -> Self {
            let stop = Arc::new(AtomicBool::new(false));
            let stopped = stop.clone();
            let (ready, started) = std::sync::mpsc::sync_channel(0);
            let join = thread::spawn(move || {
                probe();
                ready.send(()).unwrap();
                while !stopped.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(10));
                    if !stopped.load(Ordering::Acquire) {
                        probe();
                    }
                }
            });
            started
                .recv()
                .expect("ownership watchdog must observe the seed before child resume");
            Self {
                stop,
                join: Some(join),
            }
        }
    }
    impl Drop for OwnershipWatchdog {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }

    // Desktop/job/PSAPI declarations are test-side only; do not expand shipping
    // windows-sys features merely to support this acceptance executable.
    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowStationW(
            name: *const u16,
            flags: u32,
            access: u32,
            sa: *const c_void,
        ) -> HANDLE;
        fn SetProcessWindowStation(station: HANDLE) -> BOOL;
        fn CreateDesktopW(
            name: *const u16,
            device: *const u16,
            mode: *const c_void,
            flags: u32,
            access: u32,
            sa: *const c_void,
        ) -> HANDLE;
        fn SetThreadDesktop(desktop: HANDLE) -> BOOL;
    }
    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_ops: u64,
        write_ops: u64,
        other_ops: u64,
        read: u64,
        write: u64,
        other: u64,
    }
    #[repr(C)]
    #[derive(Default)]
    struct BasicJob {
        process_time: i64,
        job_time: i64,
        flags: u32,
        min_ws: usize,
        max_ws: usize,
        active: u32,
        affinity: usize,
        priority: u32,
        scheduling: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct ExtendedJob {
        basic: BasicJob,
        io: IoCounters,
        process_memory: usize,
        job_memory: usize,
        peak_process: usize,
        peak_job: usize,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        cb: u32,
        faults: u32,
        peak_ws: usize,
        ws: usize,
        peak_paged: usize,
        paged: usize,
        peak_nonpaged: usize,
        nonpaged: usize,
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }
    #[repr(C)]
    struct ThreadEntry {
        size: u32,
        usage: u32,
        tid: u32,
        owner: u32,
        base: i32,
        delta: i32,
        flags: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(sa: *const c_void, name: *const u16) -> HANDLE;
        fn SetInformationJobObject(
            job: HANDLE,
            class: u32,
            data: *const c_void,
            bytes: u32,
        ) -> BOOL;
        fn AssignProcessToJobObject(job: HANDLE, process: HANDLE) -> BOOL;
        fn QueryInformationJobObject(
            job: HANDLE,
            class: u32,
            data: *mut c_void,
            bytes: u32,
            returned: *mut u32,
        ) -> BOOL;
        fn K32GetProcessMemoryInfo(process: HANDLE, data: *mut Memory, bytes: u32) -> BOOL;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> HANDLE;
        fn Thread32First(snapshot: HANDLE, entry: *mut ThreadEntry) -> BOOL;
        fn Thread32Next(snapshot: HANDLE, entry: *mut ThreadEntry) -> BOOL;
    }
    fn wz(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }
    fn check(ok: BOOL, what: &str) {
        assert_ne!(ok, 0, "{what}: {}", std::io::Error::last_os_error());
    }
    unsafe fn clipboard_metadata() -> Value {
        let before = GetClipboardSequenceNumber();
        let owner = GetClipboardOwner();
        let locker = GetOpenClipboardWindow();
        let mut owner_pid = 0;
        let mut locker_pid = 0;
        if !owner.is_null() {
            GetWindowThreadProcessId(owner, &mut owner_pid);
        }
        if !locker.is_null() {
            GetWindowThreadProcessId(locker, &mut locker_pid);
        }
        json!({"sequence_before":before,"sequence_after":GetClipboardSequenceNumber(),
            "owner_hwnd":format!("{owner:p}"),"owner_pid":owner_pid,
            "locker_hwnd":format!("{locker:p}"),"locker_pid":locker_pid})
    }
    fn preserve_first_failure(path: &Path, payload: &Value) -> std::io::Result<bool> {
        match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(mut file) => {
                file.write_all(payload.to_string().as_bytes())?;
                Ok(true)
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(error),
        }
    }
    fn synthetic_cycle(text: &str) -> Option<u64> {
        let number = text
            .strip_prefix("ClipCat synthetic soak ")?
            .strip_suffix(" 한글 English")?;
        (number.len() == 6 && number.bytes().all(|c| c.is_ascii_digit()))
            .then(|| number.parse().ok())
            .flatten()
    }
    unsafe fn execution_token() -> Value {
        use windows_sys::Win32::Security::*;
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return json!({"query_error":GetLastError()});
        }
        let read = |class| {
            let mut value = 0u32;
            let mut returned = 0;
            if GetTokenInformation(
                token,
                class,
                &mut value as *mut _ as _,
                size_of::<u32>() as u32,
                &mut returned,
            ) == 0
            {
                json!({"query_error":GetLastError()})
            } else {
                json!(value != 0)
            }
        };
        // Boolean execution context only; never query user/SID/group identity.
        let elevated = read(TokenElevation);
        let app_container = read(TokenIsAppContainer);
        let restricted = IsTokenRestricted(token) != 0;
        CloseHandle(token);
        json!({"elevated":elevated,"restricted":restricted,"app_container":app_container,
            "security_settings_changed":false})
    }
    fn wait<T>(name: &str, mut f: impl FnMut() -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            pump_owned_messages();
            check_clipboard_ownership();
            if let Some(v) = f() {
                return v;
            }
            assert!(Instant::now() < end, "timeout: {name}");
            idle_for(Duration::from_millis(20));
        }
    }
    fn pump_owned_messages() {
        unsafe {
            // PeekMessage also dispatches incoming sent clipboard notifications.
            // Only this fixture thread's queue is accessed, never global input
            // or another application's queue.
            let mut message: MSG = zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                assert_ne!(message.message, WM_QUIT, "owned fixture quit unexpectedly");
                let mut pid = 0;
                if !message.hwnd.is_null() {
                    GetWindowThreadProcessId(message.hwnd, &mut pid);
                }
                if pid == std::process::id() {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
    fn idle_for(duration: Duration) {
        let until = Instant::now() + duration;
        loop {
            pump_owned_messages();
            check_clipboard_ownership();
            let now = Instant::now();
            if now >= until {
                break;
            }
            thread::sleep((until - now).min(Duration::from_millis(10)));
        }
    }
    unsafe extern "system" fn source_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
        if m == WM_DESTROYCLIPBOARD {
            SOURCE_DESTROY_NOTIFICATIONS.fetch_add(1, Ordering::AcqRel);
        }
        DefWindowProcW(h, m, w, l)
    }
    unsafe fn send(h: HWND, m: u32, w: usize, l: isize) -> usize {
        check_clipboard_ownership();
        pump_owned_messages();
        let mut result = 0;
        let before_clipboard = clipboard_metadata();
        let start_utc_us = utc_us();
        *ACTIVE_COMMAND.lock().unwrap_or_else(|p| p.into_inner()) = Some(ActiveCommand {
            message: m,
            wparam: w,
            cycle: CURRENT_CYCLE.load(Ordering::Acquire),
            stage: CURRENT_STAGE.load(Ordering::Acquire),
            start_utc_us,
        });
        SetLastError(0);
        let began = Instant::now();
        let response = SendMessageTimeoutW(h, m, w, l, SMTO_ABORTIFHUNG, 3000, &mut result);
        let error = GetLastError();
        let elapsed = began.elapsed();
        let end_utc_us = utc_us();
        *ACTIVE_COMMAND.lock().unwrap_or_else(|p| p.into_inner()) = None;
        let elapsed_ms = elapsed.as_secs_f64() * 1000.0;
        if !matches!(m, WM_NULL | WM_QUERYENDSESSION) {
            MAX_MUTATING_DISPATCH_US.fetch_max(elapsed.as_micros() as u64, Ordering::AcqRel);
            if elapsed > Duration::from_millis(100) {
                MUTATING_DISPATCH_OVER_100MS.fetch_add(1, Ordering::AcqRel);
            }
        }
        if let Some(log) = COMMAND_LOG
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_mut()
        {
            writeln!(
                log,
                "{}",
                json!({"hwnd":format!("{h:p}"),"message":m,"wparam":w,
                "start_utc_us":start_utc_us,"end_utc_us":end_utc_us,
                "cycle":CURRENT_CYCLE.load(Ordering::Acquire),"stage":CURRENT_STAGE.load(Ordering::Acquire),
                "clipboard_before":before_clipboard,"clipboard_after":clipboard_metadata(),
                "elapsed_ms":elapsed_ms,"responded":response!=0,"win32_error":error})
            )
            .unwrap();
            log.flush().unwrap();
        }
        assert!(response != 0,"message acknowledgement failed: hwnd={h:p} message={m:#x} wparam={w:#x} elapsed_ms={elapsed_ms:.3} win32_error={error}");
        pump_owned_messages();
        result
    }
    struct Process {
        info: PROCESS_INFORMATION,
        job: HANDLE,
    }
    impl Drop for Process {
        fn drop(&mut self) {
            unsafe {
                // This job owns ONLY the explicitly created child. Kill-on-close is
                // a final cancellation/failure safety net, never a process-name kill.
                CloseHandle(self.job);
                if WaitForSingleObject(self.info.hProcess, 5000) == WAIT_TIMEOUT {
                    // Also cover failure to assign the suspended child to the job.
                    {
                        let _registered = CHILD.lock().unwrap_or_else(|poison| poison.into_inner());
                        TerminateProcess(self.info.hProcess, 1);
                    }
                    WaitForSingleObject(self.info.hProcess, 5000);
                }
                CloseHandle(self.info.hThread);
                let mut child = CHILD.lock().unwrap_or_else(|poison| poison.into_inner());
                if child
                    .as_ref()
                    .is_some_and(|child| child.pid == self.info.dwProcessId)
                {
                    *child = None;
                }
                // Keep the mutex through close, synchronizing watchdog kills.
                CloseHandle(self.info.hProcess);
            }
        }
    }
    impl Process {
        unsafe fn launch(
            binary: &Path,
            desktop: &str,
            constrained: bool,
            cores: Option<CoreIsolation>,
            out: &Path,
        ) -> Self {
            check_clipboard_ownership();
            let job = CreateJobObjectW(null(), null());
            assert!(!job.is_null());
            let mut limits = ExtendedJob::default();
            limits.basic.flags = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            if constrained {
                limits.basic.flags |= 0x100;
                limits.process_memory = 512 * 1024 * 1024;
            }
            check(
                SetInformationJobObject(
                    job,
                    9,
                    &limits as *const _ as _,
                    size_of::<ExtendedJob>() as u32,
                ),
                "job limits",
            );
            let mut startup: STARTUPINFOW = zeroed();
            startup.cb = size_of::<STARTUPINFOW>() as u32;
            let mut desktop = wz(desktop);
            if desktop.len() > 1 {
                startup.lpDesktop = desktop.as_mut_ptr();
            }
            let mut info: PROCESS_INFORMATION = zeroed();
            let mut command = wz(&format!("\"{}\"", binary.display()));
            if CreateProcessW(
                null(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_SUSPENDED,
                null(),
                null(),
                &startup,
                &mut info,
            ) == 0
            {
                CloseHandle(job);
                panic!("CreateProcess: {}", std::io::Error::last_os_error());
            }
            let child = Self { info, job };
            check(
                AssignProcessToJobObject(job, child.info.hProcess),
                "assign child job",
            );
            check(
                SetPriorityClass(
                    child.info.hProcess,
                    if constrained {
                        BELOW_NORMAL_PRIORITY_CLASS
                    } else {
                        NORMAL_PRIORITY_CLASS
                    },
                ),
                "child priority",
            );
            if constrained {
                let cores = cores.expect("reserved app core selected before helper pinning");
                let mut helper_actual = 0;
                let mut helper_system = 0;
                check(
                    GetProcessAffinityMask(
                        GetCurrentProcess(),
                        &mut helper_actual,
                        &mut helper_system,
                    ),
                    "verify helper mask before child launch",
                );
                assert_eq!(
                    helper_actual, cores.helper,
                    "helper mask changed after isolation"
                );
                let mut process_mask = 0;
                let mut system_mask = 0;
                check(
                    GetProcessAffinityMask(
                        child.info.hProcess,
                        &mut process_mask,
                        &mut system_mask,
                    ),
                    "available affinity",
                );
                check(
                    SetProcessAffinityMask(child.info.hProcess, cores.app),
                    "one logical CPU affinity",
                );
                assert!(
                    cores.app & system_mask == cores.app,
                    "reserved app CPU must remain available in system mask"
                );
                let inherited_mask = process_mask;
                check(
                    GetProcessAffinityMask(
                        child.info.hProcess,
                        &mut process_mask,
                        &mut system_mask,
                    ),
                    "verify reserved child CPU",
                );
                assert_eq!(
                    process_mask, cores.app,
                    "both child launches must use same saved app core"
                );
                let priority = GetPriorityClass(child.info.hProcess);
                assert_eq!(
                    priority, BELOW_NORMAL_PRIORITY_CLASS,
                    "verify constrained child priority"
                );
                let mut actual_limits = ExtendedJob::default();
                let mut returned = 0;
                check(
                    QueryInformationJobObject(
                        job,
                        9,
                        &mut actual_limits as *mut _ as _,
                        size_of::<ExtendedJob>() as u32,
                        &mut returned,
                    ),
                    "verify child job limits",
                );
                assert_eq!(
                    actual_limits.process_memory,
                    512 * 1024 * 1024,
                    "verify process memory ceiling"
                );
                assert_eq!(
                    actual_limits.basic.flags & 0x2100,
                    0x2100,
                    "verify memory and kill-on-close job flags"
                );
                fs::write(out.join(format!("child-{}-runtime.json",child.info.dwProcessId)),json!({"pid":child.info.dwProcessId,
                    "inherited_mask":inherited_mask,"app_actual_mask":process_mask,"reserved_app_mask":cores.app,
                    "helper_actual_mask":helper_actual,"priority_class":priority,
                    "job_process_memory_bytes":actual_limits.process_memory,"job_flags":actual_limits.basic.flags}).to_string()).unwrap();
            }
            {
                let mut registered = CHILD.lock().unwrap_or_else(|poison| poison.into_inner());
                assert!(registered.is_none(), "only one owned child at a time");
                *registered = Some(RegisteredChild {
                    pid: child.info.dwProcessId,
                    handle: child.info.hProcess as usize,
                });
            }
            check_clipboard_ownership();
            assert_ne!(ResumeThread(child.info.hThread), u32::MAX);
            child
        }
        unsafe fn close(&self, main: HWND) {
            check(PostMessageW(main, WM_CLOSE, 0, 0), "graceful close");
            wait("graceful child shutdown", || {
                let result = WaitForSingleObject(self.info.hProcess, 0);
                assert_ne!(result, WAIT_FAILED, "owned process wait failed");
                (result == 0).then_some(())
            });
            let mut code = 1;
            check(
                GetExitCodeProcess(self.info.hProcess, &mut code),
                "exit status",
            );
            assert_eq!(code, 0);
        }
    }
    unsafe extern "system" fn find(h: HWND, arg: isize) -> BOOL {
        let (pid, main, flyout) = &mut *(arg as *mut (u32, usize, usize));
        let mut actual = 0;
        GetWindowThreadProcessId(h, &mut actual);
        if actual == *pid {
            let mut class = [0u16; 128];
            let n = GetClassNameW(h, class.as_mut_ptr(), 128);
            match String::from_utf16_lossy(&class[..n as usize]).as_str() {
                "ClipCatWindow"
                    if IsWindowVisible(h) != 0
                        && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE != 0 =>
                {
                    *main = h as usize
                }
                "ClipCatWindow" => *flyout = h as usize,
                _ => {}
            }
        }
        1
    }
    unsafe fn windows(pid: u32) -> (HWND, HWND) {
        let mut result = (pid, 0usize, 0usize);
        EnumWindows(Some(find), &mut result as *mut _ as isize);
        (result.1 as HWND, result.2 as HWND)
    }
    unsafe fn main_window(child: &Process) -> HWND {
        wait("owned ClipCat window", || {
            assert_eq!(
                WaitForSingleObject(child.info.hProcess, 0),
                WAIT_TIMEOUT,
                "child exited before creating window (another ClipCat may own the singleton)"
            );
            let h = windows(child.info.dwProcessId).0;
            (!h.is_null()).then_some(h)
        })
    }
    unsafe fn put(owner: HWND, formats: &[(u32, Vec<u8>)]) {
        wait("synthetic clipboard lock", || {
            (OpenClipboard(owner) != 0).then_some(())
        });
        struct ClipboardLock(bool);
        impl Drop for ClipboardLock {
            fn drop(&mut self) {
                if self.0 {
                    unsafe {
                        CloseClipboard();
                    }
                }
            }
        }
        let mut lock = ClipboardLock(true);
        // Acquisition can race another publisher after wait's initial check.
        // Inspect ownership again while holding the lock, before overwriting.
        check_clipboard_ownership();
        check(EmptyClipboard(), "empty synthetic clipboard");
        for (format, bytes) in formats {
            let data = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            assert!(!data.is_null());
            let ptr = GlobalLock(data);
            assert!(!ptr.is_null());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), bytes.len());
            GlobalUnlock(data);
            if SetClipboardData(*format, data).is_null() {
                let error = GetLastError();
                GlobalFree(data);
                panic!("publish synthetic format failed: format={format:#x} bytes={} win32_error={error}", bytes.len());
            }
        }
        let closed = CloseClipboard();
        lock.0 = false;
        check(closed, "close synthetic clipboard");
    }
    fn unicode(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }
    unsafe fn clipboard_bytes(owner: HWND, format: u32) -> Option<Vec<u8>> {
        check_clipboard_ownership();
        // Only read known child-owned clipboard output, never previous data.
        if GetClipboardOwner() != owner || OpenClipboard(null_mut()) == 0 {
            return None;
        }
        if GetClipboardOwner() != owner {
            CloseClipboard();
            check_clipboard_ownership();
            return None;
        }
        let h = GetClipboardData(format);
        let result = if h.is_null() {
            None
        } else {
            let ptr = GlobalLock(h);
            let len = GlobalSize(h);
            let bytes = (!ptr.is_null() && len <= 20 * 1024 * 1024)
                .then(|| std::slice::from_raw_parts(ptr.cast::<u8>(), len).to_vec());
            if !ptr.is_null() {
                GlobalUnlock(h);
            }
            bytes
        };
        CloseClipboard();
        result
    }
    fn secondary_busy_retry_allowed(
        busy: bool,
        same_owned_generation: bool,
        elapsed: Duration,
    ) -> bool {
        busy && same_owned_generation && elapsed < Duration::from_secs(1)
    }
    unsafe fn pinned_secondary_bytes(
        owner: HWND,
        sequence: u32,
        format: u32,
        log: &mut impl Write,
    ) -> Vec<u8> {
        let began = Instant::now();
        let mut attempt = 0;
        loop {
            assert!(
                began.elapsed() < Duration::from_secs(1),
                "secondary clipboard acquisition exceeded one second"
            );
            attempt += 1;
            check_clipboard_ownership();
            assert!(
                same_generation(owner, sequence),
                "secondary read output owner/generation changed before acquisition"
            );
            if OpenClipboard(null_mut()) == 0 {
                let error = GetLastError();
                SECONDARY_BUSY_OPENS.fetch_add(1, Ordering::AcqRel);
                writeln!(log,"{}",json!({"kind":"secondary_clipboard_busy","cycle":CURRENT_CYCLE.load(Ordering::Acquire),
                    "attempt":attempt,"format":format,"output_sequence":sequence,"win32_error":error,"clipboard":clipboard_metadata()})).unwrap();
                log.flush().unwrap();
                assert!(
                    secondary_busy_retry_allowed(
                        true,
                        same_generation(owner, sequence),
                        began.elapsed()
                    ),
                    "secondary clipboard acquisition changed or exceeded one second"
                );
                idle_for(Duration::from_millis(5));
                continue;
            }
            if !same_generation(owner, sequence) {
                CloseClipboard();
                panic!("secondary read output owner/generation changed inside lock");
            }
            let data = GetClipboardData(format);
            if data.is_null() {
                let error = GetLastError();
                CloseClipboard();
                panic!("required secondary clipboard format missing: format={format:#x} win32_error={error}");
            }
            let bytes = GlobalSize(data);
            if bytes > 20 * 1024 * 1024 {
                CloseClipboard();
                panic!("secondary clipboard format exceeds fixture bound");
            }
            let ptr = GlobalLock(data);
            if ptr.is_null() {
                let error = GetLastError();
                CloseClipboard();
                panic!(
                    "secondary format memory lock failed: format={format:#x} win32_error={error}"
                );
            }
            let payload = std::slice::from_raw_parts(ptr.cast::<u8>(), bytes).to_vec();
            GlobalUnlock(data);
            let closed = CloseClipboard();
            check(closed, "close pinned secondary format");
            assert!(
                same_generation(owner, sequence),
                "secondary read output owner/generation changed after lock"
            );
            // Acquiring ends the retry path. Missing formats or caller content
            // mismatches fail immediately; never poll until data matches.
            return payload;
        }
    }
    struct PasteAck {
        attempts: u32,
        empty_failures: u32,
        busy_opens: u32,
        elapsed_ms: f64,
    }
    fn paste_retry_allowed(
        empty: bool,
        same_owned_generation: bool,
        attempt: u32,
        elapsed: Duration,
    ) -> bool {
        empty && same_owned_generation && attempt < 8 && elapsed < Duration::from_secs(1)
    }
    unsafe fn read_owned_editor(editor: HWND) -> (String, i32, u32) {
        let mut pid = 0;
        GetWindowThreadProcessId(editor, &mut pid);
        assert_eq!(pid, std::process::id(), "read only the fixture-owned EDIT");
        let mut content = vec![0u16; 4096];
        SetLastError(0);
        let count = GetWindowTextW(editor, content.as_mut_ptr(), 4096);
        let error = GetLastError();
        (
            String::from_utf16_lossy(&content[..count as usize]),
            count,
            error,
        )
    }
    unsafe fn same_generation(owner: HWND, sequence: u32) -> bool {
        GetClipboardOwner() == owner && GetClipboardSequenceNumber() == sequence
    }
    unsafe fn acknowledge_editor_paste(
        editor: HWND,
        owner: HWND,
        sequence: u32,
        expected: &str,
        cycle: u64,
        log: &mut impl Write,
        mut on_empty: impl FnMut(),
    ) -> PasteAck {
        let began = Instant::now();
        let mut attempt = 0;
        let mut empty_failures = 0;
        let mut busy_opens = 0;
        loop {
            attempt += 1;
            assert!(
                same_generation(owner, sequence),
                "owned output generation changed before EDIT paste"
            );
            assert!(
                read_owned_editor(editor).0.is_empty(),
                "never replay paste into a nonempty destination"
            );
            send(editor, WM_PASTE, 0, 0);
            check_clipboard_ownership();
            let metadata = clipboard_metadata();
            let (actual, count, text_error) = read_owned_editor(editor);
            let unchanged = same_generation(owner, sequence);
            writeln!(log,"{}",json!({"cycle":cycle,"attempt":attempt,"kind":"paste",
                "output_sequence":sequence,"clipboard_after_paste":metadata,"same_owned_generation":unchanged,
                "editor_hwnd":format!("{editor:p}"),"editor_pid":std::process::id(),
                "expected_utf16_length":expected.encode_utf16().count(),"actual_utf16_length":count,
                "get_text_win32_error":text_error,"actual_empty":actual.is_empty(),
                "actual_synthetic_cycle":synthetic_cycle(&actual),"exact":actual==expected})).unwrap();
            log.flush().unwrap();
            assert!(
                unchanged,
                "owned output generation changed during EDIT paste"
            );
            if actual == expected {
                assert!(
                    began.elapsed() <= Duration::from_secs(1),
                    "owned EDIT acknowledgement exceeded one second"
                );
                return PasteAck {
                    attempts: attempt,
                    empty_failures,
                    busy_opens,
                    elapsed_ms: began.elapsed().as_secs_f64() * 1000.0,
                };
            }
            assert!(
                actual.is_empty(),
                "nonempty EDIT mismatch fails immediately: attempt={attempt} expected_utf16={} actual_utf16={count}; copied contents omitted",expected.encode_utf16().count()
            );
            empty_failures += 1;
            EDITOR_EMPTY_PASTES.fetch_add(1, Ordering::AcqRel);
            assert!(
                paste_retry_allowed(true, unchanged, attempt, began.elapsed()),
                "empty EDIT paste exhausted bounded exact-generation retry"
            );
            on_empty();
            // A one-shot native EDIT can lose OpenClipboard to another reader.
            // Only an empty destination may retry, after revalidating this exact
            // synthetic output under the clipboard lock. No wrong text replay.
            loop {
                assert!(
                    paste_retry_allowed(
                        true,
                        same_generation(owner, sequence),
                        attempt,
                        began.elapsed()
                    ),
                    "owned clipboard changed or retry deadline exceeded"
                );
                if OpenClipboard(editor) == 0 {
                    let error = GetLastError();
                    busy_opens += 1;
                    EDITOR_BUSY_OPENS.fetch_add(1, Ordering::AcqRel);
                    writeln!(
                        log,
                        "{}",
                        json!({"cycle":cycle,"attempt":attempt,"kind":"clipboard_busy",
                        "win32_error":error,"clipboard":clipboard_metadata()})
                    )
                    .unwrap();
                    log.flush().unwrap();
                    idle_for(Duration::from_millis(5));
                    continue;
                }
                let unchanged = same_generation(owner, sequence);
                if !unchanged {
                    CloseClipboard();
                    panic!("clipboard changed before exact retry validation");
                }
                let expected_bytes = unicode(expected);
                let data = GetClipboardData(13);
                let mut exact = false;
                if !data.is_null() && GlobalSize(data) >= expected_bytes.len() {
                    let ptr = GlobalLock(data);
                    if !ptr.is_null() {
                        exact = std::slice::from_raw_parts(ptr.cast::<u8>(), expected_bytes.len())
                            == expected_bytes;
                        GlobalUnlock(data);
                    }
                }
                let closed = CloseClipboard();
                check(closed, "close exact retry validation");
                assert!(
                    exact,
                    "unchanged owned clipboard failed exact synthetic payload validation"
                );
                break;
            }
        }
    }
    fn history(profile: &Path) -> Option<Value> {
        check_clipboard_ownership();
        serde_json::from_slice(&fs::read(profile.join("clips.json")).ok()?).ok()
    }
    fn newest_matches(data: &Value, expected: &Value) -> Option<Value> {
        let clip = data["clips"].as_array()?.first()?;
        let matches = if expected["image"].is_object() {
            clip["image"] == expected["image"]
        } else {
            clip["text"] == expected["text"] && clip["formats"] == expected["formats"]
        };
        matches.then(|| clip.clone())
    }
    #[test]
    fn old_image_cannot_acknowledge_a_new_capture_before_it_reaches_the_front() {
        let image = json!({"width":1,"height":1,"png_b64":"synthetic"});
        let expected = json!({"image":image});
        let old = json!({"id":1,"image":image});
        let text = json!({"id":2,"text":"newer synthetic","formats":null});
        assert!(newest_matches(&json!({"clips":[text,old]}), &expected).is_none());
        assert_eq!(
            newest_matches(&json!({"clips":[old,text]}), &expected),
            Some(old)
        );
    }
    unsafe fn accepted(main: HWND, profile: &Path, expected: &Value) -> Value {
        wait("exact synthetic capture persisted", || {
            send(main, WM_QUERYENDSESSION, 0, 0);
            let data = history(profile)?;
            newest_matches(&data, expected)
        })
    }
    #[derive(Clone)]
    struct Sample {
        seconds: f64,
        private: u64,
        handles: u32,
        gdi: u32,
        threads: u32,
    }
    type MonitorResult = (Vec<Sample>, u64, f64, u64);
    struct Monitor {
        stop: Arc<AtomicBool>,
        phase: Arc<AtomicU32>,
        join: Option<thread::JoinHandle<MonitorResult>>,
    }
    impl Drop for Monitor {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }
    unsafe fn resources(process: HANDLE, pid: u32) -> (Memory, u32, u32, u32) {
        let mut memory = Memory {
            cb: size_of::<Memory>() as u32,
            ..Default::default()
        };
        check(
            K32GetProcessMemoryInfo(process, &mut memory, size_of::<Memory>() as u32),
            "private memory counters",
        );
        let mut handles = 0;
        check(GetProcessHandleCount(process, &mut handles), "handle count");
        let snapshot = CreateToolhelp32Snapshot(4, 0);
        assert_ne!(snapshot, INVALID_HANDLE_VALUE);
        let mut entry: ThreadEntry = zeroed();
        entry.size = size_of::<ThreadEntry>() as u32;
        let mut ok = Thread32First(snapshot, &mut entry);
        let mut threads = 0;
        while ok != 0 {
            if entry.owner == pid {
                threads += 1;
            }
            ok = Thread32Next(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        assert!(handles > 0 && threads > 0, "valid resource counters");
        (memory, handles, GetGuiResources(process, 0), threads)
    }
    impl Monitor {
        unsafe fn start(child: &Process, main: HWND, out: &Path) -> Self {
            let stop = Arc::new(AtomicBool::new(false));
            let phase = Arc::new(AtomicU32::new(0));
            let (stopper, phase_reader) = (stop.clone(), phase.clone());
            let (process, pid, hwnd) = (
                child.info.hProcess as usize,
                child.info.dwProcessId,
                main as usize,
            );
            let file = File::create(out.join("samples.jsonl")).unwrap();
            let slow_file = File::create(out.join("slow-probes.jsonl")).unwrap();
            let context_path = out.join("monitor-runtime.json");
            let ui_thread_id = GetWindowThreadProcessId(main, null_mut());
            let join = thread::spawn(move || {
                let mut file = BufWriter::new(file);
                let mut slow_file = BufWriter::new(slow_file);
                struct QueryThread(HANDLE);
                impl Drop for QueryThread {
                    fn drop(&mut self) {
                        unsafe {
                            CloseHandle(self.0);
                        }
                    }
                }
                let ui_thread = QueryThread(OpenThread(
                    THREAD_QUERY_LIMITED_INFORMATION,
                    0,
                    ui_thread_id,
                ));
                assert!(
                    !ui_thread.0.is_null(),
                    "query only the owned child UI thread"
                );
                fs::write(context_path,json!({"observer_thread":GetCurrentThreadId(),"target_ui_thread":ui_thread_id,
                    "helper":affinity_context(GetCurrentProcess()),"target":affinity_context(process as HANDLE),
                    "cpu_sampling":"GetThreadTimes before and after each probe; diagnostics written only for missed probes"}).to_string()).unwrap();
                let start = Instant::now();
                let mut next = Instant::now();
                let mut samples = Vec::new();
                let mut misses = 0;
                let mut max_ms = 0.0f64;
                let mut beats = 0;
                let mut previous_end = start;
                let mut previous_sample = Value::Null;
                while !stopper.load(Ordering::Acquire) {
                    check_clipboard_ownership();
                    let phase_start = phase_reader.load(Ordering::Acquire);
                    let cycle_start = CURRENT_CYCLE.load(Ordering::Acquire);
                    let stage_start = CURRENT_STAGE.load(Ordering::Acquire);
                    let active_start = *ACTIVE_COMMAND.lock().unwrap_or_else(|p| p.into_inner());
                    let target_cpu_before = thread_cpu_ms(ui_thread.0);
                    let observer_cpu_before = thread_cpu_ms(GetCurrentThread());
                    let observer_core_start = GetCurrentProcessorNumber();
                    let start_utc_us = utc_us();
                    let began = Instant::now();
                    let prior_gap_ms = began.duration_since(previous_end).as_secs_f64() * 1000.0;
                    let mut result = 0;
                    SetLastError(0);
                    let response = SendMessageTimeoutW(
                        hwnd as HWND,
                        WM_NULL,
                        0,
                        0,
                        SMTO_ABORTIFHUNG,
                        100,
                        &mut result,
                    ) != 0;
                    let error = GetLastError();
                    let elapsed = began.elapsed();
                    previous_end = began + elapsed;
                    let end_utc_us = utc_us();
                    let target_cpu_after = thread_cpu_ms(ui_thread.0);
                    let observer_cpu_after = thread_cpu_ms(GetCurrentThread());
                    let ms = elapsed.as_secs_f64() * 1000.0;
                    max_ms = max_ms.max(ms);
                    beats += 1;
                    if heartbeat_missed(response, elapsed) {
                        misses += 1;
                        writeln!(slow_file,"{}",json!({"probe":beats,"responded":response,"win32_error":error,"reply_value":result,
                            "elapsed_ms":ms,"budget_ms":100,"start_utc_us":start_utc_us,"end_utc_us":end_utc_us,
                            "probe_start_seconds":began.duration_since(start).as_secs_f64(),"probe_end_seconds":previous_end.duration_since(start).as_secs_f64(),
                            "previous_probe_gap_ms":prior_gap_ms,"phase_start":phase_start,"phase_end":phase_reader.load(Ordering::Acquire),
                            "cycle_start":cycle_start,"cycle_end":CURRENT_CYCLE.load(Ordering::Acquire),
                            "stage_start":stage_start,"stage_end":CURRENT_STAGE.load(Ordering::Acquire),
                            "active_command_start":active_command_value(active_start),"active_command_end":active_command_value(*ACTIVE_COMMAND.lock().unwrap_or_else(|p|p.into_inner())),
                            "target_ui_cpu_ms_before":target_cpu_before,"target_ui_cpu_ms_after":target_cpu_after,
                            "target_ui_cpu_ms_delta":target_cpu_after.zip(target_cpu_before).map(|(a,b)|a-b),
                            "observer_cpu_ms_delta":observer_cpu_after.zip(observer_cpu_before).map(|(a,b)|a-b),
                            "observer_core_start":observer_core_start,"observer_core_end":GetCurrentProcessorNumber(),
                            "helper":affinity_context(GetCurrentProcess()),"target":affinity_context(process as HANDLE),
                            "previous_sample":previous_sample})).unwrap();
                        slow_file.flush().unwrap();
                    }
                    if Instant::now() >= next {
                        let (memory, handles, gdi, threads) = resources(process as HANDLE, pid);
                        let mut times: [FILETIME; 4] = zeroed();
                        check(
                            GetProcessTimes(
                                process as HANDLE,
                                &mut times[0],
                                &mut times[1],
                                &mut times[2],
                                &mut times[3],
                            ),
                            "CPU time",
                        );
                        let cpu_ms: f64 = times[2..]
                            .iter()
                            .map(|t| {
                                (((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64) as f64
                                    / 10000.0
                            })
                            .sum();
                        let seconds = start.elapsed().as_secs_f64();
                        previous_sample = json!({"seconds":seconds,"cpu_ms":cpu_ms,"phase":phase_reader.load(Ordering::Acquire),
                            "private_bytes":memory.private,"working_set":memory.ws,"handles":handles,"gdi":gdi,"threads":threads});
                        writeln!(file,"{}",json!({"seconds":seconds,"phase":phase_reader.load(Ordering::Acquire),
                            "cpu_ms":cpu_ms,"private_bytes":memory.private,"working_set":memory.ws,"handles":handles,
                            "gdi":gdi,"threads":threads,"heartbeats":beats,"missed_100ms":misses,"max_reply_ms":max_ms})).unwrap();
                        file.flush().unwrap();
                        samples.push(Sample {
                            seconds,
                            private: memory.private as u64,
                            handles,
                            gdi,
                            threads,
                        });
                        next = Instant::now() + Duration::from_secs(1);
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                (samples, misses, max_ms, beats)
            });
            Self {
                stop,
                phase,
                join: Some(join),
            }
        }
        fn finish(mut self) -> MonitorResult {
            self.stop.store(true, Ordering::Release);
            self.join.take().unwrap().join().unwrap()
        }
    }
    fn median(mut values: Vec<u64>) -> u64 {
        values.sort_unstable();
        values[values.len() / 2]
    }
    fn trends(samples: &[Sample], warmup: f64) -> Value {
        let after: Vec<_> = samples.iter().filter(|s| s.seconds >= warmup).collect();
        if after.len() < 120 {
            return json!({"evaluated":false,"reason":"requires at least 120 post-warmup samples"});
        }
        let width = (after.len() / 4).clamp(30, 600);
        let first = &after[..width];
        let last = &after[after.len() - width..];
        let delta = |field: fn(&Sample) -> u64| {
            median(last.iter().map(|s| field(s)).collect()) as i64
                - median(first.iter().map(|s| field(s)).collect()) as i64
        };
        let private = delta(|s| s.private);
        let handles = delta(|s| s.handles as u64);
        let gdi = delta(|s| s.gdi as u64);
        let threads = delta(|s| s.threads as u64);
        json!({"evaluated":true,"warmup_seconds":warmup,"window_samples":width,"private_growth_bytes":private,
            "handle_growth":handles,"gdi_growth":gdi,"thread_growth":threads,
            "limits":{"private_growth_bytes":33554432,"handles":8,"gdi":8,"threads":2},
            "passed":private<=33554432&&handles<=8&&gdi<=8&&threads<=2})
    }
    fn acceptance_passed(
        cancelled: bool,
        missed_heartbeats: u64,
        slow_mutating_dispatches: u64,
        trend: &Value,
    ) -> bool {
        !cancelled
            && missed_heartbeats == 0
            && slow_mutating_dispatches == 0
            && trend["passed"] == true
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn core_isolation_reserves_initial_lowest_bit_and_requires_spare_core() {
            assert_eq!(select_core_isolation(0), None);
            assert_eq!(select_core_isolation(1), None);
            let cores = select_core_isolation(0b1010).unwrap();
            assert_eq!(cores.app, 0b0010);
            assert_eq!(cores.helper, 0b1000);
            assert_eq!(cores.app & cores.helper, 0);
            assert_eq!(cores.app | cores.helper, cores.initial);
            assert_eq!(select_core_isolation(0b1111).unwrap().app, 1);
        }
        #[test]
        fn heartbeat_budget_stays_exactly_one_hundred_ms_including_late_success() {
            assert!(!heartbeat_missed(true, Duration::from_millis(100)));
            assert!(heartbeat_missed(true, Duration::from_micros(100001)));
            assert!(heartbeat_missed(false, Duration::from_millis(1)));
        }
        #[test]
        fn paste_retry_is_empty_only_generation_bound_and_time_bounded() {
            assert!(paste_retry_allowed(true, true, 1, Duration::from_millis(1)));
            assert!(!paste_retry_allowed(
                false,
                true,
                1,
                Duration::from_millis(1)
            ));
            assert!(!paste_retry_allowed(
                true,
                false,
                1,
                Duration::from_millis(1)
            ));
            assert!(!paste_retry_allowed(
                true,
                true,
                8,
                Duration::from_millis(1)
            ));
            assert!(!paste_retry_allowed(true, true, 1, Duration::from_secs(1)));
        }
        #[test]
        fn secondary_read_retries_only_busy_pinned_generation_within_deadline() {
            assert!(secondary_busy_retry_allowed(true, true, Duration::ZERO));
            assert!(
                !secondary_busy_retry_allowed(false, true, Duration::ZERO),
                "missing/wrong acquired data is never a retry"
            );
            assert!(!secondary_busy_retry_allowed(true, false, Duration::ZERO));
            assert!(!secondary_busy_retry_allowed(
                true,
                true,
                Duration::from_secs(1)
            ));
        }
        #[test]
        #[ignore = "explicit synthetic desktop clipboard test; requires CLIPCAT_SOAK_CONTROLLED_DESKTOP=1"]
        fn native_edit_contention_replays_only_empty_unchanged_synthetic_generation() {
            assert_eq!(
                std::env::var("CLIPCAT_SOAK_CONTROLLED_DESKTOP").as_deref(),
                Ok("1"),
                "explicit desktop authorization required"
            );
            let path = std::env::var_os("CLIPCAT_SOAK_CONTROLLED_EVIDENCE")
                .expect("controlled fixture needs local trace path");
            let mut trace = BufWriter::new(
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .unwrap(),
            );
            unsafe {
                let make_window = |class: &str| {
                    CreateWindowExW(
                        0,
                        wz(class).as_ptr(),
                        wz("").as_ptr(),
                        if class == "EDIT" {
                            ES_MULTILINE as u32
                        } else {
                            0
                        },
                        0,
                        0,
                        if class == "EDIT" { 640 } else { 0 },
                        if class == "EDIT" { 480 } else { 0 },
                        if class == "STATIC" {
                            HWND_MESSAGE
                        } else {
                            null_mut()
                        },
                        null_mut(),
                        null_mut(),
                        null(),
                    )
                };
                let owner = make_window("STATIC");
                let editor = make_window("EDIT");
                assert!(!owner.is_null() && !editor.is_null());
                let text = "ClipCat synthetic soak 000001 한글 English";
                put(owner, &[(13, unicode(text))]);
                let sequence = GetClipboardSequenceNumber();
                let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(0);
                let (release_tx, release_rx) = std::sync::mpsc::sync_channel(0);
                let mut reader = Some(thread::spawn(move || {
                    let reader = CreateWindowExW(
                        0,
                        wz("STATIC").as_ptr(),
                        wz("").as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        null_mut(),
                        null_mut(),
                        null(),
                    );
                    assert!(!reader.is_null());
                    let until = Instant::now() + Duration::from_secs(1);
                    while OpenClipboard(reader) == 0 {
                        assert!(
                            Instant::now() < until,
                            "known reader could not acquire clipboard"
                        );
                        thread::sleep(Duration::from_millis(1));
                    }
                    ready_tx.send(reader as usize).unwrap();
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                    check(CloseClipboard(), "release known synthetic reader");
                    DestroyWindow(reader);
                }));
                let reader_hwnd = ready_rx.recv().unwrap() as HWND;
                assert_eq!(GetOpenClipboardWindow(), reader_hwnd);
                let mut negative_seen = false;
                let ack =
                    acknowledge_editor_paste(editor, owner, sequence, text, 1, &mut trace, || {
                        if negative_seen {
                            return;
                        }
                        assert_eq!(GetOpenClipboardWindow(), reader_hwnd);
                        assert!(read_owned_editor(editor).0.is_empty());
                        assert!(same_generation(owner, sequence));
                        negative_seen = true;
                        release_tx.send(()).unwrap();
                        reader.take().unwrap().join().unwrap();
                    });
                assert!(negative_seen);
                assert!(ack.attempts >= 2);
                assert!(ack.empty_failures >= 1);
                assert_eq!(read_owned_editor(editor).0, text);
                assert!(same_generation(owner, sequence));
                trace.flush().unwrap();
                DestroyWindow(editor);
                DestroyWindow(owner);
            }
        }
        #[test]
        fn ownership_checkpoint_has_no_capturable_format() {
            // Shipping capture recognizes Unicode, DIB/DIBV5, PNG, HTML and RTF.
            // Registered atom numbers are dynamic; this fixture assigns each a
            // distinct ID and proves checkpoint publication contains none.
            let capture_formats = [13, 8, 17, 0xc001, 0xc002, 0xc003];
            let checkpoint = ownership_checkpoint(0xc123);
            assert_eq!(checkpoint.len(), 1);
            assert!(checkpoint
                .iter()
                .all(|(format, _)| !capture_formats.contains(format)));
            assert!(!["PNG", "HTML Format", "Rich Text Format"].contains(&CHECKPOINT_FORMAT));
            assert!(!checkpoint[0].1.is_empty());
        }
        #[test]
        #[should_panic(expected = "registered checkpoint format")]
        fn ownership_checkpoint_rejects_standard_text_format() {
            ownership_checkpoint(13);
        }
        #[test]
        fn ownership_watchdog_observes_before_return_and_joins_on_drop() {
            struct ProbeLifetime(Arc<AtomicBool>);
            impl Drop for ProbeLifetime {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::Release);
                }
            }
            let hits = Arc::new(AtomicU32::new(0));
            let finished = Arc::new(AtomicBool::new(false));
            let lifetime = ProbeLifetime(finished.clone());
            let observed = hits.clone();
            let watchdog = OwnershipWatchdog::start(move || {
                let _keep_alive = &lifetime;
                observed.fetch_add(1, Ordering::AcqRel);
            });
            assert!(
                hits.load(Ordering::Acquire) >= 1,
                "watchdog ready before child work"
            );
            assert!(!finished.load(Ordering::Acquire));
            drop(watchdog);
            assert!(
                finished.load(Ordering::Acquire),
                "joined after final child exit"
            );
        }
        #[test]
        fn first_failure_survives_cleanup_followup_and_synthetic_cycles_are_classified_without_text_logs(
        ) {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "clipcat-soak-first-failure-{}-{nonce}.json",
                std::process::id()
            ));
            let first = json!({"panic":"owned editor mismatch","cycle":14});
            assert!(preserve_first_failure(&path, &first).unwrap());
            assert!(!preserve_first_failure(&path, &json!({"panic":"cleanup followup"})).unwrap());
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
                first
            );
            fs::remove_file(path).unwrap();
            assert_eq!(
                synthetic_cycle("ClipCat synthetic soak 000014 한글 English"),
                Some(14)
            );
            assert_eq!(synthetic_cycle("unrecognized data must be omitted"), None);
        }
        #[test]
        fn interactive_mode_requires_exact_explicit_final_argument() {
            let base: Vec<String> = ["windows_soak", "binary", "output", "1", "0", "normal"]
                .into_iter()
                .map(String::from)
                .collect();
            assert_eq!(isolation_mode(&base), Ok(IsolationMode::Private));
            let mut interactive = base.clone();
            interactive.push("interactive".into());
            assert_eq!(isolation_mode(&interactive), Ok(IsolationMode::Interactive));
            for extra in ["--interactive", "true", "shared-clipboard", "private", ""] {
                let mut invalid = base.clone();
                invalid.push(extra.into());
                assert!(isolation_mode(&invalid).is_err());
            }
            interactive.push("interactive".into());
            assert!(isolation_mode(&interactive).is_err());
        }
        fn series(growth: u64) -> Vec<Sample> {
            (0..240)
                .map(|n| Sample {
                    seconds: n as f64,
                    private: 100_000_000 + if n >= 120 { growth } else { 0 },
                    handles: 100,
                    gdi: 20,
                    threads: 5,
                })
                .collect()
        }
        #[test]
        fn resource_gate_accepts_stable_and_rejects_unbounded_memory() {
            assert_eq!(trends(&series(0), 0.0)["passed"], true);
            assert_eq!(trends(&series(33_554_432), 0.0)["passed"], true);
            assert_eq!(trends(&series(33_554_433), 0.0)["passed"], false);
            let stable = trends(&series(0), 0.0);
            assert!(acceptance_passed(false, 0, 0, &stable));
            assert!(
                !acceptance_passed(false, 0, 1, &stable),
                "one slow mutating dispatch fails despite responsive WM_NULL"
            );
            assert!(!acceptance_passed(false, 1, 0, &stable));
        }
        #[test]
        fn short_observations_do_not_claim_soak_acceptance() {
            assert_eq!(trends(&series(0), 180.0)["evaluated"], false);
        }
        #[test]
        fn resource_gate_rejects_handle_and_gdi_growth() {
            let mut samples = series(0);
            for sample in &mut samples[120..] {
                sample.handles += 9;
                sample.gdi += 9;
            }
            let result = trends(&samples, 0.0);
            assert_eq!(result["passed"], false);
            assert_eq!(result["handle_growth"], 9);
            assert_eq!(result["gdi_growth"], 9);
        }
    }
    pub fn run() {
        unsafe {
            let args: Vec<String> = std::env::args().collect();
            let isolation = isolation_mode(&args).expect("explicit isolation mode argument");
            let interactive = isolation == IsolationMode::Interactive;
            let source_binary = fs::canonicalize(&args[1]).unwrap();
            let out = PathBuf::from(&args[2]);
            let seconds: u64 = args[3].parse().unwrap();
            let warmup: u64 = args[4].parse().unwrap();
            assert!((1..=86400).contains(&seconds));
            assert!(matches!(args[5].as_str(), "normal" | "constrained"));
            let constrained = args[5] == "constrained";
            fs::create_dir_all(&out).unwrap();
            let cores = constrained.then(|| isolate_observer_cores(&out));
            fs::write(
                out.join("execution-token.json"),
                execution_token().to_string(),
            )
            .unwrap();
            *COMMAND_LOG.lock().unwrap_or_else(|p| p.into_inner()) = Some(BufWriter::new(
                File::create(out.join("commands.jsonl")).unwrap(),
            ));
            let failure_dir = out.clone();
            let previous_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                let payload = json!({"passed":false,"panic":info.to_string(),
                    "cycle":CURRENT_CYCLE.load(Ordering::Acquire),"stage":CURRENT_STAGE.load(Ordering::Acquire),
                    "thread_id":GetCurrentThreadId(),"clipboard":clipboard_metadata()});
                if matches!(
                    preserve_first_failure(&failure_dir.join("failure.json"), &payload),
                    Ok(false)
                ) {
                    if let Ok(mut file) = OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(failure_dir.join("failure-followups.jsonl"))
                    {
                        let _ = writeln!(file, "{payload}");
                    }
                }
                previous_hook(info);
            }));
            let profile = out.join("profile");
            assert!(!profile.exists(), "refuse to reuse any existing profile");
            fs::create_dir(&profile).unwrap();
            // Run byte-identical copied candidate bytes. Shipping startup's .old
            // cleanup then cannot touch anything beside the original executable.
            let binary = out.join("clipcat-under-test.exe");
            fs::copy(&source_binary, &binary).unwrap();
            let binary = fs::canonicalize(binary).unwrap();
            fs::write(
                profile.join("state.json"),
                json!({"auto_update":false,"sound_mode":0,"onboarded":true,
            "lang":"en","paste_on_select":false,"panel_autoclose":true,"scale_idx":1,
            "has_pos":true,"pos_x":200,"pos_y":400})
                .to_string(),
            )
            .unwrap();
            std::env::set_var("CLIPCAT_CONFIG_DIR", &profile);
            // Probe only the named singleton. Never enumerate, inspect or stop other apps.
            let existing = OpenMutexW(0x00100000, 0, wz("Local\\ClipCat-Singleton").as_ptr());
            if !existing.is_null() {
                CloseHandle(existing);
                panic!("another ClipCat owns the session singleton; it was left untouched");
            }
            // Shipping startup migrates the old named Run value. Refuse this rare
            // profile before launching so acceptance never edits user autostart.
            let mut run_key = null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                wz("Software\\Microsoft\\Windows\\CurrentVersion\\Run").as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut run_key,
            ) == 0
            {
                let legacy = RegQueryValueExW(
                    run_key,
                    wz("DeskCat").as_ptr(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                ) == 0;
                RegCloseKey(run_key);
                assert!(
                    !legacy,
                    "legacy DeskCat autostart exists; refusal protects the user's registry"
                );
            }
            let (station_name, desktop_name) = if interactive {
                eprintln!("INTERACTIVE SOAK: foreground windows and shared clipboard will be used. Keep the PC exclusive for the entire run; previous clipboard data will be overwritten without reading or saving it.");
                fs::write(
                    out.join("isolation-preflight.json"),
                    json!({
                        "isolation":"foreground_shared_clipboard","explicit_opt_in":true,
                        "private_station_created":false,"private_desktop_created":false,
                        "screen_and_clipboard_exclusive_required":true,
                        "child_started":false,"prior_clipboard_read":false
                    })
                    .to_string(),
                )
                .unwrap();
                (String::new(), String::new())
            } else {
                // A noninteractive station needs clipboard, atoms, read attributes,
                // desktop creation/enumeration only. Do not request READSCREEN,
                // WRITEATTRIBUTES, WRITE_DAC, WRITE_OWNER or desktop input hooks.
                // https://learn.microsoft.com/windows/win32/winstation/window-station-security-and-access-rights
                const STATION_ACCESS: u32 = 0x002f;
                const DESKTOP_ACCESS: u32 = 0x00c7;
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos();
                let station_name = format!("ClipCatSoak{}-{nonce:x}", std::process::id());
                let station =
                    CreateWindowStationW(wz(&station_name).as_ptr(), 1, STATION_ACCESS, null());
                let station_error = if station.is_null() { GetLastError() } else { 0 };
                fs::write(
                    out.join("isolation-preflight.json"),
                    json!({
                        "station_name":station_name,"station_access":STATION_ACCESS,
                        "desktop_access":DESKTOP_ACCESS,"create_only":true,
                        "station_created":!station.is_null(),"station_error":station_error,
                        "interactive_clipboard_accessed":false,"child_started":false
                    })
                    .to_string(),
                )
                .unwrap();
                assert!(
                    !station.is_null(),
                    "private station (minimal rights {STATION_ACCESS:#x}): {}",
                    std::io::Error::from_raw_os_error(station_error as i32)
                );
                check(
                    SetProcessWindowStation(station),
                    "assign private window station",
                );
                let desktop = CreateDesktopW(
                    wz("soak").as_ptr(),
                    null(),
                    null(),
                    0,
                    DESKTOP_ACCESS,
                    null(),
                );
                assert!(
                    !desktop.is_null(),
                    "private desktop (minimal rights {DESKTOP_ACCESS:#x}): {}",
                    std::io::Error::last_os_error()
                );
                check(SetThreadDesktop(desktop), "assign private desktop");
                // Station/desktop handles intentionally stay alive until process exit;
                // no restoration or SwitchDesktop is needed for an invisible station.
                let desktop_name = format!("{station_name}\\soak");
                (station_name, desktop_name)
            };
            let source_class_name = wz("ClipCatSoakSyntheticSource");
            let module = GetModuleHandleW(null());
            let mut source_class: WNDCLASSW = zeroed();
            source_class.hInstance = module;
            source_class.lpfnWndProc = Some(source_proc);
            source_class.lpszClassName = source_class_name.as_ptr();
            assert_ne!(RegisterClassW(&source_class), 0, "synthetic source class");
            let owner = CreateWindowExW(
                0,
                source_class_name.as_ptr(),
                wz("ClipCat synthetic source").as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                module,
                null(),
            );
            assert!(!owner.is_null());
            let ownership_format = RegisterClipboardFormatW(wz(CHECKPOINT_FORMAT).as_ptr());
            if interactive {
                // Replace unknown prior data without opening it for reading,
                // BEFORE the product listener can observe the clipboard.
                put(owner, &ownership_checkpoint(ownership_format));
                CHECK_SHARED_CLIPBOARD.store(true, Ordering::Release);
            }
            // This independent 10 ms watcher starts before first child resume,
            // spans fixture compression and both graceful shutdown/restarts,
            // and is not stopped when the UI-heartbeat monitor finishes.
            let ownership_watchdog =
                interactive.then(|| OwnershipWatchdog::start(check_clipboard_ownership));
            let child = Process::launch(&binary, &desktop_name, constrained, cores, &out);
            let main = main_window(&child);
            let editor = CreateWindowExW(
                0,
                wz("EDIT").as_ptr(),
                wz("").as_ptr(),
                ES_MULTILINE as u32,
                0,
                0,
                640,
                480,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!editor.is_null());
            let png_format = RegisterClipboardFormatW(wz("PNG").as_ptr());
            let html_format = RegisterClipboardFormatW(wz("HTML Format").as_ptr());
            let rtf_format = RegisterClipboardFormatW(wz("Rich Text Format").as_ptr());
            let mut pixels = tiny_skia::Pixmap::new(2048, 1536).unwrap();
            let mut noise = 0x92ab_cdef_u32;
            for pixel in pixels.data_mut().chunks_exact_mut(4) {
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                pixel.copy_from_slice(&[noise as u8, (noise >> 8) as u8, (noise >> 16) as u8, 255]);
            }
            let image = ClipImage::from_pixmap(&pixels).unwrap();
            let png = b64_decode(&image.png_b64).unwrap();
            drop(pixels);
            let mut events = BufWriter::new(File::create(out.join("events.jsonl")).unwrap());
            let mut editor_acks =
                BufWriter::new(File::create(out.join("editor-acks.jsonl")).unwrap());
            fs::write(out.join("manifest.json"),json!({"binary":binary,"source_binary":source_binary,"seconds":seconds,"warmup_seconds":warmup,
            "mode":args[5],"window_station":station_name,"clipboard_isolated":!interactive,
            "isolation":if interactive{"foreground_shared_clipboard"}else{"private_station_private_clipboard"},
            "interactive_explicit_opt_in":interactive,"screen_and_clipboard_exclusive_required":interactive,
            "profile_local_only":true,"prior_clipboard_read":false,"heartbeat_budget_ms":100,
            "editor_empty_retry":{"max_attempts":8,"deadline_ms":1000,"requires":"empty owned EDIT and unchanged exact owned synthetic output generation; every failure logged; nonempty mismatch or changed owner/sequence fails immediately"},
            "secondary_read_retry":{"deadline_ms":1000,"requires":"OpenClipboard busy only; acknowledged output owner/sequence pinned before and inside lock; missing formats or wrong data fail immediately; every busy acquisition logged"},
            "mutating_dispatch_budget_ms":100,"mutating_dispatch_rule":"any send() message except WM_NULL or WM_QUERYENDSESSION exceeding 100 ms fails acceptance",
            "mutating_dispatch_messages":{"WM_MBUTTONUP":WM_MBUTTONUP,"WM_KEYDOWN":WM_KEYDOWN,"WM_CHAR":WM_CHAR,"WM_HOTKEY":WM_HOTKEY,"WM_LBUTTONDOWN":WM_LBUTTONDOWN,"WM_LBUTTONUP":WM_LBUTTONUP,"WM_PASTE":WM_PASTE},
            "session_query_scope":"WM_QUERYENDSESSION excluded from mutating gate; commands.jsonl logs its elapsed time; continuous WM_NULL heartbeat measures workload query blocking; post-monitor shutdown/restart queries are logged separately",
            "ownership_watchdog_interval_ms":if interactive{Some(10)}else{None},
            "ownership_checkpoint_format":CHECKPOINT_FORMAT,"ownership_checkpoint_capturable":false,
            "heartbeat_interval_ms":10,"sample_interval_seconds":1,"memory_limit_mib":if constrained{Some(512)}else{None},
            "affinity_logical_cpus":if constrained{Some(1)}else{None},"priority":if constrained{"below_normal"}else{"normal"},
            "core_isolation":cores.map(|c|json!({"initial_available_mask":c.initial,"helper_actual_mask":c.helper,"reserved_app_mask":c.app})),
            "slow_probe_diagnostics":{"file":"slow-probes.jsonl","logging":"only failed or over-100ms probes","thread_cpu_sampling":"GetThreadTimes before/after each probe","budget_ms":100},
            "image_input":{"width":2048,"height":1536,"png_bytes":png.len(),"pattern":"deterministic RGB noise"},
            "phase_labels":{"0":"idle","1":"text capture/output","2":"rich capture/output","3":"large image capture/output","4":"panel transitions","5":"gallery transitions"},
            "scope":if interactive{"foreground native messages on current desktop; shared clipboard; owned EDIT WM_PASTE; physical focus/SendInput and visible a11y are separate acceptance flows"}else{"background native messages; owned EDIT WM_PASTE; physical focus/SendInput and visible a11y are separate acceptance flows"}}).to_string()).unwrap();
            let monitor = Monitor::start(&child, main, &out);
            let began = Instant::now();
            let mut cycle = 0;
            let mut last = Value::Null;
            let mut cancelled = false;
            while began.elapsed() < Duration::from_secs(seconds) {
                check_clipboard_ownership();
                if out.join("cancel").exists() {
                    cancelled = true;
                    break;
                }
                cycle += 1;
                CURRENT_CYCLE.store(cycle, Ordering::Release);
                CURRENT_STAGE.store(1, Ordering::Release);
                let image_cycle = cycle % 10 == 0;
                let rich = cycle % 3 == 0 && !image_cycle;
                monitor.phase.store(
                    if image_cycle {
                        3
                    } else if rich {
                        2
                    } else {
                        1
                    },
                    Ordering::Release,
                );
                let text = format!("ClipCat synthetic soak {cycle:06} 한글 English");
                let html = format!("<html><body><b>{text}</b></body></html>");
                let rtf = format!("{{\\rtf1\\ansi ClipCat synthetic rich {cycle:06}}}");
                let (formats, expected) = if image_cycle {
                    (vec![(png_format, png.clone())], json!({"image":image}))
                } else if rich {
                    (
                        vec![
                            (13, unicode(&text)),
                            (html_format, [html.as_bytes(), &[0]].concat()),
                            (rtf_format, [rtf.as_bytes(), &[0]].concat()),
                        ],
                        json!({"text":text,"formats":{"html":html,"rtf_b64":b64_encode(rtf.as_bytes())}}),
                    )
                } else {
                    (
                        vec![(13, unicode(&text))],
                        json!({"text":text,"formats":null}),
                    )
                };
                let capture_began = Instant::now();
                put(owner, &formats);
                last = accepted(main, &profile, &expected);
                let capture_commit_ms = capture_began.elapsed().as_secs_f64() * 1000.0;
                let output_began = Instant::now();
                CURRENT_STAGE.store(2, Ordering::Release);
                // Picking newest through the actual embedded-panel navigation route
                // exercises asynchronous image output without any global input.
                send(main, WM_MBUTTONUP, 0, 0);
                send(main, WM_KEYDOWN, 0x24, 0);
                send(main, WM_KEYDOWN, 0x0d, 0);
                let (format, bytes) = if image_cycle {
                    (png_format, png.clone())
                } else {
                    (13, unicode(&text))
                };
                wait("exact child clipboard output", || {
                    clipboard_bytes(main, format).filter(|b| b.starts_with(&bytes))
                });
                let pick_output_ms = output_began.elapsed().as_secs_f64() * 1000.0;
                let output_sequence = GetClipboardSequenceNumber();
                assert_eq!(
                    GetClipboardOwner(),
                    main,
                    "pin acknowledged product output owner"
                );
                if rich {
                    assert!(pinned_secondary_bytes(
                        main,
                        output_sequence,
                        html_format,
                        &mut editor_acks
                    )
                    .starts_with(&[html.as_bytes(), &[0]].concat()));
                    assert!(pinned_secondary_bytes(
                        main,
                        output_sequence,
                        rtf_format,
                        &mut editor_acks
                    )
                    .starts_with(&[rtf.as_bytes(), &[0]].concat()));
                }
                let mut editor_ack = None;
                if !image_cycle {
                    CURRENT_STAGE.store(3, Ordering::Release);
                    check(
                        SetWindowTextW(editor, wz("").as_ptr()),
                        "clear owned editor",
                    );
                    editor_ack = Some(acknowledge_editor_paste(
                        editor,
                        main,
                        output_sequence,
                        &text,
                        cycle,
                        &mut editor_acks,
                        || {},
                    ));
                } else {
                    // The owned image receiver acknowledges exact canonical PNG and
                    // verifies DIB pixels too. Native EDIT does not accept images.
                    let dib = pinned_secondary_bytes(main, output_sequence, 8, &mut editor_acks);
                    assert!(
                        ClipImage::from_dib(&dib) == Some(image.clone()),
                        "owned image receiver exact synthetic DIB acknowledgement"
                    );
                }
                wait("closed panel canvas", || {
                    let mut rect: RECT = zeroed();
                    check(
                        GetClientRect(main, &mut rect),
                        "closed canvas acknowledgement",
                    );
                    (rect.right == 240 && rect.bottom == 256).then_some(())
                });
                if cycle % 5 == 0 {
                    CURRENT_STAGE.store(4, Ordering::Release);
                    monitor.phase.store(4, Ordering::Release);
                    let mut closed: RECT = zeroed();
                    check(GetClientRect(main, &mut closed), "closed size");
                    send(main, WM_MBUTTONUP, 0, 0);
                    idle_for(Duration::from_millis(100));
                    let mut opened: RECT = zeroed();
                    check(GetClientRect(main, &mut opened), "embedded size");
                    assert!(opened.bottom > closed.bottom);
                    send(main, WM_KEYDOWN, 0x1b, 0);
                    idle_for(Duration::from_millis(100));
                    // Exercise the registered panel-hotkey message route too; the
                    // private station has no unrelated foreground target to affect.
                    send(main, WM_HOTKEY, 1, 0);
                    let flyout = wait("owned visible flyout", || {
                        let flyout = windows(child.info.dwProcessId).1;
                        (!flyout.is_null() && IsWindowVisible(flyout) != 0).then_some(flyout)
                    });
                    send(flyout, WM_KEYDOWN, 0x1b, 0);
                    wait("flyout dismissed", || {
                        (IsWindowVisible(flyout) == 0).then_some(())
                    });
                    monitor.phase.store(5, Ordering::Release);
                    CURRENT_STAGE.store(5, Ordering::Release);
                    send(main, WM_LBUTTONDOWN, 0, ((18isize) << 16) | 35);
                    send(main, WM_LBUTTONUP, 0, ((18isize) << 16) | 35);
                    idle_for(Duration::from_millis(100));
                    let mut gallery: RECT = zeroed();
                    check(GetClientRect(main, &mut gallery), "gallery size");
                    assert!(gallery.right >= 600);
                    send(main, WM_KEYDOWN, 0x27, 0);
                    send(main, WM_CHAR, '2' as usize, 0);
                    send(main, WM_KEYDOWN, 0x1b, 0);
                    idle_for(Duration::from_millis(100));
                }
                writeln!(events,"{}",json!({"seconds":began.elapsed().as_secs_f64(),"cycle":cycle,"kind":if image_cycle{"image"}else if rich{"rich"}else{"text"},
                "accepted_id":last["id"],"capture_exact":true,"output_exact":true,"owned_editor_paste_exact":!image_cycle,
                "editor_paste_attempts":editor_ack.as_ref().map(|a|a.attempts),"editor_empty_failures":editor_ack.as_ref().map(|a|a.empty_failures),
                "editor_busy_open_failures":editor_ack.as_ref().map(|a|a.busy_opens),"editor_ack_ms":editor_ack.as_ref().map(|a|a.elapsed_ms),
                "capture_commit_ms":capture_commit_ms,"pick_output_ms":pick_output_ms,
                "source_destroy_clipboard_notifications":SOURCE_DESTROY_NOTIFICATIONS.load(Ordering::Acquire)})).unwrap();
                events.flush().unwrap();
                monitor.phase.store(0, Ordering::Release);
                CURRENT_STAGE.store(0, Ordering::Release);
                // At most ~3600 events and 7200 samples in two hours. A stop file is
                // checked at 100 ms while idle; killing the harness also kills its job.
                for _ in 0..20 {
                    check_clipboard_ownership();
                    if began.elapsed() >= Duration::from_secs(seconds)
                        || out.join("cancel").exists()
                    {
                        break;
                    }
                    idle_for(Duration::from_millis(100));
                }
            }
            let (samples, misses, max_ms, heartbeats) = monitor.finish();
            CURRENT_STAGE.store(6, Ordering::Release);
            if interactive {
                // Keep a surviving fixture owner across graceful shutdown and
                // restart; a destroyed product window must not look foreign.
                // This private format has no text/image/rich representation;
                // the shipping capture path ignores it without pausing history.
                put(owner, &ownership_checkpoint(ownership_format));
            }
            child.close(main);
            drop(child);
            let have_accepted = !last.is_null();
            let saved = history(&profile).unwrap();
            if have_accepted {
                assert!(
                    saved["clips"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|c| c == &last),
                    "last accepted snapshot survived graceful close"
                );
            }
            // Restart with the same isolated history, query the real app, and close
            // gracefully again. This verifies load+save, not just file existence.
            let restarted = Process::launch(&binary, &desktop_name, constrained, cores, &out);
            let main = main_window(&restarted);
            if have_accepted {
                // A file reread cannot prove that the restarted process loaded the
                // history. Require a fresh, exact write by the new child itself.
                let before = GetClipboardSequenceNumber();
                send(main, WM_MBUTTONUP, 0, 0);
                send(main, WM_KEYDOWN, 0x24, 0);
                send(main, WM_KEYDOWN, 0x0d, 0);
                let (format, bytes) = if last["image"].is_object() {
                    (
                        png_format,
                        b64_decode(last["image"]["png_b64"].as_str().unwrap()).unwrap(),
                    )
                } else {
                    (13, unicode(last["text"].as_str().unwrap()))
                };
                wait(
                    "restarted child loaded and emitted exact retained content",
                    || {
                        if GetClipboardSequenceNumber() == before {
                            return None;
                        }
                        clipboard_bytes(main, format).filter(|b| b.starts_with(&bytes))
                    },
                );
            }
            send(main, WM_QUERYENDSESSION, 0, 0);
            if interactive {
                put(owner, &ownership_checkpoint(ownership_format));
            }
            restarted.close(main);
            drop(restarted);
            if have_accepted {
                assert!(
                    history(&profile).unwrap()["clips"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|c| c == &last),
                    "last accepted snapshot survived restart"
                );
            }
            drop(ownership_watchdog);
            CHECK_SHARED_CLIPBOARD.store(false, Ordering::Release);
            DestroyWindow(editor);
            DestroyWindow(owner);
            let trend = trends(&samples, warmup as f64);
            let passed = acceptance_passed(
                cancelled,
                misses,
                MUTATING_DISPATCH_OVER_100MS.load(Ordering::Acquire),
                &trend,
            );
            let summary = json!({"passed":passed,"cancelled":cancelled,"elapsed_seconds":began.elapsed().as_secs_f64(),"requested_seconds":seconds,
            "cycles":cycle,"heartbeats":heartbeats,"missed_100ms":misses,"max_reply_ms":max_ms,"resource_trend":trend,
            "graceful_restart_exact":have_accepted,"physical_low_end_validated":false,"simulated_constraints":constrained,
            "max_mutating_dispatch_ms":MAX_MUTATING_DISPATCH_US.load(Ordering::Acquire) as f64 / 1000.0,
            "mutating_dispatch_over_100ms":MUTATING_DISPATCH_OVER_100MS.load(Ordering::Acquire),
            "source_destroy_clipboard_notifications":SOURCE_DESTROY_NOTIFICATIONS.load(Ordering::Acquire),
            "editor_empty_paste_attempts":EDITOR_EMPTY_PASTES.load(Ordering::Acquire),"editor_busy_open_failures":EDITOR_BUSY_OPENS.load(Ordering::Acquire),
            "secondary_busy_open_failures":SECONDARY_BUSY_OPENS.load(Ordering::Acquire),
            "clipboard_isolated":!interactive,"isolation":if interactive{"foreground_shared_clipboard"}else{"private_station_private_clipboard"}});
            fs::write(
                out.join("summary.json"),
                serde_json::to_vec_pretty(&summary).unwrap(),
            )
            .unwrap();
            println!("{summary}");
            assert!(passed,"soak incomplete or failed; inspect summary.json (short smoke runs intentionally do not qualify as a long soak)");
        }
    }
}
#[cfg(all(windows, not(feature = "portable")))]
fn main() {
    native::run();
}
