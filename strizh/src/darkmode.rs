//! Тёмный режим на основе официальной библиотеки Dark Reader.
//!
//! Библиотека встроена в бинарник из файла `assets/darkreader-4.9.135.js`
//! (MIT, версия зафиксирована) и не загружается из сети при каждом запуске.
//! Инжектируемый скрипт работает в контексте страницы и не получает доступа
//! к привилегированным функциям приложения: связь с хостом не реализована.

use crate::settings::{DarkMode, Settings};

pub const DARKREADER_JS: &str = include_str!("../assets/darkreader-4.9.135.js");
pub const DARKREADER_VERSION: &str = "4.9.135";

/// Возвращает `true`, если тёмный режим нужно применять для этого хоста.
pub fn should_apply(mode: &DarkMode, host: &str, exceptions: &[String]) -> bool {
    let host = host.to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    if exceptions.iter().any(|e| {
        let e = e.to_ascii_lowercase();
        host == e || (host.ends_with(&format!(".{e}")) && e.contains('.'))
    }) {
        return false;
    }
    !matches!(mode, DarkMode::Off)
}

/// Решение для конкретной вкладки/хоста, которое запекается в bootstrap-скрипт.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageDarkDecision {
    Off,
    Always,
    System,
}

pub fn decision_for(mode: &DarkMode, host: &str, exceptions: &[String]) -> PageDarkDecision {
    if !should_apply(mode, host, exceptions) {
        return PageDarkDecision::Off;
    }
    match mode {
        DarkMode::Always => PageDarkDecision::Always,
        _ => PageDarkDecision::System,
    }
}

/// Bootstrap, выполняемый на document_start: применяет решение для `location.host`.
/// Параметры запекаются в скрипт при добавлении через
/// `AddScriptToExecuteOnDocumentCreated`; при изменении настроек скрипт
/// перерегистрируется для последующих переходов.
pub fn bootstrap_script(mode: &DarkMode, exceptions: &[String], page_bg: &str) -> String {
    let exceptions_json = serde_json::to_string(exceptions).unwrap_or_else(|_| "[]".to_string());
    let mode_str = match mode {
        DarkMode::Off => "off",
        DarkMode::System => "system",
        DarkMode::Always => "always",
    };
    let page_bg_json = serde_json::to_string(page_bg).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        r#"(function() {{
  "use strict";
  var cfg = {{ mode: {mode}, exceptions: {exceptions}, page_bg: {page_bg} }};
  // Свой фон страницы (темы «Сепия/Ночь/Терминал» или ручной цвет).
  try {{
    var old = document.getElementById("strizh-page-bg");
    if (old) {{ old.remove(); }}
    if (cfg.page_bg) {{
      var st = document.createElement("style");
      st.id = "strizh-page-bg";
      st.textContent = "html,body{{background-color:" + cfg.page_bg +
        " !important;background-image:none !important;}}";
      (document.head || document.documentElement).appendChild(st);
    }}
  }} catch (e) {{}}
  if (!window.DarkReader) {{ return; }}
  try {{
    DarkReader.setFetchMethod(function(url, opts) {{ return window.fetch(url, opts); }});
  }} catch (e) {{}}
  var host = (location.hostname || "").toLowerCase();
  var excluded = cfg.exceptions.some(function(e) {{
    e = String(e).toLowerCase();
    return host === e || (host.length > e.length + 1 && host.slice(-(e.length + 1)) === "." + e);
  }});
  if (cfg.mode === "off" || excluded) {{ return; }}
  try {{
    if (cfg.mode === "always") {{
      DarkReader.enable();
    }} else {{
      DarkReader.auto();
    }}
  }} catch (e) {{}}
}})();"#,
        mode = serde_json::to_string(mode_str).unwrap(),
        exceptions = exceptions_json,
        page_bg = page_bg_json,
    )
}

/// Скрипт для `ExecuteScript` на активной вкладке при смене настроек.
pub fn apply_now_script(decision: PageDarkDecision) -> &'static str {
    match decision {
        PageDarkDecision::Off => "try { window.DarkReader && DarkReader.disable(); } catch (e) {}",
        PageDarkDecision::Always => "try { window.DarkReader && DarkReader.enable(); } catch (e) {}",
        PageDarkDecision::System => "try { window.DarkReader && DarkReader.auto(); } catch (e) {}",
    }
}

pub fn settings_decision(settings: &Settings, host: &str) -> PageDarkDecision {
    decision_for(&settings.dark_mode, host, &settings.site_dark_exceptions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_mode_never_applies() {
        assert_eq!(decision_for(&DarkMode::Off, "example.com", &[]), PageDarkDecision::Off);
    }

    #[test]
    fn always_mode_applies() {
        assert_eq!(decision_for(&DarkMode::Always, "example.com", &[]), PageDarkDecision::Always);
    }

    #[test]
    fn system_mode_maps_to_system() {
        assert_eq!(decision_for(&DarkMode::System, "example.com", &[]), PageDarkDecision::System);
    }

    #[test]
    fn exception_blocks_subdomain() {
        let ex = vec!["example.com".to_string()];
        assert_eq!(decision_for(&DarkMode::Always, "www.example.com", &ex), PageDarkDecision::Off);
        assert_eq!(decision_for(&DarkMode::Always, "example.com", &ex), PageDarkDecision::Off);
        assert_eq!(decision_for(&DarkMode::Always, "notexample.com", &ex), PageDarkDecision::Always);
    }

    #[test]
    fn bootstrap_contains_decision_and_no_network_bridge() {
        let s = bootstrap_script(&DarkMode::Always, &["a.com".into()], "");
        assert!(s.contains("DarkReader.enable()"));
        assert!(s.contains("a.com"));
        assert!(!s.contains("chrome.runtime"));
        assert!(s.contains("page_bg: \"\""));
    }

    #[test]
    fn bootstrap_injects_custom_page_background() {
        let s = bootstrap_script(&DarkMode::Off, &[], "#12121a");
        assert!(s.contains("strizh-page-bg"));
        assert!(s.contains("#12121a"));
        // Фон применяется даже при выключенном Dark Reader.
        assert!(s.find("strizh-page-bg").unwrap() < s.find("window.DarkReader").unwrap());
    }
}
