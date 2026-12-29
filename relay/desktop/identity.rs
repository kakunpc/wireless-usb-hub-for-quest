use ring::digest::{digest, SHA256};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
use zeroize::{Zeroize, Zeroizing};

pub fn valid_id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
pub fn name_ok(s: &str) -> bool {
    (1..=24).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
pub fn fingerprint(cert: &[u8]) -> String {
    use std::fmt::Write;
    digest(&SHA256, cert)
        .as_ref()
        .iter()
        .fold(String::new(), |mut s, b| {
            write!(&mut s, "{b:02x}").unwrap();
            s
        })
}

pub(super) fn protect(input: &[u8], encrypt: bool) -> io::Result<Zeroizing<Vec<u8>>> {
    if input.is_empty() || input.len() > 65536 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let src = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_ptr() as *mut _,
    };
    let mut dst = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &src,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        } else {
            CryptUnprotectData(
                &src,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let buf = std::slice::from_raw_parts_mut(dst.pbData, dst.cbData as usize);
        let out = Zeroizing::new(buf.to_vec());
        buf.zeroize();
        LocalFree(dst.pbData.cast());
        Ok(out)
    }
}

pub struct Identity {
    pub cert: Vec<u8>,
    pub key: Zeroizing<Vec<u8>>,
    pub id: String,
}
impl Identity {
    pub fn generate() -> io::Result<Self> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(io::Error::other)?;
        let cert = rcgen::CertificateParams::new(vec!["quest-usb.local".into()])
            .and_then(|params| params.self_signed(&key))
            .map_err(io::Error::other)?
            .der()
            .to_vec();
        Ok(Self {
            id: fingerprint(&cert),
            cert,
            key: Zeroizing::new(key.serialize_der()),
        })
    }
    pub fn load() -> io::Result<Self> {
        let file = root()?.join("identity.dpapi");
        if !file.try_exists()? {
            let fresh = Self::generate()?;
            let mut raw = Zeroizing::new((fresh.cert.len() as u32).to_be_bytes().to_vec());
            raw.extend(&fresh.cert);
            raw.extend_from_slice(&fresh.key);
            let protected = protect(&raw, true)?;
            let mut out = fs::File::create_new(&file)?;
            out.write_all(&protected)?;
            out.sync_all()?;
            return Ok(fresh);
        }
        let raw = protect(&fs::read(file)?, false)?;
        if raw.len() < 5 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let end = 4 + u32::from_be_bytes(raw[..4].try_into().unwrap()) as usize;
        if end >= raw.len() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let cert = raw[4..end].to_vec();
        Ok(Self {
            id: fingerprint(&cert),
            cert,
            key: Zeroizing::new(raw[end..].to_vec()),
        })
    }
}
pub(super) fn root() -> io::Result<PathBuf> {
    #[cfg(test)]
    let dir = std::env::temp_dir().join(format!(
        "qusb-tests-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    #[cfg(not(test))]
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?)
        .join("QuestUsbIp");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}
pub fn label(id: &str) -> String {
    root()
        .and_then(|d| fs::read_to_string(d.join("label")))
        .ok()
        .filter(|x| name_ok(x))
        .unwrap_or_else(|| format!("PC-{}", &id[..6]))
}
pub fn rename(s: &str) -> io::Result<()> {
    if !name_ok(s) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    fs::write(root()?.join("label"), s)
}
pub fn saved() -> Vec<(String, String)> {
    let mut result = vec![];
    let Ok(files) = root().and_then(fs::read_dir) else {
        return result;
    };
    for f in files.flatten().take(128) {
        let path = f.path();
        if path.extension().and_then(|s| s.to_str()) != Some("pin") {
            continue;
        }
        let Some(id) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| valid_id(s))
        else {
            continue;
        };
        if let Ok(raw) = fs::read(&path).and_then(|b| protect(&b, false)) {
            if let Some(name) = std::str::from_utf8(&raw)
                .ok()
                .and_then(|s| s.strip_prefix(id))
                .filter(|s| name_ok(s))
            {
                result.push((id.to_owned(), name.to_owned()));
            }
        }
    }
    result.sort();
    result
}
pub fn remember(id: &str, name: &str) -> io::Result<()> {
    if !valid_id(id) || !name_ok(name) || saved().len() >= 32 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let data = protect(format!("{id}{name}").as_bytes(), true)?;
    fs::File::create_new(root()?.join(format!("{id}.pin")))?.write_all(&data)
}
pub fn forget(id: &str) -> io::Result<()> {
    if !valid_id(id) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    fs::remove_file(root()?.join(format!("{id}.pin")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_lifecycle() {
        let dir = root().unwrap();
        let id = Identity::load().unwrap().id;
        assert_eq!(id, Identity::load().unwrap().id);
        let a = Identity::generate().unwrap().id;
        let b = Identity::generate().unwrap().id;
        remember(&a, "Quest").unwrap();
        remember(&b, "Quest").unwrap();
        assert_eq!(saved().len(), 2);
        assert!(remember(&a, "Other").is_err());
        forget(&a).unwrap();
        assert_eq!(saved(), vec![(b.clone(), "Quest".to_string())]);
        remember(&a, "Quest").unwrap();
        forget(&a).unwrap();
        forget(&b).unwrap();
        assert!(saved().is_empty());
        fs::remove_file(dir.join("identity.dpapi")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn protected_identity() {
        let key = Identity::generate().unwrap();
        let mut blob = protect(&key.key, true).unwrap();
        assert_eq!(protect(&blob, false).unwrap(), key.key);
        blob[0] ^= 1;
        assert!(protect(&blob, false).is_err());
        assert!(valid_id(&key.id));
        assert!(!valid_id("../x"));
        assert!(!name_ok("PC|ip"));
    }
}
