use crate::{driver, identity, wide, Peer};
use std::{fs, io, process::Command, ptr::null, time::Duration};
use windows_sys::Win32::{
    Foundation::*,
    System::{
        Diagnostics::ToolHelp::*, RemoteDesktop::ProcessIdToSessionId, Threading::CreateMutexW,
    },
};

const FILE: &str = "vrcft.dpapi";
pub fn target() -> Option<String> {
    let data = fs::read(identity::root().ok()?.join(FILE)).ok()?;
    let raw = identity::protect(&data, false).ok()?;
    let id = std::str::from_utf8(&raw).ok()?;
    identity::saved()
        .into_iter()
        .find(|(key, _)| key == id)
        .map(|p| p.0)
}

pub fn configure(id: Option<&str>) -> io::Result<()> {
    let file = identity::root()?.join(FILE);
    let exe = std::env::current_exe()?;
    let script = r#"$ErrorActionPreference='Stop'
    $run=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Run',$true)
    $name='QuestUsbIpVrcft'
    if ($env:QUSB_AUTO) {
        $run.SetValue($name,('"' + $env:QUSB_AUTO + '" --watch'))
    } else { $run.DeleteValue($name,$false) }"#;
    let mut cmd = driver::powershell(script)?;
    cmd.env_remove("QUSB_AUTO");
    if let Some(key) = id {
        if !identity::saved().iter().any(|(k, _)| k == key) || exe.as_os_str().len() > 245 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        cmd.env("QUSB_AUTO", &exe);
        fs::write(&file, identity::protect(key.as_bytes(), true)?)?;
    } else if file.try_exists()? {
        fs::remove_file(&file)?;
    }
    if let Err(err) = driver::capture(&mut cmd, Some(Duration::from_secs(6))) {
        if id.is_some() {
            let _ = fs::remove_file(file);
        }
        return Err(err);
    }
    if id.is_some() {
        Command::new(exe).arg("--watch").spawn()?;
    }
    Ok(())
}

// Session-local mutex handles live until process exit.
pub fn single(name: &str) -> bool {
    unsafe {
        let h = CreateMutexW(null(), 0, wide(name).as_ptr());
        !h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

fn session(pid: u32) -> Option<u32> {
    let mut id = 0;
    (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0).then_some(id)
}

pub fn running() -> Option<bool> {
    let current = session(std::process::id())?;
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut p: PROCESSENTRY32W = std::mem::zeroed();
        p.dwSize = std::mem::size_of_val(&p) as u32;
        let mut valid = Process32FirstW(snapshot, &mut p);
        let mut found = false;
        while valid != 0 {
            let n = p
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(p.szExeFile.len());
            if n == 19
                && String::from_utf16_lossy(&p.szExeFile[..n])
                    .eq_ignore_ascii_case("VRCFaceTracking.exe")
                && session(p.th32ProcessID) == Some(current)
            {
                found = true;
                break;
            }
            valid = Process32NextW(snapshot, &mut p);
        }
        let ok = found || GetLastError() == ERROR_NO_MORE_FILES;
        CloseHandle(snapshot);
        ok.then_some(found)
    }
}

pub fn watch() {
    if !single("Local\\QuestUsbIpWatcher") {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut last = false;
    while target().is_some() {
        if let Some(now) = running() {
            if now && !last {
                let _ = Command::new(&exe).arg("--vrcft").spawn();
            }
            last = now;
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

#[derive(Default)]
pub struct Auto {
    pub id: Option<String>,
    pub paused: bool,
    pub started: bool,
    pub next: Option<std::time::Instant>,
}
impl Auto {
    pub fn candidate(&mut self, live: bool, peers: &[Peer]) -> Option<Peer> {
        if !live {
            self.paused = false;
            return None;
        }
        if self.paused {
            return None;
        }
        let id = self.id.as_ref()?;
        peers
            .iter()
            .find(|p| p.saved && p.id == *id && p.ip.is_private() && p.state == "共有中")
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_selected_when_running() {
        let mut a = Auto::default();
        let mut p = Peer {
            id: "a".repeat(64),
            name: "Quest".into(),
            ip: "192.168.0.3".parse().unwrap(),
            method: 2,
            state: "共有中",
            saved: true,
        };
        let check =
            |a: &mut Auto, live, p: &Peer| a.candidate(live, std::slice::from_ref(p)).is_some();
        assert!(!check(&mut a, true, &p));
        a.id = Some(p.id.clone());
        assert!(!check(&mut a, false, &p));
        assert!(check(&mut a, true, &p));
        a.paused = true;
        assert!(!check(&mut a, true, &p));
        assert!(!check(&mut a, false, &p));
        p.ip = "10.0.0.7".parse().unwrap();
        assert!(check(&mut a, true, &p));
        p.saved = false;
        assert!(!check(&mut a, true, &p));
        p.saved = true;
        p.id = "b".repeat(64);
        assert!(!check(&mut a, true, &p));
    }
}
