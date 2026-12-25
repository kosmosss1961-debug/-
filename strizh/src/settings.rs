use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const SETTINGS_VERSION: u32 = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Light,
    Dark,
    #[default]
    System,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum DarkMode {
    Off,
    #[default]
    System,
    Always,
}

/// Режим интерфейса: простой (новички), обычный, продвинутый.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ComplexityMode {
    /// Обычный режим — всё включено по умолчанию.
    #[default]
    Normal,
    /// Простой: крупный интерфейс и упрощённая панель инструментов.
    Simple,
    /// Продвинутый: + кнопки DevTools и памяти на панели.
    Advanced,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolbarVisibility {
    pub back: bool,
    pub forward: bool,
    pub reload: bool,
    pub home: bool,
    pub new_tab: bool,
    pub close_tab: bool,
    pub bookmark: bool,
    pub find: bool,
    pub zoom: bool,
    pub downloads: bool,
    pub history: bool,
    pub bookmarks: bool,
    pub settings: bool,
}

impl Default for ToolbarVisibility {
    fn default() -> Self {
        Self {
            back: true,
            forward: true,
            reload: true,
            home: true,
            new_tab: true,
            close_tab: false,
            bookmark: true,
            find: false,
            zoom: false,
            downloads: true,
            history: false,
            bookmarks: false,
            settings: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Hotkeys {
    pub new_tab: String,
    pub close_tab: String,
    pub reload: String,
    pub address: String,
    pub find: String,
    pub zoom_in: String,
    pub zoom_out: String,
    pub zoom_reset: String,
    /// Смена поисковика (переключение Google/Яндекс/DuckDuckGo).
    pub cycle_engine: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            new_tab: "Ctrl+T".to_string(),
            close_tab: "Ctrl+W".to_string(),
            reload: "Ctrl+R".to_string(),
            address: "Ctrl+L".to_string(),
            find: "Ctrl+F".to_string(),
            zoom_in: "Ctrl+Plus".to_string(),
            zoom_out: "Ctrl+Minus".to_string(),
            zoom_reset: "Ctrl+0".to_string(),
            cycle_engine: "Ctrl+Shift+E".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub home_page: String,
    pub search_template: String,
    pub theme: ThemeMode,
    pub accent_color: String,
    pub dark_mode: DarkMode,
    pub adblock_enabled: bool,
    pub hardware_acceleration: bool,
    pub suspend_inactive_tabs: bool,
    pub unload_inactive_tabs: bool,
    pub unload_after_minutes: u32,
    pub toolbar: ToolbarVisibility,
    pub hotkeys: Hotkeys,
    pub download_folder: String,
    pub ask_before_download: bool,
    pub confirm_external_protocols: bool,
    pub site_dark_exceptions: Vec<String>,
    pub site_adblock_exceptions: Vec<String>,
    pub site_zoom: HashMap<String, f64>,
    /// Свой фон страницы («#rrggbb» или пусто — фон сайта/темы).
    pub page_bg: String,
    /// Пользовательский User-Agent (пусто — стандартный).
    pub user_agent: String,
    /// Разрешить DevTools (F12).
    pub devtools_enabled: bool,
    /// Загружать расширения Chromium из `%LOCALAPPDATA%\Strizh\Extensions`.
    pub load_extensions: bool,
    /// Крупный интерфейс (шрифт главного окна и диалогов; после перезапуска).
    pub ui_large: bool,
    /// Восстанавывать открытые вкладки при следующем запуске.
    pub restore_tabs: bool,
    /// Режим интерфейса (простой/обычный/продвинутый).
    pub complexity: ComplexityMode,
    /// Современный тёмный вид оболочки (панели, адресная строка, вкладки).
    pub modern_chrome: bool,
    /// Полоса закладок под строкой вкладок.
    pub bookmarks_bar: bool,
    /// Обои новой вкладки: "none" | "alpine" | "dune" | "ocean".
    pub ntp_wallpaper: String,
    /// Ярлыки (сетка закладок) на новой вкладке.
    pub ntp_shortcuts: bool,
    /// Компактная полоса вкладок.
    pub compact_tabs: bool,
    /// Боковая панель закладок слева.
    pub sidebar_left: bool,
    /// Строка состояния внизу окна (по умолчанию скрыта — как в Chrome).
    pub status_bar: bool,
    /// Ревизия оформления: по ней применяются миграции внешнего вида.
    pub ui_rev: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            home_page: "https://duckduckgo.com".to_string(),
            search_template: "https://duckduckgo.com/?q={q}".to_string(),
            theme: ThemeMode::Dark,
            accent_color: "#1a73e8".to_string(),
            dark_mode: DarkMode::System,
            adblock_enabled: true,
            hardware_acceleration: true,
            suspend_inactive_tabs: true,
            unload_inactive_tabs: false,
            unload_after_minutes: 30,
            toolbar: ToolbarVisibility::default(),
            hotkeys: Hotkeys::default(),
            download_folder: String::new(),
            ask_before_download: true,
            confirm_external_protocols: true,
            site_dark_exceptions: Vec::new(),
            site_adblock_exceptions: Vec::new(),
            site_zoom: HashMap::new(),
            page_bg: String::new(),
            user_agent: String::new(),
            devtools_enabled: true,
            load_extensions: true,
            ui_large: false,
            restore_tabs: false,
            complexity: ComplexityMode::Normal,
            modern_chrome: true,
            bookmarks_bar: true,
            ntp_wallpaper: "alpine".to_string(),
            ntp_shortcuts: true,
            compact_tabs: false,
            sidebar_left: false,
            status_bar: false,
            ui_rev: UI_REV,
        }
    }
}

impl Settings {
    pub fn migrated(mut self) -> Self {
        if self.version == 0 {
            self.version = SETTINGS_VERSION;
        }
        if self.version > SETTINGS_VERSION {
            self.version = SETTINGS_VERSION;
        }
        if self.search_template.trim().is_empty() {
            self.search_template = "https://duckduckgo.com/?q={q}".to_string();
        }
        if self.ui_rev < UI_REV {
            // Оболочка в стиле макета: светлые панели, полоса закладок,
            // стартовая страница — новая вкладка Стрижа.
            self.modern_chrome = true;
            self.bookmarks_bar = true;
            if self.home_page.trim().is_empty()
                || self.home_page.contains("duckduckgo.com")
                || self.home_page.contains("google.com")
            {
                self.home_page = NEWTAB_URL.to_string();
            }
            // Тёмная оболочка в духе Chrome и минимальная панель инструментов:
            // лишние кнопки давно живут в меню «⋮».
            self.theme = ThemeMode::Dark;
            let t = &mut self.toolbar;
            t.back = true;
            t.forward = true;
            t.reload = true;
            t.home = true;
            t.new_tab = true;
            t.close_tab = false;
            t.bookmark = true;
            t.downloads = true;
            t.find = false;
            t.zoom = false;
            t.history = false;
            t.bookmarks = false;
            t.settings = false;
            self.status_bar = false;
            self.ui_rev = UI_REV;
        }
        if self.home_page.trim().is_empty() {
            self.home_page = NEWTAB_URL.to_string();
        }
        if self.unload_after_minutes == 0 {
            self.unload_after_minutes = 30;
        }
        self
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        let settings: Settings = serde_json::from_str(text)?;
        Ok(settings.migrated())
    }
}

/// Текущая ревизия оформления (увеличивается при смене облика оболочки).
pub const UI_REV: u32 = 4;
/// Служебный адрес новой вкладки Стрижа.
pub const NEWTAB_URL: &str = "strizh://newtab";

/// Глобальный снимок настроек для обработчиков WebView2 (UI-поток).
/// Основной экземпляр живёт в `Browser`; здесь — копия для подтверждений
/// загрузок и чтения из диалогов.
pub fn global() -> &'static std::sync::RwLock<Settings> {
    static G: std::sync::OnceLock<std::sync::RwLock<Settings>> = std::sync::OnceLock::new();
    G.get_or_init(|| std::sync::RwLock::new(Settings::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_russian_and_safe() {
        let s = Settings::default();
        assert_eq!(s.version, SETTINGS_VERSION);
        assert!(s.adblock_enabled);
        assert!(s.hardware_acceleration);
        assert!(s.confirm_external_protocols);
    }

    #[test]
    fn json_roundtrip_preserves_settings() {
        let mut s = Settings { home_page: "https://example.com".to_string(), ..Settings::default() };
        s.site_zoom.insert("example.com".to_string(), 1.25);
        let json = s.to_json().unwrap();
        let back = Settings::from_json(&json).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn old_json_without_version_migrates() {
        let json = r#"{"home_page":"https://example.org","search_template":"https://duckduckgo.com/?q={q}"}"#;
        let s = Settings::from_json(json).unwrap();
        assert_eq!(s.version, SETTINGS_VERSION);
        assert_eq!(s.home_page, "https://example.org");
    }

    #[test]
    fn old_json_gets_new_field_defaults() {
        let json = r#"{"version":1}"#;
        let s = Settings::from_json(json).unwrap();
        assert_eq!(s.page_bg, "");
        assert_eq!(s.hotkeys.cycle_engine, "Ctrl+Shift+E");
        assert_eq!(s.user_agent, "");
        assert!(s.devtools_enabled);
        assert!(s.load_extensions);
        assert!(!s.ui_large);
        assert!(!s.restore_tabs);
        assert_eq!(s.complexity, ComplexityMode::Normal);
        // Новые поля переживают полный цикл сериализации.
        let round = Settings::from_json(&s.to_json().unwrap()).unwrap();
        assert_eq!(round, s);
    }

    #[test]
    fn empty_search_template_is_restored() {
        let s = Settings { search_template: " ".to_string(), ..Settings::default() };
        assert_eq!(s.migrated().search_template, "https://duckduckgo.com/?q={q}");
    }
}
