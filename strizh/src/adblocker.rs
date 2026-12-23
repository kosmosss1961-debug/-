//! Блокировщик рекламы на движке adblock-rust (Brave, MPL-2.0).
//!
//! Движок разбирает правила синтаксиса Adblock Plus / uBO. Списки фильтров
//! загружаются только по HTTPS из адресов, указанных пользователем, и
//! сохраняются в SQLite; обновление выполняется в фоновом потоке и никогда
//! не блокирует просмотр: при ошибке остаётся старое содержимое.

use std::sync::{Arc, Mutex, RwLock};

use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::Engine;

use crate::store::Store;

/// Решение по одному сетевому запросу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestDecision {
    Allow,
    Block,
}

#[derive(Debug, Default)]
pub struct EngineSnapshot {
    pub engine: Option<Engine>,
    pub list_count: usize,
    pub rules_hint: usize,
}

pub struct Adblocker {
    engine: RwLock<Arc<Engine>>,
    enabled: Mutex<bool>,
    exceptions: RwLock<Vec<String>>,
}

impl Adblocker {
    pub fn new() -> Self {
        Self {
            engine: RwLock::new(Arc::new(Engine::default())),
            enabled: Mutex::new(true),
            exceptions: RwLock::new(Vec::new()),
        }
    }

    /// Пересобирает движок из содержимого включённых списков из БД.
    pub fn rebuild_from_store(&self, store: &Store) -> Result<usize, String> {
        let lists = store.list_filter_lists().map_err(|e| e.to_string())?;
        let enabled_lists: Vec<_> = lists.iter().filter(|l| l.enabled).collect();
        let mut set = FilterSet::new(false);
        for list in &enabled_lists {
            if list.content.trim().is_empty() {
                continue;
            }
            set.add_filter_list(list.content.clone(), ParseOptions::default());
        }
        let engine = Engine::new_with_filter_set(set);
        let count = enabled_lists.len();
        *self.engine.write().unwrap() = Arc::new(engine);
        Ok(count)
    }

    pub fn set_enabled(&self, enabled: bool) {
        *self.enabled.lock().unwrap() = enabled;
    }

    pub fn is_enabled(&self) -> bool {
        *self.enabled.lock().unwrap()
    }

    pub fn set_exceptions(&self, exceptions: Vec<String>) {
        *self.exceptions.write().unwrap() = exceptions;
    }

    /// Проверяет один запрос. `source_url` — URL верхнего документа вкладки
    /// (WebView2 не сообщает инициатора в WebResourceRequested — ограничение).
    pub fn check(&self, url: &str, source_url: &str, request_type: &str) -> RequestDecision {
        if !self.is_enabled() {
            return RequestDecision::Allow;
        }
        if !url.starts_with("http://") && !url.starts_with("https://") && !url.starts_with("ws://") && !url.starts_with("wss://") {
            return RequestDecision::Allow;
        }
        let host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
            .unwrap_or_default();
        if host.is_empty() {
            return RequestDecision::Allow;
        }
        {
            let exceptions = self.exceptions.read().unwrap();
            if exceptions.iter().any(|e| {
                let e = e.to_ascii_lowercase();
                host == e || (host.ends_with(&format!(".{e}")) && e.contains('.'))
            }) {
                return RequestDecision::Allow;
            }
        }
        let request = match Request::new(url, source_url, request_type, "get") {
            Ok(r) => r,
            Err(_) => return RequestDecision::Allow,
        };
        let engine = self.engine.read().unwrap().clone();
        let result = engine.check_network_request(&request);
        if result.should_block() {
            RequestDecision::Block
        } else {
            RequestDecision::Allow
        }
    }

    pub fn snapshot_info(&self) -> (bool, usize) {
        let engine = self.engine.read().unwrap();
        (self.is_enabled(), engine as *const Engine as usize != 0 as usize)
    }
}

impl Default for Adblocker {
    fn default() -> Self {
        Self::new()
    }
}

/// Контекст ресурса WebView2 → тип запроса для adblock-rust.
///
/// Значения `COREWEBVIEW2_WEB_RESOURCE_CONTEXT` из WebView2 SDK 1.0.3800:
/// ALL=0, DOCUMENT=1, CSS=2, IMAGE=3, MEDIA=4, FONT=5, SCRIPT=6,
/// XML_HTTP_REQUEST=7, FETCH=8, TEXT_TRACK=9, EVENT_SOURCE=10,
/// WEBSOCKET=11, MANIFEST=12, SIGNED_EXCHANGE=13, PING=14,
/// CSP_VIOLATION_REPORT=15, OTHER=16.
pub fn request_type_from_context(context: u32) -> &'static str {
    match context {
        1 => "document",       // DOCUMENT
        2 => "stylesheet",     // CSS
        3 => "image",          // IMAGE
        4 => "media",          // MEDIA
        5 => "font",           // FONT
        6 => "script",         // SCRIPT
        7 => "xmlhttprequest", // XML_HTTP_REQUEST
        8 => "xmlhttprequest", // FETCH
        9 => "media",          // TEXT_TRACK (субтитры) — ближайший тип
        11 => "websocket",     // WEBSOCKET
        14 => "ping",          // PING
        15 => "csp_report",   // CSP_VIOLATION_REPORT
        // EVENT_SOURCE(10), MANIFEST(12), SIGNED_EXCHANGE(13), OTHER(16), ALL(0)
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocker_with(rules: &str) -> Adblocker {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert_filter_list("тест", "https://example.com/list.txt", true, rules)
            .unwrap();
        let b = Adblocker::new();
        b.rebuild_from_store(&store).unwrap();
        b
    }

    #[test]
    fn blocks_matching_request() {
        let b = blocker_with("||ads.example.com^\n");
        assert_eq!(
            b.check("https://ads.example.com/pixel.png", "https://site.com/", "image"),
            RequestDecision::Block
        );
    }

    #[test]
    fn allows_unrelated_request() {
        let b = blocker_with("||ads.example.com^\n");
        assert_eq!(
            b.check("https://cdn.site.com/app.js", "https://site.com/", "script"),
            RequestDecision::Allow
        );
    }

    #[test]
    fn exception_rule_allows() {
        let b = blocker_with("||ads.example.com^\n@@||ads.example.com/ok.png\n");
        assert_eq!(
            b.check("https://ads.example.com/ok.png", "https://site.com/", "image"),
            RequestDecision::Allow
        );
    }

    #[test]
    fn site_exception_bypasses_engine() {
        let b = blocker_with("||ads.example.com^\n");
        b.set_exceptions(vec!["ads.example.com".into()]);
        assert_eq!(
            b.check("https://ads.example.com/pixel.png", "https://site.com/", "image"),
            RequestDecision::Allow
        );
    }

    #[test]
    fn disabled_blocker_allows_everything() {
        let b = blocker_with("||ads.example.com^\n");
        b.set_enabled(false);
        assert_eq!(
            b.check("https://ads.example.com/pixel.png", "https://site.com/", "image"),
            RequestDecision::Allow
        );
    }

    #[test]
    fn context_mapping_is_stable() {
        assert_eq!(request_type_from_context(1), "document");
        assert_eq!(request_type_from_context(2), "stylesheet");
        assert_eq!(request_type_from_context(3), "image");
        assert_eq!(request_type_from_context(6), "script");
        assert_eq!(request_type_from_context(7), "xmlhttprequest");
        assert_eq!(request_type_from_context(11), "websocket");
        assert_eq!(request_type_from_context(0), "other");
    }
}
