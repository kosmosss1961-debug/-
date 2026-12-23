//! Пароли: отдельный зашифрованный контейнер и импорт из браузеров.
//!
//! Контейнер `%LOCALAPPDATA%\Strizh\passwords.dat` — не база данных, а
//! отдельный файл в формате Chrome-style v10:
//!
//! ```text
//! MAGIC(8) | version u32 | key_len u32 | DPAPI(key) | nonce(12) | AES-256-GCM(JSON)
//! ```
//!
//! 32-байтовый AES-ключ защиты сам хранится в контейнере, обёрнутый DPAPI
//! (`CryptProtectData`) — только ваша учётная запись Windows может его снять,
//! как у паролей Chrome. Импорт читает файлы браузеров ТОЛЬКО по явной
//! команде пользователя, ничего не сканирует в фоне.
//!
//! Поддерживаемые источники:
//! * Chrome и Yandex Browser (Chromium `Login Data` + `Local State`, v10/v11);
//! * Firefox (`logins.json` + `key4.db`) — алгоритм NSS без библиотеки NSS
//!   (порт firepwd.py, lclevy/firepwd, GPL-2.0: PBES2/3DES, AES-256-CBC).

use std::path::{Path, PathBuf};

use aes::Aes256;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use hmac::{Hmac, Mac};
use rusqlite::OpenFlags;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};

#[cfg(test)]
type Aes256CbcEnc = cbc::Encryptor<Aes256>;
type Aes256CbcDec = cbc::Decryptor<Aes256>;
type Des3CbcDec = cbc::Decryptor<des::TdesEde3>;
type HmacSha1 = Hmac<Sha1>;

const MAGIC: &[u8; 8] = b"STRIZHPW";
const VERSION: u32 = 1;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
/// CKA_ID ключа Firefox (nssPrivate.a102).
const FIREFOX_CKA_ID: &[u8] = &[
    0xf8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01,
];

/// Запись контейнера.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PasswordEntry {
    /// Откуда запись: URL первого входа (origin) или имя браузера-источника.
    pub origin: String,
    pub username: String,
    pub password: String,
}

/// Хранилище паролей: отдельный зашифрованный файл.
pub struct PasswordStore {
    path: PathBuf,
    pub entries: Vec<PasswordEntry>,
}

impl PasswordStore {
    pub fn default_path() -> PathBuf {
        crate::store::default_data_dir().join("passwords.dat")
    }

    /// Открыть контейнер (отсутствие файла — пустое хранилище).
    pub fn open(path: PathBuf) -> Self {
        let entries = Self::load_from(&path).unwrap_or_default();
        Self { path, entries }
    }

    pub fn open_default() -> Self {
        Self::open(Self::default_path())
    }

    fn load_from(path: &Path) -> Result<Vec<PasswordEntry>, String> {
        let raw = std::fs::read(path).map_err(|e| format!("чтение контейнера: {e}"))?;
        parse_container(&raw)
    }

    pub fn save(&self) -> Result<(), String> {
        let blob = build_container(&self.entries)?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("создание папки: {e}"))?;
        }
        std::fs::write(&self.path, blob).map_err(|e| format!("запись контейнера: {e}"))
    }

    /// Добавить или заменить запись с тем же origin+username.
    pub fn upsert(&mut self, entry: PasswordEntry) {
        if let Some(slot) = self
            .entries
            .iter_mut()
            .find(|e| e.origin == entry.origin && e.username == entry.username)
        {
            *slot = entry;
        } else {
            self.entries.push(entry);
        }
    }

    pub fn remove(&mut self, idx: usize) {
        if idx < self.entries.len() {
            self.entries.remove(idx);
        }
    }

    /// Импорт из браузера с сохранением в контейнер.
    /// Возвращает (добавлено, обновлено).
    pub fn import(&mut self, source: ImportSource) -> Result<(usize, usize), String> {
        let fresh = match source {
            ImportSource::Chrome => import_chromium(ChromiumKind::Chrome)?,
            ImportSource::Yandex => import_chromium(ChromiumKind::Yandex)?,
            ImportSource::Firefox => import_firefox()?,
        };
        let mut added = 0;
        let mut updated = 0;
        for e in fresh {
            let existed = self
                .entries
                .iter()
                .any(|x| x.origin == e.origin && x.username == e.username);
            self.upsert(e);
            if existed {
                updated += 1;
            } else {
                added += 1;
            }
        }
        self.save()?;
        Ok((added, updated))
    }
}

/// Источник импорта (кнопки диалога).
#[derive(Clone, Copy)]
pub enum ImportSource {
    Chrome,
    Yandex,
    Firefox,
}

// ---------------------------------------------------------------------------
// Контейнер: DPAPI + AES-256-GCM
// ---------------------------------------------------------------------------

