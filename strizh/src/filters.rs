//! Обновление списков фильтров: только HTTP(S)-адреса, которые указал
//! пользователь; атомарная запись в SQLite; ошибка не блокирует просмотр.
//!
//! Транспорт — WinHTTP из `windows` (без сторонних HTTP-клиентов).
//! Список сохраняется в БД одной транзакцией; при любой ошибке старое
//! содержимое остаётся нетронутым, просмотр не прерывается.

use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::Networking::WinHttp::{
    URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::core::PCWSTR;

use crate::store::Store;

pub struct UpdateOutcome {
    pub url: String,
    pub ok: bool,
    pub message: String,
    pub bytes: usize,
}

/// Скачивает список и атомарно сохраняет в БД (id строки filter_lists).
pub fn update_list(store: &Store, id: i64, url: &str) -> UpdateOutcome {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return UpdateOutcome {
            url: url.to_string(),
            ok: false,
            message: "Адрес должен начинаться с https:// (или http://)".into(),
            bytes: 0,
        };
    }
    let insecure = url.starts_with("http://");
    match fetch(url) {
        Ok(body) => {
            let bytes = body.len();
            match store.upsert_filter_content(id, &body) {
                Ok(()) => UpdateOutcome {
                    url: url.to_string(),
                    ok: true,
                    message: if insecure {
                        format!("Обновлено (внимание: незащищённый HTTP), {bytes} Б")
                    } else {
                        format!("Обновлено, {bytes} Б")
                    },
                    bytes,
                },
                Err(e) => UpdateOutcome {
                    url: url.to_string(),
                    ok: false,
                    message: format!("Ошибка сохранения: {e}"),
                    bytes,
                },
            }
        }
        Err(e) => UpdateOutcome {
            url: url.to_string(),
            ok: false,
            message: e,
            bytes: 0,
        },
    }
}

fn fetch(url: &str) -> Result<String, String> {
    let (host, port, path, secure) = crack(url)?;
    let wide_url: Vec<u16> = url.encode_utf16().collect();
    unsafe {
        let session = WinHttpOpen(
            PCWSTR(wstr("Strizh/1.0").as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen: не удалось создать сессию".into());
        }
        let _ = WinHttpSetTimeouts(session, 10_000, 10_000, 15_000, 20_000);
        let connect = WinHttpConnect(session, PCWSTR(wstr(&host).as_ptr()), port, 0);
        if connect.is_null() {
            WinHttpCloseHandle(session).ok();
            return Err(format!("WinHttpConnect: не удалось подключиться к {host}"));
        }
        let flags = if secure { WINHTTP_FLAG_SECURE } else { Default::default() };
        let request = WinHttpOpenRequest(
            connect,
            PCWSTR(wstr("GET").as_ptr()),
            PCWSTR(wstr(&path).as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if request.is_null() {
            WinHttpCloseHandle(connect).ok();
            WinHttpCloseHandle(session).ok();
            return Err("WinHttpOpenRequest: не удалось создать запрос".into());
        }
        let result = (|| -> Result<String, String> {
            WinHttpSendRequest(request, None, None, 0, 0, 0)
                .map_err(|e| format!("WinHttpSendRequest: {e}"))?;
            WinHttpReceiveResponse(request, std::ptr::null_mut())
                .map_err(|e| format!("WinHttpReceiveResponse: {e}"))?;
            let mut status: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let mut index: u32 = 0;
            WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut _),
                &mut size,
                &mut index,
            )
            .map_err(|e| format!("WinHttpQueryHeaders: {e}"))?;
            if !(200..300).contains(&status) {
                return Err(format!("сервер ответил HTTP {status}"));
            }
            let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
            let mut chunk = [0u8; 16 * 1024];
            loop {
                let mut read: u32 = 0;
                WinHttpReadData(
                    request,
                    chunk.as_mut_ptr() as *mut _,
                    chunk.len() as u32,
                    &mut read,
                )
                .map_err(|e| format!("WinHttpReadData: {e}"))?;
                if read == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..read as usize]);
                if buf.len() > 16 * 1024 * 1024 {
                    return Err("список фильтров больше 16 МБ".into());
                }
            }
            String::from_utf8(buf).map_err(|_| "список не в кодировке UTF-8".to_string())
        })();
        WinHttpCloseHandle(request).ok();
        WinHttpCloseHandle(connect).ok();
        WinHttpCloseHandle(session).ok();
        result
    }
}

fn wstr(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn crack(url: &str) -> Result<(String, u16, String, bool), String> {
    let wide = wstr(url);
    unsafe {
        // Один вызов с готовыми буферами: WinHttpCrackUrl не сообщает
        // длины компонентов при нулевых буферах.
        let mut host_buf = vec![0u16; 2048];
        let mut path_buf = vec![0u16; 4096];
        let mut comp = URL_COMPONENTS {
            dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
            lpszHostName: windows::core::PWSTR(host_buf.as_mut_ptr()),
            dwHostNameLength: (host_buf.len() - 1) as u32,
            lpszUrlPath: windows::core::PWSTR(path_buf.as_mut_ptr()),
            dwUrlPathLength: (path_buf.len() - 1) as u32,
            ..Default::default()
        };
        WinHttpCrackUrl(&wide[..wide.len() - 1], 0, &mut comp)
            .map_err(|e| format!("WinHttpCrackUrl: {e}"))?;
        let host_len = comp.dwHostNameLength as usize;
        let path_len = comp.dwUrlPathLength as usize;
        if host_len == 0 || host_len >= host_buf.len() {
            return Err("не удалось разобрать URL".into());
        }
        let host = String::from_utf16_lossy(&host_buf[..host_len]);
        let path = if path_len > 0 && path_len < path_buf.len() {
            String::from_utf16_lossy(&path_buf[..path_len])
        } else {
            "/".into()
        };
        let secure = comp.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;
        let mut port = comp.nPort;
        if port == 0 {
            port = if secure { 443 } else { 80 };
        }
        Ok((host, port, path, secure))
    }
}

/// Обновляет все включённые списки последовательно в фоновом потоке.
/// Каждый список независим: ошибка одного не отменяет остальные.
pub fn update_all_enabled(store: Store, tx: mpsc::Sender<UpdateOutcome>) {
    let lists = match store.list_filter_lists() {
        Ok(l) => l,
        Err(_) => return,
    };
    for list in lists.iter().filter(|l| l.enabled) {
        // Небольшая пауза между запросами — вежливость к серверу.
        std::thread::sleep(Duration::from_millis(250));
        let outcome = update_list(&store, list.id, &list.url);
        if tx.send(outcome).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_http_scheme() {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert_filter_list("x", "ftp://example.com/list.txt", true, "")
            .unwrap();
        let list = store.list_filter_lists().unwrap()[0].clone();
        let out = update_list(&store, list.id, "ftp://example.com/list.txt");
        assert!(!out.ok);
        assert!(out.message.contains("http"));
    }

    #[test]
    fn crack_parses_https_url() {
        let (host, port, path, secure) = crack("https://example.com/ads/list.txt").unwrap();
        assert_eq!(host, "example.com");
        assert_eq!(port, 443);
        assert_eq!(path, "/ads/list.txt");
        assert!(secure);
    }

    #[test]
    fn crack_parses_http_url_with_port() {
        let (host, port, path, secure) = crack("http://example.com:8080/a.txt").unwrap();
        assert_eq!(host, "example.com");
        assert_eq!(port, 8080);
        assert_eq!(path, "/a.txt");
        assert!(!secure);
    }

    #[test]
    fn crack_rejects_garbage() {
        assert!(crack("not a url").is_err());
    }
}
