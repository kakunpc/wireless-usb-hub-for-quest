#![windows_subsystem = "windows"]
mod automation;
mod discovery;
mod driver;
mod identity;
mod secure;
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
const SCAN: i32 = 23;
const UDP: i32 = 24;
const PAIR: i32 = 25;
const FORGET: i32 = 26;
const PCNAME: i32 = 27;
const SAVE: i32 = 28;
const AUTO: i32 = 30;
const LEGACY: i32 = 29;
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
    auto: automation::Auto,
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
        add(1, "STATIC", "Quest USB/IP", [22, 10, 195, 40], 0);
        add(
            PCNAME,
            "EDIT",
            "",
            [220, 14, 253, 31],
            ES_AUTOHSCROLL as u32,
        );
        add(SAVE, "BUTTON", "PC名を保存", [480, 12, 126, 36], 0);
        add(
            PC,
            "STATIC",
            "NICと鍵を確認しています…",
            [24, 56, 585, 71],
            0,
        );
        add(SCAN, "BUTTON", "再探索", [24, 131, 128, 34], 0);
        add(UDP, "BUTTON", "UDP探索 60秒", [160, 131, 158, 34], 0);
        add(
            3,
            "STATIC",
            "検出ゼロ時は両画面でUDP探索",
            [331, 136, 283, 27],
            0,
        );
        add(
            DEVICES,
            "COMBOBOX",
            "",
            [24, 177, 582, 260],
            CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
        );
        self.combo(DEVICES, "Quest を選択 / 手動登録");
        self.select(DEVICES, 0);
        add(PAIR, "BUTTON", "初回登録", [24, 219, 190, 37], 0);
        add(FORGET, "BUTTON", "登録を削除", [222, 219, 145, 37], 0);
        add(
            MODE,
            "COMBOBOX",
            "",
            [376, 222, 230, 144],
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
            [24, 271, 280, 46],
            BS_DEFPUSHBUTTON as u32,
        );
        add(DISCONNECT, "BUTTON", "切断", [315, 271, 291, 46], 0);
        add(
            STATUS,
            "STATIC",
            "QuestでこのPCを選択し、初回ペアリング待機を開始してください",
            [24, 327, 580, 50],
            0,
        );
        add(METER, "STATIC", "", [24, 377, 580, 27], 0);
        add(2, "STATIC", "usbip-win2", [24, 415, 174, 27], 0);
        add(DRIVER, "STATIC", "", [24, 444, 360, 52], 0);
        add(PROBE, "BUTTON", "再確認", [392, 431, 77, 36], 0);
        add(
            INSTALL,
            "BUTTON",
            "初回セットアップ",
            [475, 431, 132, 36],
            0,
        );
        add(4, "STATIC", "緊急用 Quest IPv4", [24, 503, 166, 28], 0);
        add(IP, "EDIT", "", [190, 500, 178, 31], ES_AUTOHSCROLL as u32);
        SendMessageW(self.control(IP), 0x00c5, 15, 0);
        add(
            LEGACY,
            "BUTTON",
            "旧版の平文接続（未認証）",
            [379, 500, 228, 32],
            BS_AUTOCHECKBOX as u32,
        );
        add(
            5,
            "STATIC",
            "通常は相互TLS 1.3  ·  旧型 0bb4:0321 専用",
            [24, 554, 440, 30],
            0,
        );
        add(
            AUTO,
            "BUTTON",
            "VRCFT連携を有効化（選択した登録済みQuest）",
            [24, 590, 582, 37],
            0,
        );
        add(LICENSE, "BUTTON", "ライセンス", [475, 547, 132, 38], 0);
        add(
            NOTICES,
            "EDIT",
            include_str!("../../vendor/NOTICES.txt"),
            [19, 12, 590, 525],
            WS_VSCROLL | ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32,
        );
        ShowWindow(self.control(NOTICES), SW_HIDE);
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: px(630),
            bottom: px(642),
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
        for id in [DEVICES, IP, MODE, PCNAME, SAVE, PAIR, FORGET, LEGACY, AUTO] {
            self.set(id, idle);
        }
        if let Some(id) = &self.auto.id {
            self.text(
                AUTO,
                &format!(
                    "VRCFT連携を解除 · {} · 5秒間隔 {}",
                    &id[..8],
                    if self.auto.paused {
                        "（一時停止）"
                    } else {
                        ""
                    }
                ),
            );
        } else {
            self.text(AUTO, "VRCFT連携を有効化（選択した登録済みQuest）");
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
    unsafe fn field(&self, id: i32) -> String {
        let mut buf = [0; 128];
        let n = GetWindowTextW(self.control(id), buf.as_mut_ptr(), 128);
        String::from_utf16_lossy(&buf[..n as usize])
    }
    fn reload(&self) {
        let mut d = self.directory.lock().unwrap();
        d.pins = identity::saved();
        d.refresh = true;
    }
    unsafe fn command(&mut self, id: i32) {
        if self.closing {
            return;
        }
        match id {
            LICENSE => {
                self.notices = !self.notices;
                for item in (1..=5).chain(PC..=METER).chain(SCAN..=AUTO) {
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
            SCAN => {
                self.directory.lock().unwrap().refresh = true;
            }
            UDP => {
                if self.confirm("信頼できる同一LANで60秒間のみUDP探索します。Quest側でもUDP探索を押してください。"){
                    self.directory.lock().unwrap().udp=true;
                }
            }
            SAVE if self.phase == Phase::Idle => {
                let name = self.field(PCNAME);
                if identity::rename(&name).is_err() {
                    self.text(STATUS, "PC名は英数字・ハイフン・下線の1〜24文字です");
                } else {
                    self.reload();
                    self.text(STATUS, "表示名を保存しました。既存の登録鍵は変わりません");
                }
            }
            DEVICES if self.phase == Phase::Idle => {
                self.text(IP, "");
                if let Some(p) = self.peers.get(self.selected(DEVICES).wrapping_sub(1)) {
                    self.select(MODE, p.method as usize);
                    self.text(
                        STATUS,
                        if p.saved {
                            "登録済み。Questで共有を開始してから接続してください"
                        } else {
                            "未登録。両画面の照合値を確認してください"
                        },
                    );
                }
            }
            AUTO if self.phase == Phase::Idle => {
                let id = if self.auto.id.is_some() {
                    if !self.confirm("VRCFT連携とログイン時の監視を解除しますか？")
                    {
                        return;
                    }
                    None
                } else {
                    let Some(p) = self
                        .peers
                        .get(self.selected(DEVICES).wrapping_sub(1))
                        .filter(|p| p.saved)
                    else {
                        self.text(STATUS, "先に登録済みQuestを選択してください");
                        return;
                    };
                    if !self.confirm(&format!("{} · {} にVRCFT起動中、自動接続します。切断時は5秒後に再試行します。現在と次回以降のログイン時にこのEXEの監視用プロセスを起動します。EXEの保存場所を固定してください。",p.name,&p.id[..8])){return}
                    Some(p.id.clone())
                };
                if automation::configure(id.as_deref()).is_err() {
                    self.text(
                        STATUS,
                        "連携設定に失敗しました。保存場所とスタートアップの権限を確認",
                    );
                    return;
                }
                self.auto = automation::Auto {
                    id,
                    ..Default::default()
                };
                self.text(STATUS, "VRCFT連携の設定を変更しました");
            }
            FORGET if self.phase == Phase::Idle => {
                if let Some(p) = self.peers.get(self.selected(DEVICES).wrapping_sub(1)) {
                    if p.saved
                        && self.confirm(&format!(
                            "{} の登録を削除しますか？再登録時はQuest側でも削除してください",
                            p.name
                        ))
                    {
                        if self.auto.id.as_ref() == Some(&p.id) {
                            self.text(STATUS, "先にVRCFT連携を解除してください");
                            return;
                        }
                        if identity::forget(&p.id).is_ok() {
                            self.reload();
                            self.text(STATUS, "登録を削除しました");
                        } else {
                            self.text(STATUS, "登録の削除に失敗しました");
                        }
                    }
                }
            }
            PAIR | CONNECT if self.phase == Phase::Idle => {
                if id == CONNECT && !self.phase.can_connect(self.driver) {
                    return;
                }
                let peer = self.peers.get(self.selected(DEVICES).wrapping_sub(1));
                let legacy = SendMessageW(self.control(LEGACY), BM_GETCHECK, 0, 0) == 1;
                let manual = self.field(IP);
                let ip = if manual.is_empty() {
                    peer.map(|p| p.ip).filter(|ip| ip.is_private())
                } else {
                    session::address(&manual)
                };
                let Some(ip) = ip else {
                    self.text(
                        STATUS,
                        "Questを選択してください。検出待ちなら再探索または緊急用IPv4を使用",
                    );
                    return;
                };
                let method = self.selected(MODE);
                if method >= 3 {
                    return;
                }
                let pin = peer.map(|p| p.id.clone());
                let saved = peer.is_some_and(|p| p.saved);
                let tx = self.tx.clone();
                if id == PAIR {
                    if legacy || saved {
                        self.text(
                            STATUS,
                            "未登録のQuestを選択し、平文モードを解除してください",
                        );
                        return;
                    }
                    self.phase = Phase::Connecting;
                    self.text(
                        STATUS,
                        "登録中。Quest側の登録待機と照合値を確認してください",
                    );
                    self.cancel = Arc::default();
                    let stop = self.cancel.clone();
                    std::thread::spawn(move || {
                        let result = session::trusted_route(ip)
                            .and_then(|()| secure::pair((ip, 3242).into(), pin, &tx, &stop));
                        let _ = tx.send(Event::Paired(result));
                    });
                    return self.buttons();
                }
                if legacy {
                    if peer.is_some() || manual.is_empty() {
                        self.text(
                            STATUS,
                            "平文モードは手動入力のみ。登録端末から切り替えられません",
                        );
                        return;
                    }
                    if !self.confirm(&format!(
                        "旧版専用。認証も暗号化も行わず {ip} に接続しますか？"
                    )) {
                        return;
                    }
                } else if !saved {
                    self.text(
                        STATUS,
                        "登録済みのQuestを選択してください。自動では平文に切り替えません",
                    );
                    return;
                }
                self.auto.paused = self.auto.id.is_some();
                self.connect(ip, method as u8, pin);
            }
            DISCONNECT if self.phase != Phase::Idle => {
                self.auto.paused = self.auto.id.is_some();
                self.disconnect()
            }
            _ => {}
        }
        self.buttons();
    }
    unsafe fn connect(&mut self, ip: std::net::Ipv4Addr, method: u8, pin: Option<String>) {
        let tx = self.tx.clone();
        self.cancel = Arc::default();
        self.phase = self.phase.next(CONNECT);
        self.text(STATUS, "ドライバー・接続先・トラッカーを確認中…");
        self.text(METER, "");
        let cancel = self.cancel.clone();
        std::thread::spawn(move || {
            let result = session::run(ip, method, pin, cancel, &tx);
            let _ = tx.send(Event::End(result));
        });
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
                Event::Compare(code, answer) => {
                    let approved=!self.closing && self.phase!=Phase::Stopping && self.confirm(&format!("Questの両方の値と一致した場合だけ登録します。\n\n{code}\n\n一致していますか？"));
                    let _ = answer.send(approved);
                }
                Event::Paired(result) => {
                    self.phase = Phase::Idle;
                    self.reload();
                    self.text(
                        STATUS,
                        result
                            .err()
                            .unwrap_or("登録完了。Questで共有を開始してから接続してください"),
                    );
                }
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
                    self.auto.started = false;
                    self.auto.next =
                        Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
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
        if self.auto.id.is_some()
            && self
                .auto
                .next
                .is_none_or(|t| std::time::Instant::now() >= t)
        {
            self.auto.next = Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
            if let Some(live) = automation::running() {
                let peers = self.directory.lock().unwrap().peers();
                let target = self.auto.candidate(live, &peers);
                if !live
                    && self.auto.started
                    && matches!(self.phase, Phase::Connecting | Phase::Connected)
                {
                    self.disconnect();
                }
                if self.phase.can_connect(self.driver)
                    && !self.notices
                    && self.field(IP).is_empty()
                    && SendMessageW(self.control(LEGACY), BM_GETCHECK, 0, 0) == 0
                {
                    if let Some(p) = target {
                        self.auto.started = true;
                        self.connect(p.ip, p.method, Some(p.id));
                    }
                }
                self.buttons();
            }
        }
        if self.phase != Phase::Idle
            || SendMessageW(self.control(DEVICES), CB_GETDROPPEDSTATE, 0, 0) != 0
        {
            return;
        }
        let (local, peers, diag) = {
            let dir = self.directory.lock().unwrap();
            (dir.local.clone(), dir.peers(), dir.status.clone())
        };
        let visible = peers.iter().filter(|p| !p.ip.is_unspecified()).count();
        let interfaces = local
            .iter()
            .map(|n| format!("#{} {}", n.index, n.ip))
            .collect::<Vec<_>>()
            .join(" / ");
        let ips = format!(
            "{}  ·  Quest検出 {}件\n{}\n{}",
            diag,
            visible,
            interfaces,
            if visible == 0 {
                "Private・UDP 5353・VPN・端末分離を確認。FWは自動変更しません"
            } else {
                "候補名は未認証です。登録した鍵を接続時に確認します"
            }
        );
        if self.pc != ips {
            self.text(PC, &ips);
            self.pc = ips;
        }
        if peers != self.peers {
            let old = self.peers.get(self.selected(DEVICES).wrapping_sub(1));
            let index = old
                .and_then(|o| {
                    peers
                        .iter()
                        .position(|p| p.id == o.id && p.ip == o.ip)
                        .or_else(|| peers.iter().position(|p| p.id == o.id))
                })
                .or_else(|| {
                    if old.is_none()
                        && self.peers.is_empty()
                        && peers.iter().filter(|p| p.saved).count() == 1
                    {
                        peers.iter().position(|p| p.saved)
                    } else {
                        None
                    }
                })
                .map_or(0, |i| i + 1);
            SendMessageW(self.control(DEVICES), CB_RESETCONTENT, 0, 0);
            self.combo(DEVICES, "Quest を選択 / 手動登録");
            for p in &peers {
                self.combo(
                    DEVICES,
                    &format!(
                        "{}  ·  {}  {}  {}  {}",
                        p.name,
                        &p.id[..8],
                        if p.saved { "登録済" } else { "未登録" },
                        p.state,
                        if p.ip.is_unspecified() {
                            String::new()
                        } else {
                            p.ip.to_string()
                        }
                    ),
                );
            }
            self.select(DEVICES, index);
            if let Some(p) = peers.get(index.wrapping_sub(1)) {
                if p.state == "共有中" {
                    self.select(MODE, p.method as usize);
                }
            }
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
    if std::env::args().nth(1).as_deref() == Some("--watch") {
        automation::watch();
        return;
    }
    if automation::single("Local\\QuestUsbIpGui") {
        launch(false);
    }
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
            auto: Default::default(),
        };
        ui.layout();
        if smoke {
            // Hidden window only. Never start discovery, inspect the PC, run
            // the installer, or communicate with a driver in the smoke test.
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
            for id in PC..=AUTO {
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
        if let Ok(me) = identity::Identity::load() {
            ui.text(PCNAME, &identity::label(&me.id));
        }
        ui.auto.id = automation::target();
        ui.reload();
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

#[cfg(test)]
mod tls_tests;
