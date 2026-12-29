#![windows_subsystem = "windows"]
mod discovery;
mod driver;
mod session;

use discovery::{Peer, Shared};
use driver::Driver;
use session::Event;
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*},
};

const PC: i32 = 10;
const DRIVER: i32 = 11;
const PROBE: i32 = 12;
const INSTALL: i32 = 13;
const DEVICES: i32 = 14;
const IP: i32 = 15;
const MODE: i32 = 16;
const CONNECT: i32 = 17;
const DISCONNECT: i32 = 18;
const STATUS: i32 = 19;
const METER: i32 = 20;
const LICENSE: i32 = 21;
const NOTICES: i32 = 22;
const MODES: [&str; 3] = [
    "非圧縮  /  USB/IP",
    "LZ4  /  低遅延",
    "Zstandard  /  高速設定",
];

#[derive(PartialEq, Clone, Copy, Debug)]
enum Phase {
    Idle,
    Connecting,
    Connected,
    Stopping,
}
impl Phase {
    fn can_connect(self, driver: Driver) -> bool {
        self == Self::Idle && driver == Driver::Ready
    }
    fn next(self, action: i32) -> Self {
        match (self, action) {
            (Self::Idle, CONNECT) => Self::Connecting,
            (Self::Connecting, STATUS) => Self::Connected,
            (Self::Connecting | Self::Connected, DISCONNECT) => Self::Stopping,
            (_, 0) => Self::Idle,
            _ => self,
        }
    }
}