fn build_container(entries: &[PasswordEntry]) -> Result<Vec<u8>, String> {
    let key = random_32()?;
    let nonce_bytes = random_bytes(NONCE_LEN)?;
    let json = serde_json::to_vec(entries).map_err(|e| format!("json: {e}"))?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let nonce = Nonce::from_slice(&nonce_bytes);
    let sealed = cipher
        .encrypt(nonce, json.as_slice())
        .map_err(|e| format!("шифрование: {e}"))?;
    let wrapped = dpapi_protect(&key)?;

    let mut out = Vec::with_capacity(8 + 4 + 4 + wrapped.len() + NONCE_LEN + sealed.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(wrapped.len() as u32).to_le_bytes());
    out.extend_from_slice(&wrapped);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&sealed);
    Ok(out)
}

fn parse_container(raw: &[u8]) -> Result<Vec<PasswordEntry>, String> {
    if raw.len() < 16 || &raw[..8] != MAGIC {
        return Err("контейнер паролей повреждён (не тот файл)".into());
    }
    let ver = u32::from_le_bytes(raw[8..12].try_into().unwrap());
    if ver != VERSION {
        return Err(format!("неподдерживаемая версия контейнера: {ver}"));
    }
    let key_len = u32::from_le_bytes(raw[12..16].try_into().unwrap()) as usize;
    let mut off = 16;
    let wrapped = raw
        .get(off..off + key_len)
        .ok_or("контейнер обрезан (ключ)")?;
    off += key_len;
    let nonce = raw
        .get(off..off + NONCE_LEN)
        .ok_or("контейнер обрезан (nonce)")?;
    off += NONCE_LEN;
    let sealed = raw.get(off..).ok_or("контейнер обрезан (данные)")?;

    let key = dpapi_unprotect(wrapped)?;
    if key.len() != KEY_LEN {
        return Err("неверная длина ключа контейнера".into());
    }
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let json = cipher
        .decrypt(Nonce::from_slice(nonce), sealed)
        .map_err(|_| "контейнер не расшифровывается (другой пользователь Windows?)".to_string())?;
    serde_json::from_slice(&json).map_err(|e| format!("контейнер: неверный json: {e}"))
}

fn dpapi_protect(data: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };
    let mut input = data.to_vec();
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &CRYPT_INTEGER_BLOB {
                cbData: data.len() as u32,
                pbData: input.as_mut_ptr(),
            },
            windows::core::w!(""),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
        .map_err(|e| format!("DPAPI protect: {e}"))?;
    }
    let protected = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    unsafe {
        windows::Win32::Foundation::LocalFree(Some(
            windows::Win32::Foundation::HLOCAL(out.pbData as *mut _),
        ));
    }
    Ok(protected)
}

fn dpapi_unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };
    let mut input = data.to_vec();
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &CRYPT_INTEGER_BLOB {
                cbData: data.len() as u32,
                pbData: input.as_mut_ptr(),
            },
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
        .map_err(|e| format!("DPAPI unprotect: {e}"))?;
    }
    let plain = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    unsafe {
        windows::Win32::Foundation::LocalFree(Some(
            windows::Win32::Foundation::HLOCAL(out.pbData as *mut _),
        ));
    }
    Ok(plain)
}

fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
    use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    let mut buf = vec![0u8; n];
    let st = unsafe { BCryptGenRandom(None, &mut buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if !st.is_ok() {
        return Err(format!("генератор случайных чисел: {st:?}"));
    }
    Ok(buf)
}

fn random_32() -> Result<Vec<u8>, String> {
    random_bytes(KEY_LEN)
}

// ---------------------------------------------------------------------------
// Импорт: Chrome / Yandex (Chromium)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum ChromiumKind {
    Chrome,
    Yandex,
}

fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local"))
}

