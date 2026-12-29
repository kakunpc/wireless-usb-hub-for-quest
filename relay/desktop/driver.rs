use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    Checking,
    Absent,
    Ready,
    Conflict,
    Invalid,
    Restart,
    Cancelled,
    Failed,
}

impl Driver {
    pub fn label(self) -> &'static str {
        match self {
            Self::Checking => "環境を確認しています…",
            Self::Absent => "未導入  ·  初回セットアップが必要です",
            Self::Ready => "0.9.8.1  ·  検証済み",
            Self::Conflict => "別バージョンまたは不完全な導入を検出。上書きしません",
            Self::Invalid => "署名またはファイルの検証に失敗しました",
            Self::Restart => "Windowsを再起動してからアプリを開いてください",
            Self::Cancelled => "セットアップをキャンセルしました。再確認してください",
            Self::Failed => "導入または検証に失敗しました。既存環境を確認してください",
        }
    }
    fn parse(s: &str) -> Self {
        match s.trim() {
            "ready" => Self::Ready,
            "absent" => Self::Absent,
            "conflict" => Self::Conflict,
            "invalid" => Self::Invalid,
            "restart" => Self::Restart,
            "cancelled" => Self::Cancelled,
            _ => Self::Failed,
        }
    }
}

// No command shell for USB/IP arguments. Never display captured device output.
pub(super) fn capture(cmd: &mut Command, timeout: Option<Duration>) -> io::Result<String> {
    let mut child = cmd
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut pipe = child.stdout.take().unwrap().take(65537);
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes).map(|_| bytes)
    });
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            let bytes = reader.join().map_err(|_| io::Error::other("reader"))??;
            if status.success() && bytes.len() <= 65536 {
                return Ok(String::from_utf8_lossy(&bytes).into_owned());
            }
            return Err(io::Error::other("command failed"));
        }
        if timeout.is_some_and(|t| start.elapsed() > t) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

pub(super) fn powershell(script: &str) -> io::Result<Command> {
    let mut buf = [0u16; 512];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), 512) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(io::Error::last_os_error());
    }
    let system = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
    let base = system.join("WindowsPowerShell/v1.0");
    let mut cmd = Command::new(base.join("powershell.exe"));
    cmd.current_dir(system)
        .env("PSModulePath", base.join("Modules"))
        .args([
            "-NoLogo",
            "-NonInteractive",
            "-NoProfile",
            "-Command",
            script,
        ]);
    Ok(cmd)
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Nic {
    pub index: u32,
    pub ip: std::net::Ipv4Addr,
    pub prefix: u8,
}
pub fn parse_nics(text: &str) -> Vec<Nic> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.trim().split('|');
            let index = f.next()?.parse().ok()?;
            let ip = f.next()?.parse::<std::net::Ipv4Addr>().ok()?;
            let prefix = f.next()?.parse().ok()?;
            if !ip.is_private() || !(1..=32).contains(&prefix) || index == 0 {
                return None;
            }
            Some(Nic { index, ip, prefix })
        })
        .take(16)
        .collect()
}

pub fn interfaces() -> Result<Vec<Nic>, &'static str> {
    let script = r#"$ErrorActionPreference='Stop'
    foreach ($nic in Get-NetConnectionProfile) {
        if ([string]$nic.NetworkCategory -in 'Private','DomainAuthenticated') {
            foreach ($ip in Get-NetIPAddress -InterfaceIndex $nic.InterfaceIndex -AddressFamily IPv4 -AddressState Preferred -ErrorAction SilentlyContinue) {
                if (!$ip.SkipAsSource) { '{0}|{1}|{2}' -f $ip.InterfaceIndex,$ip.IPAddress,$ip.PrefixLength }
            }
        }
    }"#;
    let result = powershell(script)
        .and_then(|mut cmd| capture(&mut cmd, Some(Duration::from_secs(8))))
        .map_err(|_| "NIC取得失敗。PowerShell・NetTCPIP権限を確認")?;
    let nics = parse_nics(&result);
    if nics.is_empty() {
        Err("対象NICなし。信頼済みLANのPrivate設定と有効なIPv4を確認")
    } else {
        Ok(nics)
    }
}

fn action(path: Option<&Path>) -> io::Result<Driver> {
    let mut ps = powershell(include_str!("driver.ps1"))?;
    let timeout = if let Some(file) = path {
        ps.env("QUSB_PACKAGE", file).env("QUSB_ACTION", "install");
        None // never kill an installer or its UAC prompt
    } else {
        ps.env("QUSB_ACTION", "probe");
        Some(Duration::from_secs(30))
    };
    Ok(Driver::parse(&capture(&mut ps, timeout)?))
}

pub fn probe() -> Driver {
    action(None).unwrap_or(Driver::Failed)
}

pub fn install() -> io::Result<Driver> {
    let state = probe();
    if state != Driver::Absent {
        return Ok(state);
    }
    let base = std::env::temp_dir().join(format!(
        "qusb-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir(&base)?;
    let path = base.join("USBip-0.9.8.1-x64.exe");
    let result = (|| {
        let mut file = File::create_new(&path)?;
        file.write_all(include_bytes!("../../vendor/USBip-0.9.8.1-x64.exe"))?;
        file.sync_all()?;
        drop(file);
        // Deny replacement and writes from before hash/trust verification through setup exit.
        let _guard = OpenOptions::new().read(true).share_mode(1).open(&path)?;
        action(Some(&path))
    })();
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir(base);
    result
}

fn install_dir() -> io::Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("ProgramFiles").ok_or(io::ErrorKind::NotFound)?)
            .join("USBip"),
    )
}

// Acquire before signature checks; prevent a concurrent replacement between
// validation, attach, ownership checks and the final scoped detach.
pub fn pin_client() -> io::Result<[File; 2]> {
    let root = install_dir()?;
    let open = |name: &str| {
        OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(root.join(name))
    };
    Ok([open("usbip.exe")?, open("libusbip.dll")?])
}

pub fn usbip(args: &[&str]) -> io::Result<String> {
    let dir = install_dir()?;
    capture(
        Command::new(dir.join("usbip.exe"))
            .args(args)
            .current_dir(dir),
        Some(Duration::from_secs(30)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installation_outcomes() {
        for (s, expected) in [
            ("absent", Driver::Absent),
            ("ready", Driver::Ready),
            ("conflict", Driver::Conflict),
            ("invalid", Driver::Invalid),
            ("cancelled", Driver::Cancelled),
            ("restart", Driver::Restart),
            ("unknown", Driver::Failed),
        ] {
            assert_eq!(Driver::parse(s), expected);
        }
    }
}