struct Ui {
    window: HWND,
    font: HFONT,
    heading: HFONT,
    driver: Driver,
    phase: Phase,
    cancel: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    directory: Shared,
    peers: Vec<Peer>,
    pc: String,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    closing: bool,
    notices: bool,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
thread_local! { static APP:RefCell<Option<Ui>>=const{RefCell::new(None)}; }

// All HWND operations and the state machine run on the window thread only.
impl Ui {
    unsafe fn control(&self, id: i32) -> HWND {
        GetDlgItem(self.window, id)
    }
    unsafe fn text(&self, id: i32, s: &str) {
        SetWindowTextW(self.control(id), wide(s).as_ptr());
    }
    unsafe fn set(&self, id: i32, enabled: bool) {
        EnableWindow(self.control(id), enabled as i32);
    }
    unsafe fn combo(&self, id: i32, value: &str) {
        SendMessageW(
            self.control(id),
            CB_ADDSTRING,
            0,
            wide(value).as_ptr() as isize,
        );
    }
    unsafe fn selected(&self, id: i32) -> usize {
        SendMessageW(self.control(id), CB_GETCURSEL, 0, 0) as usize
    }
    unsafe fn select(&self, id: i32, index: usize) {
        SendMessageW(self.control(id), CB_SETCURSEL, index, 0);
    }
    unsafe fn layout(&mut self) {
        let dpi = GetDpiForWindow(self.window) as i32;
        let px = |n: i32| n * dpi / 96;
        let font = |size, weight| {
            CreateFontW(
                -px(size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide("Yu Gothic UI").as_ptr(),
            )
        };
        self.font = font(16, 400);
        self.heading = font(25, 700);
        let add = |id: i32, class: &str, text: &str, bounds: [i32; 4], style: u32| {
            let [x, y, w, h] = bounds;
            let extra = if class == "EDIT" { WS_EX_CLIENTEDGE } else { 0 };
            let tab = if class == "STATIC" { 0 } else { WS_TABSTOP };
            let hwnd = CreateWindowExW(
                extra,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_VISIBLE | WS_CHILD | tab | style,
                px(x),
                px(y),
                px(w),
                px(h),
                self.window,
                id as _,
                null_mut(),
                null(),
            );
            SendMessageW(
                hwnd,
                WM_SETFONT,
                if id == 1 { self.heading } else { self.font } as usize,
                1,
            );
        };
        add(
            1,
            "STATIC",
            "Quest  /  VIVE Facial Tracker",
            [24, 18, 550, 42],
            0,
        );
        add(
            PC,
            "STATIC",
            "このPCのLANアドレスを確認中…",
            [26, 65, 566, 48],
            0,
        );
        add(2, "STATIC", "USB/IP ドライバー", [26, 118, 190, 25], 0);
        add(DRIVER, "STATIC", "", [26, 147, 365, 55], 0);
        add(PROBE, "BUTTON", "再確認", [397, 137, 75, 38], 0);
        add(
            INSTALL,
            "BUTTON",
            "初回セットアップ",
            [480, 137, 124, 38],
            0,
        );
        add(
            3,
            "STATIC",
            "LAN 上の Quest    ·    選択しても自動接続しません",
            [26, 209, 560, 28],
            0,
        );
        add(
            DEVICES,
            "COMBOBOX",
            "",
            [25, 240, 578, 240],
            CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
        );
        self.combo(DEVICES, "手動入力 / 検索中");
        self.select(DEVICES, 0);
        add(4, "STATIC", "Quest の IPv4", [26, 286, 255, 26], 0);
        add(
            5,
            "STATIC",
            "Quest と同じ転送方式を選択",
            [304, 286, 300, 26],
            0,
        );
        add(IP, "EDIT", "", [25, 317, 260, 32], ES_AUTOHSCROLL as u32);
        SendMessageW(self.control(IP), 0x00c5, 15, 0); // EM_SETLIMITTEXT
        add(
            MODE,
            "COMBOBOX",
            "",
            [303, 317, 300, 144],
            CBS_DROPDOWNLIST as u32,
        );
        for mode in MODES {
            self.combo(MODE, mode);
        }
        self.select(MODE, 0);
        add(
            CONNECT,
            "BUTTON",
            "接続",
            [25, 373, 278, 46],
            BS_DEFPUSHBUTTON as u32,
        );
        add(DISCONNECT, "BUTTON", "切断", [318, 373, 285, 46], 0);
        add(
            STATUS,
            "STATIC",
            "未接続  ·  QuestでこのPCのIPv4を確認して共有を開始してください",
            [26, 440, 575, 49],
            0,
        );
        add(METER, "STATIC", "", [26, 492, 574, 28], 0);
        add(
            6,
            "STATIC",
            "旧型 0bb4:0321 専用    /    信頼できるLANで使用",
            [26, 541, 427, 28],
            0,
        );
        add(LICENSE, "BUTTON", "ライセンス", [471, 530, 132, 41], 0);
        add(
            NOTICES,
            "EDIT",
            include_str!("../../vendor/NOTICES.txt"),
            [19, 12, 590, 507],
            WS_VSCROLL | ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32,
        );
        ShowWindow(self.control(NOTICES), SW_HIDE);
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: px(630),
            bottom: px(590),
        };
        AdjustWindowRectExForDpi(
            &mut bounds,
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            0,
            0,
            dpi as u32,
        );
        SetWindowPos(
            self.window,
            null_mut(),
            0,
            0,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_NOMOVE | SWP_NOZORDER,
        );
        self.buttons();
    }
    unsafe fn buttons(&self) {
        let idle = self.phase == Phase::Idle && !self.closing;
        let free = idle && self.driver != Driver::Checking;
        for id in [DEVICES, IP, MODE] {
            self.set(id, idle);
        }
        self.set(PROBE, free && self.driver != Driver::Restart);
        self.set(INSTALL, free && self.driver == Driver::Absent);
        self.set(CONNECT, idle && self.phase.can_connect(self.driver));
        self.set(
            DISCONNECT,
            matches!(self.phase, Phase::Connecting | Phase::Connected),
        );
        self.text(DRIVER, self.driver.label());
    }
    unsafe fn confirm(&self, text: &str) -> bool {
        MessageBoxW(
            self.window,
            wide(text).as_ptr(),
            wide("Quest USB/IP").as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    }
    unsafe fn command(&mut self, id: i32) {
        if self.closing {
            return;
        }
        match id {
            LICENSE => {
                self.notices = !self.notices;
                for item in (1..=6).chain(PC..=METER) {
                    ShowWindow(
                        self.control(item),
                        if self.notices { SW_HIDE } else { SW_SHOW },
                    );
                }
                ShowWindow(
                    self.control(NOTICES),
                    if self.notices { SW_SHOW } else { SW_HIDE },
                );
                self.text(
                    LICENSE,
                    if self.notices {
                        "戻る"
                    } else {
                        "ライセンス"
                    },
                );
            }
            PROBE | INSTALL
                if self.phase == Phase::Idle
                    && !matches!(self.driver, Driver::Checking | Driver::Restart) =>
            {
                if id==INSTALL && (self.driver!=Driver::Absent || !self.confirm(
                    "公式 usbip-win2 0.9.8.1 x64 を導入します。\n\n先に復元ポイントを作成することを推奨します。すべての USB 3.0 ハブが再起動し、接続機器が一時停止します。ファイル転送等を終了してください。\n\nUAC と公式セットアップが開きます。導入先は既定のままにしてください。完了後は手動で Windows を再起動してください。\n\nセットアップを開始しますか？")){return;}
                self.driver = Driver::Checking;
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let state = if id == INSTALL {
                        driver::install().unwrap_or(Driver::Failed)
                    } else {
                        driver::probe()
                    };
                    let _ = tx.send(Event::Driver(state));
                });
            }
            DEVICES if self.phase == Phase::Idle => {
                if let Some(p) = self.peers.get(self.selected(DEVICES).wrapping_sub(1)) {
                    self.text(IP, &p.ip.to_string());
                    self.select(MODE, p.method as usize);
                }
            }
            CONNECT if self.phase.can_connect(self.driver) => {
                let mut buf = [0; 32];
                let n = GetWindowTextW(self.control(IP), buf.as_mut_ptr(), 32);
                let Some(ip) = session::address(&String::from_utf16_lossy(&buf[..n as usize]))
                else {
                    self.text(STATUS, "QuestのプライベートIPv4を入力してください");
                    return;
                };
                let method = self.selected(MODE);
                if method>=3 || !self.confirm(&format!("Quest  {ip}\n{}\n\n発見情報は未認証です。信頼できるLANで、表示されたQuestに接続しますか？",MODES[method])){return;}
                self.cancel = Arc::default();
                self.phase = self.phase.next(CONNECT);
                self.text(STATUS, "接続中  ·  ドライバーとトラッカーを確認しています…");
                self.text(METER, "");
                let tx = self.tx.clone();
                let cancel = self.cancel.clone();
                std::thread::spawn(move || {
                    let result = session::run(ip, method as u8, cancel, &tx);
                    let _ = tx.send(Event::End(result));
                });
            }
            DISCONNECT if self.phase != Phase::Idle => self.disconnect(),
            _ => {}
        }
        self.buttons();
    }
    unsafe fn disconnect(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.phase = self.phase.next(DISCONNECT);
        self.text(STATUS, "切断処理中…");
    }
    unsafe fn tick(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Driver(s) => self.driver = s,
                Event::Connected(port) => {
                    self.phase = self.phase.next(STATUS);
                    self.active.store(true, Ordering::Release);
                    self.text(
                        STATUS,
                        &format!("接続中  ·  VIVE Facial Tracker    USB/IP Port {port}"),
                    );
                }
                Event::Meter(s) => self.text(METER, &s),
                Event::End(result) => {
                    self.phase = self.phase.next(0);
                    self.active.store(false, Ordering::Release);
                    self.text(METER, "");
                    let message = result.err().unwrap_or("切断しました");
                    self.text(STATUS, message);
                    if self.closing && result.is_err() {
                        MessageBoxW(
                            self.window,
                            wide(message).as_ptr(),
                            wide("Quest USB/IP").as_ptr(),
                            MB_ICONWARNING,
                        );
                    }
                }
            }
            self.buttons();
        }
        if self.closing {
            if self.phase == Phase::Idle && self.driver != Driver::Checking {
                DestroyWindow(self.window);
            }
            return;
        }
        if self.phase != Phase::Idle
            || SendMessageW(self.control(DEVICES), CB_GETDROPPEDSTATE, 0, 0) != 0
        {
            return;
        }
        let (local, peers) = {
            let dir = self.directory.lock().unwrap();
            (dir.local.clone(), dir.peers())
        };
        let ips = if local.is_empty() {
            "プライベートLANを検出できません。手動入力も利用できます".into()
        } else {
            format!(
                "このPC  ·  {}",
                local
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("   /   ")
            )
        };
        if self.pc != ips {
            self.text(PC, &ips);
            self.pc = ips;
        }
        if peers != self.peers {
            let old = self.peers.get(self.selected(DEVICES).wrapping_sub(1));
            let index = peers
                .iter()
                .position(|p| Some(p) == old)
                .map_or(0, |i| i + 1);
            SendMessageW(self.control(DEVICES), CB_RESETCONTENT, 0, 0);
            self.combo(DEVICES, "手動入力 / LAN 内を検索");
            for p in &peers {
                self.combo(
                    DEVICES,
                    &format!("{}    {}    {}", p.ip, p.state, MODES[p.method as usize]),
                );
            }
            self.select(DEVICES, index);
            self.peers = peers;
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND | WM_TIMER | WM_CLOSE => {
            APP.with(|cell| {
                let Ok(mut slot) = cell.try_borrow_mut() else {
                    return;
                };
                let Some(ui) = slot.as_mut() else {
                    return;
                };
                match msg {
                    WM_TIMER => ui.tick(),
                    WM_CLOSE => {
                        ui.closing = true;
                        ui.stop.store(true, Ordering::Release);
                        if ui.phase != Phase::Idle {
                            ui.disconnect();
                        }
                        ui.buttons();
                    }
                    _ => {
                        let id = (w & 65535) as i32;
                        let event = (w >> 16) as u32;
                        if (id == DEVICES && event == CBN_SELCHANGE)
                            || (id != DEVICES && event == 0)
                        {
                            ui.command(id);
                        }
                    }
                }
            });
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

fn main() {
    launch(false);
}

fn launch(smoke: bool) {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let name = wide("QuestUsbIpDesktop");
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            lpfnWndProc: Some(procedure),
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            assert!(!smoke);
            return;
        }
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            wide("Quest USB/IP  ·  Facial Tracker").as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            630,
            625,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            assert!(!smoke);
            return;
        }
        let (tx, rx) = mpsc::channel();
        let stop: Arc<AtomicBool> = Arc::default();
        let active: Arc<AtomicBool> = Arc::default();
        let directory: Shared = Shared::default();
        let mut ui = Ui {
            window,
            font: null_mut(),
            heading: null_mut(),
            driver: Driver::Failed,
            phase: Phase::Idle,
            cancel: Arc::default(),
            active: active.clone(),
            stop: stop.clone(),
            directory: directory.clone(),
            peers: vec![],
            pc: String::new(),
            tx,
            rx,
            closing: false,
            notices: false,
        };
        ui.layout();
        if smoke {
            // Hidden window only. Never start discovery, inspect the PC, run
            // the installer, or communicate with a driver in the smoke test.
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
            for id in PC..=NOTICES {
                assert!(!ui.control(id).is_null());
            }
            assert_eq!(ui.selected(MODE), 0);
            assert_eq!(SendMessageW(ui.control(MODE), CB_GETCOUNT, 0, 0), 3);
            assert_eq!(IsWindowEnabled(ui.control(CONNECT)), 0);
            ui.tx.send(Event::Driver(Driver::Absent)).unwrap();
            ui.tick();
            assert_ne!(IsWindowEnabled(ui.control(INSTALL)), 0);
            ui.tx.send(Event::Driver(Driver::Ready)).unwrap();
            ui.tick();
            assert_eq!(IsWindowEnabled(ui.control(INSTALL)), 0);
            assert_ne!(IsWindowEnabled(ui.control(CONNECT)), 0);
            ui.command(LICENSE);
            assert!(GetWindowTextLengthW(ui.control(NOTICES)) > 10000);
            DestroyWindow(window);
            DeleteObject(ui.font);
            DeleteObject(ui.heading);
            return;
        }
        ui.command(PROBE);
        APP.with(|cell| *cell.borrow_mut() = Some(ui));
        let shutdown = stop.clone();
        let discovery = std::thread::spawn(move || discovery::run(directory, shutdown, active));
        SetTimer(window, 1, 200, None);
        ShowWindow(window, SW_SHOW);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(window, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        stop.store(true, Ordering::Release);
        let _ = discovery.join();
        APP.with(|cell| {
            if let Some(ui) = cell.borrow_mut().take() {
                DeleteObject(ui.font);
                DeleteObject(ui.heading);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_controls() {
        launch(true);
    }
    #[test]
    fn explicit_connection_only() {
        assert!(!Phase::Idle.can_connect(Driver::Invalid));
        assert!(Phase::Idle.can_connect(Driver::Ready));
        assert_eq!(Phase::Idle.next(DEVICES), Phase::Idle);
        let pending = Phase::Idle.next(CONNECT);
        assert!(!pending.can_connect(Driver::Ready));
        assert_eq!(pending.next(DISCONNECT).next(STATUS), Phase::Stopping);
        assert_eq!(pending.next(STATUS).next(DISCONNECT).next(0), Phase::Idle);
    }
}