/// Chromium: `Local State` (os_crypt.encrypted_key → DPAPI → AES-256-GCM)
/// + `Login Data` (таблица logins, префикс v10/v11).
fn import_chromium(kind: ChromiumKind) -> Result<Vec<PasswordEntry>, String> {
    let base = match kind {
        ChromiumKind::Chrome => local_app_data().join("Google").join("Chrome").join("User Data"),
        ChromiumKind::Yandex => local_app_data()
            .join("Yandex")
            .join("YandexBrowser")
            .join("User Data"),
    };
    let name = match kind {
        ChromiumKind::Chrome => "Chrome",
        ChromiumKind::Yandex => "Yandex Browser",
    };
    if !base.is_dir() {
        return Err(format!("{name}: не найдена папка профиля"));
    }

    // --- ключ из Local State ---
    let state_path = base.join("Local State");
    let state_text =
        std::fs::read_to_string(&state_path).map_err(|e| format!("{name}: Local State: {e}"))?;
    let state: serde_json::Value =
        serde_json::from_str(&state_text).map_err(|e| format!("{name}: Local State: {e}"))?;
    let enc_key = state
        .get("os_crypt")
        .and_then(|o| o.get("encrypted_key"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("{name}: нет os_crypt.encrypted_key"))?;
    let key_blob = base64::engine::general_purpose::STANDARD
        .decode(enc_key)
        .map_err(|e| format!("{name}: base64 ключа: {e}"))?;
    // "DPAPI" (5 байт) + защищённый блок
    if key_blob.len() <= 5 || &key_blob[..5] != b"DPAPI" {
        return Err(format!("{name}: неожиданный формат ключа (возможно, App-Bound)"));
    }
    let aes_key = dpapi_unprotect(&key_blob[5..])?;
    if aes_key.len() != KEY_LEN {
        return Err(format!("{name}: неверная длина ключа"));
    }

    // --- Login Data (SQLite, копия — файл может быть заблокирован браузером) ---
    let login_db = base.join("Default").join("Login Data");
    if !login_db.is_dir() && !login_db.is_file() {
        // некоторые сборки хранят Default иначе — ищем первый профиль с БД
        let fallback = std::fs::read_dir(&base)
            .map_err(|e| format!("{name}: {e}"))?
            .flatten()
            .map(|e| e.path().join("Login Data"))
            .find(|p| p.is_file());
        let Some(fallback) = fallback else {
            return Err(format!("{name}: нет Login Data"));
        };
        return read_chromium_logins(&fallback, &aes_key, name);
    }
    read_chromium_logins(&login_db, &aes_key, name)
}

fn read_chromium_logins(
    db: &Path,
    aes_key: &[u8],
    name: &str,
) -> Result<Vec<PasswordEntry>, String> {
    let tmp = std::env::temp_dir().join(format!(
        "strizh-logins-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    std::fs::copy(db, &tmp).map_err(|e| format!("{name}: копия Login Data: {e}"))?;
    let result = read_chromium_logins_inner(&tmp, aes_key, name);
    let _ = std::fs::remove_file(&tmp);
    result
}

fn read_chromium_logins_inner(
    db: &Path,
    aes_key: &[u8],
    name: &str,
) -> Result<Vec<PasswordEntry>, String> {
    let conn = rusqlite::Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("{name}: открытие Login Data: {e}"))?;
    let mut stmt = conn
        .prepare("SELECT origin_url, username_value, password_value FROM logins")
        .map_err(|e| format!("{name}: запрос logins: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Vec<u8>>(2)?,
            ))
        })
        .map_err(|e| format!("{name}: чтение logins: {e}"))?;

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(aes_key));
    let mut out = Vec::new();
    let mut app_bound = 0usize;
    for row in rows {
        let (origin, user, blob) = row.map_err(|e| format!("{name}: строка: {e}"))?;
        if blob.len() < 3 + NONCE_LEN + 16 {
            continue;
        }
        let prefix = &blob[..3];
        if prefix != b"v10" && prefix != b"v11" {
            // v20 — App-Bound Encryption (Chrome 127+): расшифровать без
            // привилегий системы невозможно.
            app_bound += 1;
            continue;
        }
        let nonce = &blob[3..3 + NONCE_LEN];
        let sealed = &blob[3 + NONCE_LEN..];
        let Ok(plain) = cipher.decrypt(Nonce::from_slice(nonce), sealed) else {
            app_bound += 1;
            continue;
        };
        out.push(PasswordEntry {
            origin,
            username: user,
            password: String::from_utf8_lossy(&plain).into_owned(),
        });
    }
    if out.is_empty() && app_bound > 0 {
        return Err(format!(
            "{name}: {app_bound} записей защищены App-Bound шифрованием — \
             обновите/экспортируйте их в браузе вручную"
        ));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Импорт: Firefox (logins.json + key4.db, порт алгоритма NSS/firepwd)
// ---------------------------------------------------------------------------

/// Все профили Firefox с паролями.
fn import_firefox() -> Result<Vec<PasswordEntry>, String> {
    let appdata = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Roaming"));
    let profiles = appdata.join("Mozilla").join("Firefox").join("Profiles");
    let rd = std::fs::read_dir(&profiles)
        .map_err(|_| "Firefox: папка профилей не найдена".to_string())?;
    let mut out = Vec::new();
    let mut last_err = String::new();
    let mut found_profile = false;
    for dir in rd.flatten() {
        let p = dir.path();
        let logins = p.join("logins.json");
        let key4 = p.join("key4.db");
        if !logins.is_file() || !key4.is_file() {
            continue;
        }
        found_profile = true;
        match import_firefox_profile(&p) {
            Ok(mut entries) => out.append(&mut entries),
            Err(e) => last_err = e,
        }
    }
    if !found_profile {
        return Err("Firefox: нет профилей с logins.json и key4.db".into());
    }
    if out.is_empty() && !last_err.is_empty() {
        return Err(last_err);
    }
    Ok(out)
}

fn import_firefox_profile(profile: &Path) -> Result<Vec<PasswordEntry>, String> {
    let master = firefox_master_key(profile)?;
    let key4 = std::fs::read_to_string(profile.join("logins.json"))
        .map_err(|e| format!("Firefox: logins.json: {e}"))?;
    let json: serde_json::Value =
        serde_json::from_str(&key4).map_err(|e| format!("Firefox: logins.json: {e}"))?;
    let logins = json
        .get("logins")
        .and_then(|v| v.as_array())
        .ok_or("Firefox: в logins.json нет записей")?;

    let use_aes = master.len() == 32;
    let mut out = Vec::new();
    for row in logins {
        let Some(enc_user) = row.get("encryptedUsername").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(enc_pass) = row.get("encryptedPassword").and_then(|v| v.as_str()) else {
            continue;
        };
        let origin = row
            .get("hostname")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let (Some(user), Some(pass)) = (
            firefox_decrypt_login(enc_user, &master, use_aes),
            firefox_decrypt_login(enc_pass, &master, use_aes),
        ) else {
            continue;
        };
        out.push(PasswordEntry {
            origin,
            username: user,
            password: pass,
        });
    }
    if out.is_empty() {
        return Err("Firefox: не удалось расшифровать записи (мастер-пароль?)".into());
    }
    Ok(out)
}

/// Мастер-ключ из key4.db: проверка пароля + расшифровка nssPrivate.a11.
fn firefox_master_key(profile: &Path) -> Result<Vec<u8>, String> {
    let conn = rusqlite::Connection::open_with_flags(
        profile.join("key4.db"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| format!("Firefox: key4.db: {e}"))?;

    let (global_salt, item2): (Vec<u8>, Vec<u8>) = conn
        .query_row(
            "SELECT item1, item2 FROM metadata WHERE id = 'password'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| format!("Firefox: metadata: {e}"))?;

    let check = pbes2_decrypt(&item2, b"", &global_salt)
        .map_err(|e| format!("Firefox: проверка ключа: {e}"))?;
    if pkcs7_unpad(&check).as_deref() != Some(b"password-check") {
        return Err(
            "Firefox: установлен мастер-пароль — снимите его в Firefox и повторите импорт".into(),
        );
    }

    let (a11, a102): (Vec<u8>, Option<Vec<u8>>) = conn
        .query_row(
            "SELECT a11, a102 FROM nssPrivate WHERE a11 IS NOT NULL",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| format!("Firefox: nssPrivate: {e}"))?;
    if a102.as_deref().unwrap_or_default() != FIREFOX_CKA_ID {
        return Err("Firefox: неподдерживаемый ключ (нет CKA_ID)".into());
    }
    let clear = pbes2_decrypt(&a11, b"", &global_salt)?;
    // clear = ключ + PKCS7-паддинг: 48 → AES-256 (32), 32 → 3DES (24).
    let key = match pkcs7_unpad(&clear) {
        Some(k) if k.len() == 32 || k.len() == 24 => k,
        _ if clear.len() == 48 => clear[..32].to_vec(),
        _ if clear.len() == 32 => clear[..24].to_vec(),
        _ => return Err("Firefox: неверная длина мастер-ключа".into()),
    };
    Ok(key)
}

/// Расшифровка поля logins.json (base64 → ASN.1 {key_id, iv, ct} → CBC).
fn firefox_decrypt_login(enc: &str, master: &[u8], use_aes: bool) -> Option<String> {
    let raw = base64::engine::general_purpose::STANDARD.decode(enc).ok()?;
    let node = parse_der(&raw).ok()?;
    let seq = node.as_seq()?;
    // SEQUENCE { OCTETSTRING key_id, SEQUENCE { OID, OCTETSTRING iv }, OCTETSTRING ct }
    let iv = seq.get(1)?.as_seq()?.get(1)?.as_octet()?;
    let ct = seq.get(2)?.as_octet()?;
    let clear = if use_aes {
        if master.len() != 32 || iv.len() != 16 {
            return None;
        }
        let mut buf = ct.clone();
        Aes256CbcDec::new(master.into(), iv.as_slice().into())
            .decrypt_padded_mut::<cbc::cipher::block_padding::Pkcs7>(&mut buf)
            .ok()?
            .to_vec()
    } else {
        if master.len() != 24 || iv.len() != 8 {
            return None;
        }
        let mut buf = ct.clone();
        Des3CbcDec::new(master.into(), iv.as_slice().into())
            .decrypt_padded_mut::<cbc::cipher::block_padding::Pkcs7>(&mut buf)
            .ok()?
            .to_vec()
    };
    Some(String::from_utf8_lossy(&clear).into_owned())
}

/// Расшифровка PBE-записи key4.db (password-check или a11).
/// Порядок действий — порт firepwd.py (lclevy/firepwd, GPL-2.0).
fn pbes2_decrypt(item: &[u8], master_password: &[u8], global_salt: &[u8]) -> Result<Vec<u8>, String> {
    let outer = parse_der(item)?;
    let outer = outer.as_seq().ok_or("Firefox: ASN.1: не SEQUENCE")?;
    let algo = outer
        .first()
        .and_then(|n| n.as_seq())
        .ok_or("Firefox: ASN.1: нет алгоритма")?;
    let encrypted = outer
        .get(1)
        .and_then(|n| n.as_octet())
        .ok_or("Firefox: ASN.1: нет шифротекста")?;

    let oid = algo
        .first()
        .and_then(|n| n.as_oid())
        .ok_or("Firefox: ASN.1: нет OID")?;

    if oid == OID_PBES2 {
        // PBES2: PBKDF2-HMAC-SHA256 + AES-256-CBC (NSS ≥ 3.49 / Firefox ≥ 75)
        let params = algo
            .get(1)
            .and_then(|n| n.as_seq())
            .ok_or("Firefox: ASN.1: нет параметров PBES2")?;
        let kdf = params
            .first()
            .and_then(|n| n.as_seq())
            .ok_or("Firefox: ASN.1: нет PBKDF2")?;
        if kdf.first().and_then(|n| n.as_oid()).map(|v| v.as_slice()) != Some(OID_PBKDF2) {
            return Err("Firefox: не PBKDF2".into());
        }
        let kdf_p = kdf
            .get(1)
            .and_then(|n| n.as_seq())
            .ok_or("Firefox: ASN.1: нет параметров PBKDF2")?;
        let entry_salt = kdf_p
            .first()
            .and_then(|n| n.as_octet())
            .ok_or("Firefox: нет entrySalt")?;
        let iterations = kdf_p
            .get(1)
            .and_then(|n| n.as_int())
            .unwrap_or(1)
            .max(1) as u32;
        let dk_len = kdf_p.get(2).and_then(|n| n.as_int()).unwrap_or(32) as usize;

        let cipher_seq = params
            .get(1)
            .and_then(|n| n.as_seq())
            .ok_or("Firefox: ASN.1: нет шифра")?;
        if cipher_seq.first().and_then(|n| n.as_oid()).map(|v| v.as_slice())
            != Some(OID_AES256_CBC)
        {
            return Err("Firefox: не AES-256-CBC".into());
        }
        let iv14 = cipher_seq
            .get(1)
            .and_then(|n| n.as_octet())
            .ok_or("Firefox: нет IV")?;

        // k = SHA1(globalSalt || masterPassword); key = PBKDF2(k, entrySalt, …)
        let mut h = Sha1::new();
        h.update(global_salt);
        h.update(master_password);
        let k = h.finalize();
        let key = pbkdf2_hmac_sha256(&k, entry_salt, iterations, dk_len)?;
        // IV = DER-обёртка NSS: 0x04 0x0e || iv(14) = 16 байт.
        let mut iv = Vec::with_capacity(16);
        iv.extend_from_slice(&[0x04, 0x0e]);
        iv.extend_from_slice(iv14);
        if key.len() != 32 || iv.len() != 16 {
            return Err("Firefox: неверные размеры key/iv".into());
        }
        let mut buf = encrypted.clone();
        Aes256CbcDec::new(key.as_slice().into(), iv.as_slice().into())
            .decrypt_padded_mut::<cbc::cipher::block_padding::Pkcs7>(&mut buf)
            .map_err(|e| format!("Firefox: AES-CBC: {e}"))
            .map(|v| v.to_vec())
    } else if oid == OID_PBE_3DES {
        // pbeWithSha1AndTripleDES-CBC (старые key4.db)
        let p = algo
            .get(1)
            .and_then(|n| n.as_seq())
            .ok_or("Firefox: ASN.1: нет параметров 3DES-PBE")?;
        let entry_salt = p
            .first()
            .and_then(|n| n.as_octet())
            .ok_or("Firefox: нет entrySalt")?;
        let clear = decrypt_moz_3des(global_salt, master_password, entry_salt, encrypted);
        Ok(clear)
    } else {
        Err("Firefox: неизвестный PBE-алгоритм".into())
    }
}

/// Классическая схема Mozilla (key3/key4): SHA1 + HMAC-SHA1 → 3DES-CBC.
fn decrypt_moz_3des(
    global_salt: &[u8],
    master_password: &[u8],
    entry_salt: &[u8],
    encrypted: &[u8],
) -> Vec<u8> {
    let mut h = Sha1::new();
    h.update(global_salt);
    h.update(master_password);
    let hp = h.finalize();

    let mut pes = entry_salt.to_vec();
    pes.resize(20, 0);

    let mut h = Sha1::new();
    h.update(hp);
    h.update(entry_salt);
    let chp = h.finalize();

    let k1 = hmac_sha1(&chp, &[&pes, entry_salt].concat());
    let tk = hmac_sha1(&chp, &pes);
    let k2 = hmac_sha1(&chp, &[&tk, entry_salt].concat());
    let mut k = Vec::with_capacity(40);
    k.extend_from_slice(&k1);
    k.extend_from_slice(&k2);

    if encrypted.len() % 8 != 0 || k.len() < 32 {
        return Vec::new();
    }
    let mut clear = encrypted.to_vec();
    let iv: [u8; 8] = k[32..40].try_into().unwrap();
    let key: [u8; 24] = k[..24].try_into().unwrap();
    let dec = cbc::Decryptor::<des::TdesEde3>::new(key[..].into(), iv[..].into());
    use cbc::cipher::BlockDecryptMut;
    let r = dec.decrypt_padded_mut::<cbc::cipher::block_padding::Pkcs7>(&mut clear);
    match r {
        Ok(v) => v.to_vec(),
        Err(_) => {
            // без валидации паддинга (NSS в check сравнивает raw)
            let dec =
                cbc::Decryptor::<des::TdesEde3>::new_from_slices(&key, &iv).expect("24/8");
            dec.decrypt_padded_mut::<cbc::cipher::block_padding::NoPadding>(&mut clear)
                .map(|v| v.to_vec())
                .unwrap_or_default()
        }
    }
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <HmacSha1 as Mac>::new_from_slice(key).expect("hmac-sha1 key");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn pbkdf2_hmac_sha256(
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    dk_len: usize,
) -> Result<Vec<u8>, String> {
    use pbkdf2::pbkdf2_hmac_array;
    // pbkdf2 crate принимает только константную длину — для dk_len 32 и 24:
    if dk_len == 32 {
        Ok(pbkdf2_hmac_array::<Sha256, 32>(password, salt, iterations).to_vec())
    } else if dk_len == 24 {
        Ok(pbkdf2_hmac_array::<Sha256, 24>(password, salt, iterations).to_vec())
    } else {
        Err(format!("Firefox: неподдерживаемая длина ключа: {dk_len}"))
    }
}

fn pkcs7_unpad(data: &[u8]) -> Option<Vec<u8>> {
    let pad = *data.last()? as usize;
    if pad == 0 || pad > 16 || pad > data.len() {
        return None;
    }
    if data[data.len() - pad..].iter().any(|&b| b as usize != pad) {
        return None;
    }
    Some(data[..data.len() - pad].to_vec())
}

// ---------------------------------------------------------------------------
// Минимальный DER-парсер (только то, что нужно key4.db)
// ---------------------------------------------------------------------------

const OID_PBES2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0d];
const OID_PBKDF2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0c];
const OID_PBE_3DES: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x05, 0x01, 0x03];
const OID_AES256_CBC: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x2a];

#[derive(Debug, PartialEq)]
enum Der {
    Seq(Vec<Der>),
    Octet(Vec<u8>),
    Oid(Vec<u8>),
    Int(i64),
    Null,
    Other,
}

impl Der {
    fn as_seq(&self) -> Option<&Vec<Der>> {
        match self {
            Der::Seq(v) => Some(v),
            _ => None,
        }
    }
    fn as_octet(&self) -> Option<&Vec<u8>> {
        match self {
            Der::Octet(v) => Some(v),
            _ => None,
        }
    }
    fn as_oid(&self) -> Option<&Vec<u8>> {
        match self {
            Der::Oid(v) => Some(v),
            _ => None,
        }
    }
    fn as_int(&self) -> Option<i64> {
        match self {
            Der::Int(v) => Some(*v),
            _ => None,
        }
    }
}

fn parse_der(data: &[u8]) -> Result<Der, String> {
    let (node, used) = parse_der_one(data)?;
    if used != data.len() {
        return Err(format!("DER: прочитано {used} из {}", data.len()));
    }
    Ok(node)
}

fn parse_der_one(data: &[u8]) -> Result<(Der, usize), String> {
    if data.len() < 2 {
        return Err("DER: слишком короткий тег".into());
    }
    let tag = data[0];
    let (len, hdr) = read_len(&data[1..])?;
    let body_start = 1 + hdr;
    if data.len() < body_start + len {
        return Err("DER: тело короче объявленной длины".into());
    }
    let body = &data[body_start..body_start + len];
    let node = match tag {
        0x30 => {
            let mut items = Vec::new();
            let mut off = 0;
            while off < body.len() {
                let (n, used) = parse_der_one(&body[off..])?;
                items.push(n);
                off += used;
            }
            Der::Seq(items)
        }
        0x04 => Der::Octet(body.to_vec()),
        0x06 => Der::Oid(body.to_vec()),
        0x02 => {
            let mut v: i64 = 0;
            for &b in body {
                v = (v << 8) | b as i64;
            }
            Der::Int(v)
        }
        0x05 => Der::Null,
        _ => Der::Other,
    };
    Ok((node, body_start + len))
}

fn read_len(data: &[u8]) -> Result<(usize, usize), String> {
    let first = *data.first().ok_or("DER: нет длины")?;
    if first & 0x80 == 0 {
        return Ok((first as usize, 1));
    }
    let n = (first & 0x7f) as usize;
    if n == 0 || n > 4 || data.len() < 1 + n {
        return Err("DER: некорректная длина".into());
    }
    let mut v = 0usize;
    for &b in &data[1..1 + n] {
        v = (v << 8) | b as usize;
    }
    Ok((v, 1 + n))
}

// ---------------------------------------------------------------------------
// Тесты (на CI выполняются на Windows — DPAPI настоящий)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_roundtrip() {
        let dir = std::env::temp_dir().join(format!("strizh-pw-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("passwords.dat");

        let mut store = PasswordStore::open(path.clone());
        assert!(store.entries.is_empty());
        store.upsert(PasswordEntry {
            origin: "https://example.com".into(),
            username: "user".into(),
            password: "секрет-123".into(),
        });
        store.save().expect("save");

        let loaded = PasswordStore::open(path.clone());
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].password, "секрет-123");
        assert_eq!(loaded.entries[0].username, "user");

        // файл не содержит пароль открытым текстом
        let raw = std::fs::read(&path).unwrap();
        let plain = "секрет-123".as_bytes();
        assert!(!raw.windows(plain.len()).any(|w| w == plain));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dpapi_roundtrip() {
        let data = "строж-контейнер-ключ-32байта-!!".as_bytes();
        let wrapped = dpapi_protect(data).expect("protect");
        assert_ne!(wrapped.as_slice(), data);
        let back = dpapi_unprotect(&wrapped).expect("unprotect");
        assert_eq!(back, data);
    }

    #[test]
    fn chromium_v10_decrypt() {
        // Ключ известен, blob собирается как это делает Chrome.
        let key = [7u8; 32];
        let nonce = [9u8; 12];
        let plain = b"https://site.test|user|pass";
        let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
        let sealed = cipher
            .encrypt(Nonce::from_slice(&nonce), plain.as_slice())
            .unwrap();
        let mut blob = b"v10".to_vec();
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&sealed);

        assert_eq!(blob.len(), 3 + 12 + plain.len() + 16);
        let n = &blob[3..15];
        let out = cipher.decrypt(Nonce::from_slice(n), &blob[15..]).unwrap();
        assert_eq!(out, plain);
    }

    #[test]
    fn pkcs7_and_asn1() {
        assert_eq!(pkcs7_unpad(b"password-check\x02\x02"), Some(b"password-check".to_vec()));
        assert_eq!(pkcs7_unpad(b"12345678"), None);

        // SEQUENCE { OCTET STRING "ab", INTEGER 300 }
        let der = hex_to_bytes("3008040261620202012c");
        let node = parse_der(&der).unwrap();
        let seq = node.as_seq().unwrap();
        assert_eq!(seq[0], Der::Octet(b"ab".to_vec()));
        assert_eq!(seq[1], Der::Int(300));
    }

    fn hex_to_bytes(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn pbes2_roundtrip_generated() {
        // Собираем запись PBES2 в том же виде, что NSS, и расшифровываем.
        let global_salt = b"global-salt-16b".to_vec();
        let entry_salt = b"entry-salt-32bytes-long!!".to_vec();
        let iterations = 1;
        let expected = b"password-check\x02\x02".to_vec();

        let mut h = Sha1::new();
        h.update(&global_salt);
        h.update(b"");
        let k = h.finalize();
        let key = pbkdf2_hmac_sha256(&k, &entry_salt, iterations, 32).unwrap();
        // IV в формате NSS: 16 байт = 0x04 0x0e || 14 байт
        let mut iv_full = vec![0x04u8, 0x0e];
        iv_full.extend_from_slice(&[0x11u8; 14]);
        let iv14 = vec![0x11u8; 14];
        // encrypt: буфер с запасом под PKCS7 (до 16 байт)
        let mut enc = expected.clone();
        enc.resize(expected.len() + 16, 0);
        use cbc::cipher::BlockEncryptMut;
        let r = Aes256CbcEnc::new(key[..].into(), iv_full.as_slice().into())
            .encrypt_padded_mut::<cbc::cipher::block_padding::Pkcs7>(&mut enc, expected.len());
        assert!(r.is_ok());

        // ASN.1: SEQUENCE { SEQ{OID pbes2, SEQ{SEQ{OID pbkdf2, SEQ{OCTET salt, INT iter, INT 32, SEQ{OID hmac}}}, SEQ{OID aes, OCTET iv14}}}, OCTET enc }
        let mut item = Vec::new();
        let mut kdf_params = Vec::new();
        push_tlv(&mut kdf_params, 0x04, &entry_salt);
        push_tlv(&mut kdf_params, 0x02, &1i64.to_be_bytes()[7..]); // INTEGER 1
        push_tlv(&mut kdf_params, 0x02, &[0x20]); // INTEGER 32
        let mut hmac_oid_seq = Vec::new();
        push_tlv(&mut hmac_oid_seq, 0x06, &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02, 0x09]);
        push_tlv(&mut kdf_params, 0x30, &hmac_oid_seq);
        let mut kdf = Vec::new();
        push_tlv(&mut kdf, 0x06, OID_PBKDF2);
        push_tlv(&mut kdf, 0x30, &kdf_params);
        let mut cipher_seq = Vec::new();
        push_tlv(&mut cipher_seq, 0x06, OID_AES256_CBC);
        push_tlv(&mut cipher_seq, 0x04, &iv14);
        let mut algo_params = Vec::new();
        push_tlv(&mut algo_params, 0x30, &kdf);
        push_tlv(&mut algo_params, 0x30, &cipher_seq);
        let mut algo = Vec::new();
        push_tlv(&mut algo, 0x06, OID_PBES2);
        push_tlv(&mut algo, 0x30, &algo_params);
        // item — ровно один DER-узел:
        // SEQUENCE { SEQUENCE { OID pbes2, параметры }, OCTET enc }
        let mut algo_seq = Vec::new();
        push_tlv(&mut algo_seq, 0x30, &algo);
        push_tlv(&mut algo_seq, 0x04, &enc);
        push_tlv(&mut item, 0x30, &algo_seq);

        let out = pbes2_decrypt(&item, b"", &global_salt).expect("decrypt");
        assert_eq!(pkcs7_unpad(&out).as_deref(), Some(b"password-check" as &[u8]));
    }

    fn push_tlv(out: &mut Vec<u8>, tag: u8, body: &[u8]) {
        out.push(tag);
        if body.len() < 0x80 {
            out.push(body.len() as u8);
        } else {
            out.push(0x82);
            out.push((body.len() >> 8) as u8);
            out.push((body.len() & 0xff) as u8);
        }
        out.extend_from_slice(body);
    }

    #[test]
    fn moz3des_roundtrip() {
        // Шифруем и расшифровываем обратно той же схемой.
        let global_salt = b"gsalt".as_slice();
        let mp = b"".as_slice();
        let entry_salt = b"esalt".as_slice();
        // k как в decrypt_moz_3des
        let mut h = Sha1::new();
        h.update(global_salt);
        h.update(mp);
        let hp = h.finalize();
        let mut pes = entry_salt.to_vec();
        pes.resize(20, 0);
        let mut h = Sha1::new();
        h.update(hp);
        h.update(entry_salt);
        let chp = h.finalize();
        let k1 = hmac_sha1(&chp, &[&pes, entry_salt].concat());
        let tk = hmac_sha1(&chp, &pes);
        let k2 = hmac_sha1(&chp, &[&tk, entry_salt].concat());
        let mut k = k1;
        k.extend_from_slice(&k2);
        let key: [u8; 24] = k[..24].try_into().unwrap();
        let iv: [u8; 8] = k[32..40].try_into().unwrap();

        let plain = b"password-check\x02\x02"; //16 байт → PKCS7 pad 8 → буфер 24
        let mut buf = plain.to_vec();
        buf.resize(plain.len() + 8, 0);
        use cbc::cipher::BlockEncryptMut;
        let enc = cbc::Encryptor::<des::TdesEde3>::new(key[..].into(), iv[..].into())
            .encrypt_padded_mut::<cbc::cipher::block_padding::Pkcs7>(&mut buf, plain.len())
            .unwrap()
            .to_vec();

        let out = decrypt_moz_3des(global_salt, mp, entry_salt, &enc);
        // decrypt_moz_3des уже снимает PKCS7-паддинг
        assert_eq!(out, plain);
    }
}
