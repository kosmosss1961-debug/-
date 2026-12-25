//! Главное окно Стрижа и все диалоги.
//!
//! Архитектура: нативное окно Win32 (класс `StrizhMain`) со строкой
//! инструментов, адресной строкой (дочерний `EDIT` с подклассом), полосой
//! вкладок (`SysTabControl32`), строкой поиска, областью просмотра и
//! статус-баром. Сайт загружается только в область просмотра — элементы
//! управления принадлежат окну приложения и не доступны странице.
//!
//! Все обработчики WebView2 приходят в UI-поток и складываются в очередь
//! (`PostSink` + `WM_APP`), главный цикл сообщений разгребает её без
//! потоковых гонок. Диалоги — собственные окна с модальным циклом
//! (`EnableWindow(owner,false)` + вложенный `GetMessage`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontIndirectW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW,
    Ellipse, EndPaint, FillRect, GetStockObject, GetSysColorBrush, InvalidateRect, LineTo,
    MoveToEx, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow, RoundRect,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, COLOR_BTNFACE, DT_CENTER, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DEFAULT_GUI_FONT, FONT_CHARSET, FONT_QUALITY, HBRUSH, HGDIOBJ,
    HDC, LOGFONTW, NULL_BRUSH, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Controls::{
    EM_SETSEL, BST_CHECKED, DRAWITEMSTRUCT, NMHDR, ODS_DISABLED, ODS_SELECTED,
    ODT_BUTTON,
    TCIF_TEXT, TCITEMW, TCM_DELETEALLITEMS, TCM_GETCURSEL, TCM_GETITEMCOUNT, TCM_GETITEMRECT,
    TCM_GETITEMW, TCM_INSERTITEMW, TCM_SETCURSEL, TCN_SELCHANGE, WM_MOUSELEAVE,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::darkmode;
use crate::filters;
use crate::hotkeys;
use crate::mem;
use crate::passwords::{ImportSource, PasswordStore};
use crate::settings::{self, ComplexityMode, DarkMode, Settings, ThemeMode};
use crate::store::{self, Bookmark, DownloadEntry, FilterList, HistoryEntry, Store};
use crate::url_util::{self, NavigationTarget};
use crate::webview::{download_target, AppEventSink, Browser, TabEvent, TabId};

// ---------------------------------------------------------------------------
// Команды (WM_COMMAND, id < 200 — меню, ускорители и кнопки панели)
// ---------------------------------------------------------------------------
const CMD_BACK: u16 = 1;
const CMD_FORWARD: u16 = 2;
const CMD_RELOAD: u16 = 3;
const CMD_HOME: u16 = 4;
const CMD_NEW_TAB: u16 = 5;
const CMD_CLOSE_TAB: u16 = 6;
const CMD_FOCUS_ADDR: u16 = 7;
const CMD_FIND: u16 = 8;
const CMD_FIND_NEXT: u16 = 9;
const CMD_FIND_PREV: u16 = 10;
const CMD_FIND_CLOSE: u16 = 11;
const CMD_ZOOM_IN: u16 = 12;
const CMD_ZOOM_OUT: u16 = 13;
const CMD_ZOOM_RESET: u16 = 14;
const CMD_BOOKMARKS: u16 = 15;
const CMD_HISTORY: u16 = 16;
const CMD_DOWNLOADS: u16 = 17;
const CMD_SETTINGS: u16 = 18;
const CMD_ABOUT: u16 = 19;
const CMD_EXIT: u16 = 20;
const CMD_ADD_BOOKMARK: u16 = 21;
const CMD_NEXT_TAB: u16 = 22;
const CMD_PREV_TAB: u16 = 23;
const CMD_MEMORY: u16 = 24;
const CMD_TOGGLE_DARK: u16 = 25;
const CMD_TOGGLE_ADBLOCK: u16 = 26;
const CMD_CYCLE_ENGINE: u16 = 27; // смена поисковика (Ctrl+Shift+E)
const CMD_DEVTOOLS: u16 = 29; // DevTools активной вкладки (F12)
const CMD_COOKIES: u16 = 30; // менеджер куков
const CMD_EXTFOLDER: u16 = 31; // папка расширений в Проводнике
const CMD_PASSWORDS: u16 = 32; // менеджер паролей
const CMD_TAB_1: u16 = 33; // Ctrl+1…Ctrl+8 — прямой переход к вкладке (33..=40)
const CMD_TAB_8: u16 = 40;
const CMD_NEW_WINDOW: u16 = 41; // новое окно (Ctrl+N)
const CMD_INCOGNITO: u16 = 42; // новое окно в режиме инкогнито (Ctrl+Shift+N)
const CMD_MODE_SIMPLE: u16 = 43; // простой режим интерфейса
const CMD_MODE_NORMAL: u16 = 44; // обычный режим интерфейса
const CMD_MODE_ADVANCED: u16 = 45; // продвинутый режим интерфейса
const CMD_FULLSCREEN: u16 = 46; // полноэкранный режим (F11)
const CMD_MODERN_CHROME: u16 = 47; // современный тёмный вид оболочки
const CMD_BOOKMARK_BAR: u16 = 48; // полоса закладок под вкладками
const CMD_COMPACT_TABS: u16 = 49; // компактная полоса вкладок
const CMD_NTP_SHORTCUTS: u16 = 50; // ярлыки на новой вкладке
const CMD_SIDEBAR: u16 = 51; // боковая панель закладок слева
const CMD_MENU: u16 = 52; // меню «⋮» на панели инструментов
const CMD_THEME_LIGHT: u16 = 53; // светлая оболочка
const CMD_THEME_DARK: u16 = 54; // тёмная оболочка
const CMD_AVATAR: u16 = 55; // круглый «аватар» профиля на панели
const CMD_PANEL: u16 = 56; // панель оформления справа («Настроить Стриж»)
const CMD_PANEL_CLOSE: u16 = 57; // закрыть панель оформления
const CMD_STATUS_BAR: u16 = 58; // строка состояния внизу окна
const CMD_WP_BASE: u16 = 70; // обои новой вкладки (70..=73)
const CMD_SWATCH_BASE: u16 = 75; // цветовые схемы (75..=79)
const CMD_WP_LAST: u16 = CMD_WP_BASE + 3; // последние обои
const CMD_SWATCH_LAST: u16 = CMD_SWATCH_BASE + 4; // последняя схема
const CMD_SB_OPEN: u16 = 800; // панель: открыть выделенную закладку
const CMD_SB_DELETE: u16 = 801; // панель: удалить выделенную закладку
const CMD_BM_OPEN: u16 = 600; // полоса закладок: открыть (600+i)
const CMD_BM_DELETE: u16 = 700; // полоса закладок: удалить (700+i)

// --- палитра оболочки -------------------------------------------------------
/// Цвета оболочки (COLORREF = 0x00BBGGRR). Набор меняется вместе с темой:
/// светлая повторяет макет Lumen, тёмная — ночной вариант того же макета.
#[derive(Clone, Copy)]
struct Palette {
    /// Полоса вкладок и общий фон окна.
    chrome: COLORREF,
    /// Панель инструментов и полоса закладок.
    toolbar: COLORREF,
    /// Фон адресной строки.
    omnibox: COLORREF,
    border: COLORREF,
    text: COLORREF,
    text_dim: COLORREF,
    /// Карточка активной вкладки.
    tab_active: COLORREF,
    hover: COLORREF,
    press: COLORREF,
}

/// Светлая палитра макета Lumen (по умолчанию).
const PAL_LIGHT: Palette = Palette {
    chrome: COLORREF(0x00ED_EAE8),     // #E8EAED — полоса вкладок
    toolbar: COLORREF(0x00FF_FFFF),    // #FFFFFF — панель инструментов
    omnibox: COLORREF(0x00F4_F3F1),    // #F1F3F4 — адресная строка
    border: COLORREF(0x00E0_DCDA),     // #DADCE0
    text: COLORREF(0x0024_2120),       // #202124
    text_dim: COLORREF(0x0068_635F),   // #5F6368
    tab_active: COLORREF(0x00FF_FFFF), // #FFFFFF — активная вкладка
    hover: COLORREF(0x00F4_F3F1),      // #F1F3F4
    press: COLORREF(0x00E0_DCDA),      // #DADCE0
};

/// Тёмная палитра в духе Chrome (по умолчанию).
const PAL_DARK: Palette = Palette {
    chrome: COLORREF(0x0021_1F1E),     // #1E1F21 — полоса вкладок
    toolbar: COLORREF(0x003A_3635),    // #35363A — панель инструментов
    omnibox: COLORREF(0x0024_2120),    // #202124 — адресная строка
    border: COLORREF(0x0043_403C),     // #3C4043
    text: COLORREF(0x00ED_EAE8),       // #E8EAED
    text_dim: COLORREF(0x00A6_A09A),   // #9AA0A6
    tab_active: COLORREF(0x003A_3635), // #35363A — активная вкладка
    hover: COLORREF(0x003C_403C),      // #3C4043
    press: COLORREF(0x004A_4D4A),      // #4A4D51
};

/// Текущая палитра: её читают обработчики отрисовки.
static PALETTE: Mutex<Palette> = Mutex::new(PAL_LIGHT);

fn pal() -> Palette {
    *PALETTE.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_pal(p: Palette) {
    *PALETTE.lock().unwrap_or_else(|e| e.into_inner()) = p;
}
const CMD_ZOOM_LABEL: u16 = 199; // надпись масштаба (никогда не диспетчеризуется)

// Идентификаторы элементов главного окна (>= 200)
const IDC_ADDR: u16 = 200;
const IDC_FIND_EDIT: u16 = 201;
const IDC_TABS: u16 = 210;
const IDC_STATUS: u16 = 211;
const IDC_VIEWPORT: u16 = 212;
const IDC_SIDEBAR: u16 = 213; // список закладок в боковой панели
const IDC_SUGGEST: u16 = 214; // выпадающие подсказки адресной строки
const IDC_PANEL: u16 = 215; // фон панели оформления
const IDC_PANEL_TITLE: u16 = 216; // заголовок панели
const IDC_PANEL_LBL_A: u16 = 217; // подпись «Цветовая схема»
const IDC_PANEL_LBL_B: u16 = 218; // подпись «Обои новой вкладки»
const IDC_PANEL_LBL_C: u16 = 219; // подпись «Интерфейс»

/// Версия продукта — печатается в заголовке окна (чтобы отличать сборки).
const VERSION: &str = env!("CARGO_PKG_VERSION");

// Сообщения
const WM_EVENTS: u32 = WM_APP; // очередь событий WebView2
const WM_FILTERS_UPDATED: u32 = WM_APP + 1; // фоновое обновление списков завершено
const WM_FILL_PASSWORD: u32 = WM_APP + 2; // «Заполнить на странице» из диалога паролей
/// Очередь заливки пароля в активную вкладку (из модального диалога).
static PENDING_FILL: Mutex<Option<(String, String)>> = Mutex::new(None);
/// Режим инкогнито текущего процесса: временный профиль, без истории.
pub static INCOGNITO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Сообщения, которых нет в текущих привязках windows-rs.
const EM_SETCUEBANNER_MSG: u32 = 0x1501; // подсказка в пустом поле ввода
const TCM_SETPADDING_MSG: u32 = 0x1300 + 39; // внутренние отступы вкладок

/// Текст-подсказка (cue banner) адресной строки; живёт всю программу.
static CUE_ADDR: OnceLock<Vec<u16>> = OnceLock::new();
/// Индекс вкладки под курсором (-1 — нет): подсветка при наведении.
static TAB_HOT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
/// Индекс вкладки, над «✕» которой курсор.
static TAB_CLOSE_HOT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

const TIMER_UNLOAD: usize = 1;
const TIMER_SPINNER: usize = 2; // анимация индикатора загрузки (140 мс)
const SPINNER_FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
/// Пороги сторожа памяти: выше — спим фон, ниже — возвращаем обычный target.
const MEM_WATCH_SUSPEND: u32 = 85;
const MEM_WATCH_NORMAL: u32 = 70;

// Идентификаторы элементов диалога «Настройки»
const ID_SET_HOME: u16 = 402;
const ID_SET_SEARCH: u16 = 404;
const ID_SET_ENGINE: u16 = 405;

/// Пресеты поисковых систем (индексы совпадают с комбобоксом в настройках).
const SEARCH_PRESETS: [&str; 3] = [
    "https://www.google.com/search?q={q}",
    "https://yandex.ru/search/?text={q}",
    "https://duckduckgo.com/?q={q}",
];
const SEARCH_ENGINE_NAMES: [&str; 4] = ["Google", "Яндекс", "DuckDuckGo", "Свой шаблон"];

/// Минималистичные темы: имя + режим окна + акцент + фон страницы.
struct ThemePreset {
    name: &'static str,
    theme: ThemeMode,
    accent: &'static str,
    page_bg: &'static str,
}
const THEME_PRESETS: [ThemePreset; 7] = [
    ThemePreset { name: "Системная", theme: ThemeMode::System, accent: "#2f6fed", page_bg: "" },
    ThemePreset { name: "Светлая", theme: ThemeMode::Light, accent: "#2f6fed", page_bg: "" },
    ThemePreset { name: "Тёмная", theme: ThemeMode::Dark, accent: "#2f6fed", page_bg: "" },
    ThemePreset { name: "Сепия", theme: ThemeMode::Light, accent: "#8a6d3b", page_bg: "#f4ead6" },
    ThemePreset { name: "Ночь", theme: ThemeMode::Dark, accent: "#7c5cff", page_bg: "#12121a" },
    ThemePreset { name: "Терминал", theme: ThemeMode::Dark, accent: "#22c55e", page_bg: "#0b120e" },
    ThemePreset { name: "Современная", theme: ThemeMode::Dark, accent: "#3ecf8e", page_bg: "#0f1613" },
];
const ID_SET_THEME: u16 = 406;
const ID_SET_DARKPAGE: u16 = 408;
const ID_SET_ACCENT: u16 = 410;
const ID_SET_ADBLOCK: u16 = 412;
const ID_SET_GPU: u16 = 414;
const ID_SET_SUSPEND: u16 = 416;
const ID_SET_UNLOAD: u16 = 418;
const ID_SET_MINUTES: u16 = 419;
const ID_SET_ASKDL: u16 = 420;
const ID_SET_EXT: u16 = 422;
const ID_SET_FOLDER: u16 = 424;
const ID_SET_UI_LARGE: u16 = 426; // крупный интерфейс
const ID_SET_WALLPAPER: u16 = 411; // обои новой вкладки
const ID_SET_RESTORE: u16 = 428; // восстанавливать вкладки при запуске
const ID_SET_COMPLEXITY: u16 = 429; // combo «Режим интерфейса»
// v1.2: User-Agent, DevTools, куков, расширения (свободные нечётные 407..415).
const ID_SET_UA: u16 = 407;
const ID_SET_DEVTOOLS: u16 = 409;
const ID_SET_EXTON: u16 = 413;
const ID_SET_EXPOPEN: u16 = 415;
const ID_SET_TB_BASE: u16 = 430; // 13 чеков: 430..442
const ID_SET_HK_BASE: u16 = 444; // 8 пар: (444+2i метка, 445+2i поле)
// Списки фильтров сдвинуты: 460..461 заняты 9-й строкой горячих клавиш.
const ID_SET_FL_URL: u16 = 480;
const ID_SET_FL_LIST: u16 = 481;
const ID_SET_FL_ADD: u16 = 482;
const ID_SET_FL_TOGGLE: u16 = 483;
const ID_SET_FL_UPDATE: u16 = 484;
const ID_SET_FL_DEL: u16 = 485;
const ID_SET_FL_UPDALL: u16 = 487;
const ID_SET_OK: u16 = 470;
const ID_SET_RESET: u16 = 471;
const ID_SET_EXPORT: u16 = 472;
const ID_SET_IMPORT: u16 = 473;
const ID_SET_CANCEL: u16 = 474;

// Диалоги списков
const ID_BM_LIST: u16 = 501;
const ID_BM_OPEN: u16 = 502;
const ID_BM_DEL: u16 = 503;
const ID_BM_CLOSE: u16 = 504;
const ID_HI_LIST: u16 = 511;
const ID_HI_OPEN: u16 = 512;
const ID_HI_CLEAR: u16 = 513;
const ID_HI_CLOSE: u16 = 514;
const ID_DL_LIST: u16 = 521;
const ID_DL_OPEN: u16 = 522;
const ID_DL_SHOW: u16 = 523;
const ID_DL_CLOSE: u16 = 524;
const ID_CK_LIST: u16 = 531;
const ID_CK_DEL: u16 = 532;
const ID_CK_DELALL: u16 = 533;
const ID_CK_CLOSE: u16 = 534;
const ID_PM_LIST: u16 = 541;
const ID_PM_IMPCH: u16 = 542;
const ID_PM_IMPYA: u16 = 543;
const ID_PM_IMPFX: u16 = 544;
const ID_PM_COPY: u16 = 545;
const ID_PM_FILL: u16 = 546;
const ID_PM_DEL: u16 = 547;
const ID_PM_CLOSE: u16 = 548;

/// Обои новой вкладки (id, имя) — как в макете Lumen.
const NTP_WALLPAPERS: [(&str, &str); 4] = [
    ("none", "Чистый фон"),
    ("alpine", "Альпийские сумерки"),
    ("dune", "Светлые дюны"),
    ("ocean", "Тихий горизонт"),
];

/// Ярлыки по умолчанию (пока закладок мало).
const NTP_DEFAULT_SHORTCUTS: [(&str, &str); 4] = [
    ("MDN Web Docs", "https://developer.mozilla.org/ru/docs/Web/API"),
    ("GitHub", "https://github.com"),
    ("Википедия", "https://ru.wikipedia.org/wiki/Веб-браузер"),
    ("Hacker News", "https://news.ycombinator.com"),
];

/// Цветовые схемы как в макете: Океан, Графит, Шалфей, Охра, Индиго.
const ACCENT_PALETTE: [&str; 5] = [
    "#1a73e8",
    "#475569",
    "#1e7e5a",
    "#b45309",
    "#5b4ec4",
];

static MAIN_HWND: OnceLock<isize> = OnceLock::new();

fn main_hwnd() -> Option<HWND> {
    MAIN_HWND.get().map(|&v| HWND(v as *mut c_void))
}

// ---------------------------------------------------------------------------
// Мелкие помощники Win32
// ---------------------------------------------------------------------------

fn null_hwnd() -> HWND {
    HWND(std::ptr::null_mut())
}

/// Шрифт интерфейса: системный, либо увеличенный при включённом
/// «Крупном интерфейсе» (настройка применяется после перезапуска).
fn ui_font() -> HGDIOBJ {
    // HGDIOBJ не Send/Sync — дескриптор храним как isize. Кешируется только
    // созданный нами шрифт: системный (DEFAULT_GUI_FONT) возвращается по
    // требованию, поэтому переключение «крупного интерфейса» работает
    // без перезапуска для новых окон и диалогов.
    static CUSTOM: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    let large = settings::global().read().map(|s| s.ui_large).unwrap_or(false);
    if !large {
        return unsafe { GetStockObject(DEFAULT_GUI_FONT) };
    }
    let cached = CUSTOM.load(std::sync::atomic::Ordering::Relaxed);
    if cached != 0 {
        return HGDIOBJ(cached as *mut std::ffi::c_void);
    }
    let ptr = unsafe {
        let mut lf = LOGFONTW {
            lfHeight: -14, // ~10.5 pt вместо системных -11 (~8.25 pt)
            lfWeight: 400, // FW_NORMAL
            lfCharSet: FONT_CHARSET(1), // DEFAULT_CHARSET
            lfQuality: FONT_QUALITY(4), // CLEARTYPE_QUALITY
            ..Default::default()
        };
        let face: Vec<u16> = "Segoe UI".encode_utf16().chain(std::iter::once(0)).collect();
        let n = face.len().min(lf.lfFaceName.len());
        lf.lfFaceName[..n].copy_from_slice(&face[..n]);
        let f = CreateFontIndirectW(&lf);
        if f.0.is_null() {
            0
        } else {
            f.0 as isize
        }
    };
    if ptr == 0 {
        return unsafe { GetStockObject(DEFAULT_GUI_FONT) };
    }
    CUSTOM.store(ptr, std::sync::atomic::Ordering::Relaxed);
    HGDIOBJ(ptr as *mut std::ffi::c_void)
}

fn set_font(h: HWND) {
    if h.0.is_null() {
        return;
    }
    unsafe {
        let f = ui_font();
        let _ = SendMessageW(
            h,
            WM_SETFONT,
            Some(WPARAM(f.0 as usize)),
            Some(LPARAM(1)),
        );
    }
}

/// Создаёт дочерний элемент управления и задаёт ему системный шрифт.
#[allow(clippy::too_many_arguments)]
fn ctrl(
    parent: HWND,
    class: PCWSTR,
    id: u16,
    text: &str,
    style: WINDOW_STYLE,
    ex: WINDOW_EX_STYLE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    visible: bool,
) -> HWND {
    let t = HSTRING::from(text);
    let mut st = style | WS_CHILD;
    if visible {
        st |= WS_VISIBLE;
    }
    let hmenu = if id == 0 {
        None
    } else {
        Some(HMENU(id as usize as *mut c_void))
    };
    unsafe {
        let hwnd = CreateWindowExW(
            ex,
            class,
            &t,
            st,
            x,
            y,
            w,
            h,
            Some(parent),
            hmenu,
            None,
            None,
        )
        .unwrap_or_else(|_| null_hwnd());
        set_font(hwnd);
        hwnd
    }
}

fn move_to(h: HWND, x: i32, y: i32, w: i32, h2: i32) {
    if h.0.is_null() {
        return;
    }
    unsafe {
        let _ = SetWindowPos(h, None, x, y, w, h2, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn get_text(h: HWND) -> String {
    if h.0.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 4096];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    if n <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

fn set_text(h: HWND, s: &str) {
    if h.0.is_null() {
        return;
    }
    unsafe {
        let _ = SetWindowTextW(h, &HSTRING::from(s));
    }
}

fn get_check(h: HWND) -> bool {
    unsafe { SendMessageW(h, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize }
}

fn set_check(h: HWND, on: bool) {
    unsafe {
        SendMessageW(
            h,
            BM_SETCHECK,
            Some(WPARAM(if on { BST_CHECKED.0 as usize } else { 0 })),
            None,
        );
    }
}

fn combo_add(cb: HWND, text: &str) {
    let t = HSTRING::from(text);
    unsafe {
        SendMessageW(cb, CB_ADDSTRING, None, Some(LPARAM(t.as_ptr() as isize)));
    }
}

fn combo_select(cb: HWND, idx: usize) {
    unsafe {
        SendMessageW(cb, CB_SETCURSEL, Some(WPARAM(idx)), Some(LPARAM(0)));
    }
}

fn combo_sel(cb: HWND) -> Option<usize> {
    let r = unsafe { SendMessageW(cb, CB_GETCURSEL, None, None) }.0;
    if r < 0 {
        None
    } else {
        Some(r as usize)
    }
}

fn combo_text(cb: HWND, idx: usize) -> String {
    let mut buf = [0u16; 256];
    let r = unsafe {
        SendMessageW(
            cb,
            CB_GETLBTEXT,
            Some(WPARAM(idx)),
            Some(LPARAM(buf.as_mut_ptr() as isize)),
        )
    }
    .0;
    if r < 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..r as usize])
    }
}

fn lb_add(lb: HWND, text: &str) {
    let t = HSTRING::from(text);
    unsafe {
        SendMessageW(lb, LB_ADDSTRING, None, Some(LPARAM(t.as_ptr() as isize)));
    }
}

fn lb_reset(lb: HWND) {
    unsafe {
        SendMessageW(lb, LB_RESETCONTENT, None, None);
    }
}

fn lb_sel(lb: HWND) -> Option<usize> {
    let r = unsafe { SendMessageW(lb, LB_GETCURSEL, None, None) }.0;
    if r < 0 {
        None
    } else {
        Some(r as usize)
    }
}

fn msgbox(owner: HWND, text: &str) {
    unsafe {
        let _ = MessageBoxW(
            Some(owner),
            &HSTRING::from(text),
            w!("Стриж"),
            MB_OK | MB_ICONWARNING,
        );
    }
}

/// Запуск второй копии Стрижа (новое окно / инкогнито).
fn spawn_self(args: &[&str]) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).args(args).spawn();
    }
}

fn arrow_cursor() -> HCURSOR {
    unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or(HCURSOR(std::ptr::null_mut())) }
}

fn register_class(name: PCWSTR, proc: WNDPROC) {
    unsafe {
        let hinst = GetModuleHandleW(None::<&PCWSTR>)
            .map(|m| HINSTANCE(m.0))
            .unwrap_or(HINSTANCE(std::ptr::null_mut()));
        let wc = WNDCLASSW {
            lpfnWndProc: proc,
            lpszClassName: name,
            hInstance: hinst,
            hCursor: arrow_cursor(),
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
}

fn client_rect(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    r
}

fn center_on(owner: HWND, dlg: HWND) {
    unsafe {
        let mut ro = RECT::default();
        let mut rd = RECT::default();
        let _ = GetWindowRect(owner, &mut ro);
        let _ = GetWindowRect(dlg, &mut rd);
        let w = rd.right - rd.left;
        let h = rd.bottom - rd.top;
        let x = ro.left + (ro.right - ro.left - w) / 2;
        let y = ro.top + (ro.bottom - ro.top - h) / 2;
        let _ = SetWindowPos(dlg, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Модальный цикл: блокирует владельца и крутит GetMessage до закрытия окна.
fn run_modal(owner: HWND, dlg: HWND) {
    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = SetFocus(Some(dlg));
        let mut msg = MSG::default();
        while IsWindow(Some(dlg)).as_bool() {
            let r = GetMessageW(&mut msg, None, 0, 0).0;
            if r == 0 {
                PostQuitMessage(msg.wParam.0 as i32);
                break;
            }
            if r < 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
        let _ = EnableWindow(owner, true);
        let _ = SetFocus(Some(owner));
    }
}

fn create_dialog(
    owner: HWND,
    class: PCWSTR,
    title: PCWSTR,
    width: i32,
    height: i32,
    param: *mut c_void,
) -> Option<HWND> {
    unsafe {
        // Диалог не должен быть выше рабочего экрана (ноутбуки 768px).
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let h = height.min(screen_h.saturating_sub(80)).max(480);
        let hwnd = CreateWindowExW(
            Default::default(),
            class,
            title,
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            h,
            Some(owner),
            None,
            None,
            Some(param as *const c_void),
        )
        .ok()?;
        center_on(owner, hwnd);
        // Показываем диалог: без этого окно оставалось скрытым, владелец
        // был заблокирован (EnableWindow(false)) — приложение «не отвечало».
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        Some(hwnd)
    }
}

/// Диалог выбора файла: `save` — «Сохранить», иначе «Открыть».
fn pick_file(owner: HWND, save: bool, title: &str, filter: &str, initial: &str) -> Option<PathBuf> {
    let mut buf = vec![0u16; 4096];
    let init: Vec<u16> = initial.encode_utf16().chain(std::iter::once(0)).collect();
    let n = init.len().min(buf.len() - 1);
    buf[..n].copy_from_slice(&init[..n]);
    let filter_w: Vec<u16> = filter.encode_utf16().collect();
    let title_w = HSTRING::from(title);
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter_w.as_ptr()),
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: if save {
            OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR
        } else {
            OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR
        },
        ..Default::default()
    };
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if !ok.as_bool() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..len]);
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

fn default_downloads() -> PathBuf {
    std::env::var("USERPROFILE")
        .map(|h| PathBuf::from(h).join("Downloads"))
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// Простой base64 для встраивания обоев в HTML новой вкладки.
fn b64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for ch in data.chunks(3) {
        let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if ch.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if ch.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Раскодирование %XX в query-строке strizh://search?q=…
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Кодирование строки в percent-encoding для поискового шаблона.
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn parse_accent(hex: &str) -> COLORREF {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let Ok(v) = u32::from_str_radix(h, 16) {
            let r = (v >> 16) & 0xFF;
            let g = (v >> 8) & 0xFF;
            let b = v & 0xFF;
            return COLORREF(r | (g << 8) | (b << 16));
        }
    }
    COLORREF(0x00ED_6F2F) // #2f6fed
}

fn list_has_host(list: &[String], host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    list.iter().any(|e| {
        let e = e.to_ascii_lowercase();
        host == e || (host.ends_with(&format!(".{e}")) && e.contains('.'))
    })
}

fn set_dark_title(hwnd: HWND, dark: bool) {
    let v: i32 = if dark { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &v as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

fn system_dark_mode() -> bool {
    let mut value: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    err.0 == 0 && value == 0
}

fn apply_dark_to_dialog(dlg: HWND) {
    let dark = match settings::global()
        .read()
        .map(|s| s.theme.clone())
        .unwrap_or_else(|e| e.into_inner().theme.clone())
    {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => system_dark_mode(),
    };
    set_dark_title(dlg, dark);
}

// ---------------------------------------------------------------------------
// Канал событий WebView2 → главный цикл
// ---------------------------------------------------------------------------

struct PostSink {
    hwnd: HWND,
    queue: Rc<RefCell<Vec<TabEvent>>>,
}

impl AppEventSink for PostSink {
    fn emit(&self, event: TabEvent) {
        self.queue.borrow_mut().push(event);
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_EVENTS, WPARAM(0), LPARAM(0));
        }
    }
}

// ---------------------------------------------------------------------------
// Главное приложение
// ---------------------------------------------------------------------------

struct App {
    hwnd: HWND,
    viewport: HWND,
    addr: HWND,
    tabs: HWND,
    status: HWND,
    zoom_label: HWND,
    find_edit: HWND,
    find_controls: Vec<HWND>,
    toolbar_left: Vec<(u16, HWND)>,
    toolbar_right: Vec<(u16, HWND)>,
    tab_row_btns: Vec<(u16, HWND)>,
    browser: Browser,
    store: Rc<RefCell<Store>>,
    settings: Settings,
    accel: Option<HACCEL>,
    events: Rc<RefCell<Vec<TabEvent>>>,
    zoom: HashMap<TabId, f64>,
    last_active: HashMap<TabId, Instant>,
    last_history: HashMap<TabId, String>,
    // Полноэкранный режим (F11): сохранённые стиль/геометрия/меню.
    fullscreen: bool,
    saved_style: isize,
    saved_ex: isize,
    saved_rect: RECT,
    saved_menu: Option<HMENU>,
    find_visible: bool,
    status_hint: Option<String>,
    accent: COLORREF,
    accent_brush: HBRUSH,
    data_path: PathBuf,
    /// Кадр анимации загрузки в статус-баре.
    spinner_frame: usize,
    /// Зашифрованный контейнер паролей (общий с диалогом «Пароли…»).
    passwords: Rc<RefCell<PasswordStore>>,
    /// Кисти оболочки (перекрашиваются вместе с темой).
    chrome_brush: HBRUSH,
    toolbar_brush: HBRUSH,
    omnibox_brush: HBRUSH,
    tab_brush: HBRUSH,
    /// Прямоугольники панели инструментов и полосы закладок (рисует WM_PAINT).
    toolbar_rect: RECT,
    bm_rect: RECT,
    /// Прямоугольник «пилюли» адресной строки (рисует главное окно в WM_PAINT).
    addr_pill: RECT,
    /// Фокус в адресной строке (акцентная рамка пилюли).
    addr_focused: bool,
    /// Кнопки полосы закладок: (команда, url, hwnd, ширина).
    bookmark_btns: Vec<(u16, String, HWND, i32)>,
    /// Боковая панель закладок (слева) и выпадающие подсказки адреса.
    sidebar: HWND,
    suggest: HWND,
    /// URL-ы текущих подсказок (индекс = строка в suggest).
    suggest_items: Vec<String>,
    /// Панель оформления справа: фон, элементы и их состав.
    panel: HWND,
    panel_visible: bool,
    panel_title: HWND,
    panel_labels: [HWND; 3],
    panel_close: HWND,
    panel_wallpapers: Vec<(u16, HWND)>,
    panel_swatches: Vec<(u16, HWND)>,
    panel_checks: Vec<(u16, HWND)>,
    /// Все элементы панели — для показа/скрытия и цвета фона.
    panel_ctrls: Vec<HWND>,
}

unsafe fn app_mut(hwnd: HWND) -> Option<&'static mut App> {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if p == 0 {
        None
    } else {
        Some(&mut *(p as *mut App))
    }
}

fn build_accel(s: &Settings) -> Option<HACCEL> {
    let h = &s.hotkeys;
    let specs: Vec<(u16, &str)> = vec![
        (CMD_NEW_TAB, h.new_tab.as_str()),
        (CMD_CLOSE_TAB, h.close_tab.as_str()),
        (CMD_RELOAD, h.reload.as_str()),
        (CMD_FOCUS_ADDR, h.address.as_str()),
        (CMD_FIND, h.find.as_str()),
        (CMD_ZOOM_IN, h.zoom_in.as_str()),
        (CMD_ZOOM_OUT, h.zoom_out.as_str()),
        (CMD_ZOOM_RESET, h.zoom_reset.as_str()),
        (CMD_CYCLE_ENGINE, h.cycle_engine.as_str()),
        (CMD_BACK, "Alt+Left"),
        (CMD_FORWARD, "Alt+Right"),
        (CMD_HOME, "Alt+Home"),
        (CMD_RELOAD, "F5"),
        (CMD_FIND_NEXT, "F3"),
        (CMD_FIND_PREV, "Shift+F3"),
        (CMD_BOOKMARKS, "Ctrl+B"),
        (CMD_HISTORY, "Ctrl+H"),
        (CMD_DOWNLOADS, "Ctrl+J"),
        (CMD_NEXT_TAB, "Ctrl+Tab"),
        (CMD_PREV_TAB, "Ctrl+Shift+Tab"),
        (CMD_DEVTOOLS, "F12"),
        (CMD_FULLSCREEN, "F11"),
    ];
    let mut specs = specs;
    for (i, key) in ["Ctrl+1", "Ctrl+2", "Ctrl+3", "Ctrl+4", "Ctrl+5", "Ctrl+6", "Ctrl+7", "Ctrl+8"]
        .iter()
        .enumerate()
    {
        specs.push((CMD_TAB_1 + i as u16, key));
    }
    hotkeys::build_accel_table(&specs)
}

fn build_menu() -> windows::core::Result<HMENU> {
    unsafe {
        let bar = CreateMenu()?;
        let file = CreateMenu()?;
        AppendMenuW(file, MF_STRING, CMD_NEW_TAB as usize, w!("Новая вкладка\tCtrl+T"))?;
        AppendMenuW(file, MF_STRING, CMD_NEW_WINDOW as usize, w!("Новое окно\tCtrl+N"))?;
        AppendMenuW(
            file,
            MF_STRING,
            CMD_INCOGNITO as usize,
            w!("Новое окно в режиме инкогнито\tCtrl+Shift+N"),
        )?;
        AppendMenuW(
            file,
            MF_STRING,
            CMD_CLOSE_TAB as usize,
            w!("Закрыть вкладку\tCtrl+W"),
        )?;
        AppendMenuW(file, MF_SEPARATOR, 0, w!(""))?;
        AppendMenuW(file, MF_STRING, CMD_BOOKMARKS as usize, w!("Закладки\tCtrl+B"))?;
        AppendMenuW(file, MF_STRING, CMD_HISTORY as usize, w!("История\tCtrl+H"))?;
        AppendMenuW(file, MF_STRING, CMD_DOWNLOADS as usize, w!("Загрузки\tCtrl+J"))?;
        AppendMenuW(file, MF_SEPARATOR, 0, w!(""))?;
        AppendMenuW(file, MF_STRING, CMD_ADD_BOOKMARK as usize, w!("Добавить закладку"))?;
        AppendMenuW(file, MF_SEPARATOR, 0, w!(""))?;
        AppendMenuW(file, MF_STRING, CMD_EXIT as usize, w!("Выход"))?;
        AppendMenuW(bar, MF_POPUP, file.0 as usize, w!("Файл"))?;

        let view = CreateMenu()?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_ZOOM_IN as usize,
            w!("Увеличить масштаб\tCtrl++"),
        )?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_ZOOM_OUT as usize,
            w!("Уменьшить масштаб\tCtrl+-"),
        )?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_ZOOM_RESET as usize,
            w!("Сбросить масштаб\tCtrl+0"),
        )?;
        AppendMenuW(view, MF_SEPARATOR, 0, w!(""))?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_TOGGLE_DARK as usize,
            w!("Тёмный режим для этого сайта"),
        )?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_TOGGLE_ADBLOCK as usize,
            w!("Блокировка рекламы для этого сайта"),
        )?;
        AppendMenuW(view, MF_SEPARATOR, 0, w!(""))?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_FULLSCREEN as usize,
            w!("Полноэкранный режим\tF11"),
        )?;
        AppendMenuW(view, MF_SEPARATOR, 0, w!(""))?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_MODERN_CHROME as usize,
            w!("Современный тёмный вид"),
        )?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_BOOKMARK_BAR as usize,
            w!("Полоса закладок"),
        )?;
        AppendMenuW(view, MF_SEPARATOR, 0, w!(""))?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_COMPACT_TABS as usize,
            w!("Компактные вкладки"),
        )?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_NTP_SHORTCUTS as usize,
            w!("Ярлыки на новой вкладке"),
        )?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_SIDEBAR as usize,
            w!("Панель закладок слева"),
        )?;
        AppendMenuW(view, MF_SEPARATOR, 0, w!(""))?;
        let mode_menu = CreateMenu()?;
        AppendMenuW(
            mode_menu,
            MF_STRING,
            CMD_MODE_SIMPLE as usize,
            w!("Простой — крупно и просто"),
        )?;
        AppendMenuW(mode_menu, MF_STRING, CMD_MODE_NORMAL as usize, w!("Обычный"))?;
        AppendMenuW(
            mode_menu,
            MF_STRING,
            CMD_MODE_ADVANCED as usize,
            w!("Продвинутый — с DevTools"),
        )?;
        AppendMenuW(view, MF_POPUP, mode_menu.0 as usize, w!("Режим интерфейса"))?;
        AppendMenuW(view, MF_SEPARATOR, 0, w!(""))?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_MEMORY as usize,
            w!("Память процессов WebView2…"),
        )?;
        AppendMenuW(
            view,
            MF_STRING,
            CMD_DEVTOOLS as usize,
            w!("DevTools (F12)"),
        )?;
        AppendMenuW(bar, MF_POPUP, view.0 as usize, w!("Вид"))?;

        let service = CreateMenu()?;
        AppendMenuW(service, MF_STRING, CMD_SETTINGS as usize, w!("Настройки…"))?;
        AppendMenuW(service, MF_STRING, CMD_COOKIES as usize, w!("Куков…"))?;
        AppendMenuW(
            service,
            MF_STRING,
            CMD_PASSWORDS as usize,
            w!("Пароли…"),
        )?;
        AppendMenuW(
            service,
            MF_STRING,
            CMD_EXTFOLDER as usize,
            w!("Папка расширений…"),
        )?;
        AppendMenuW(service, MF_SEPARATOR, 0, w!(""))?;
        AppendMenuW(service, MF_STRING, CMD_ABOUT as usize, w!("О программе…"))?;
        AppendMenuW(bar, MF_POPUP, service.0 as usize, w!("Сервис"))?;
        Ok(bar)
    }
}

impl App {
    // --- разметка ----------------------------------------------------------

    fn layout(&mut self) {
        let r = client_rect(self.hwnd);
        let w = r.right;
        let h = r.bottom;
        // В полноэкранном режиме (F11) оболочка скрыта — страница на весь клиент.
        let fs = self.fullscreen;
        // Порядок как в макете Lumen: вкладки сверху, под ними панель
        // инструментов, затем полоса закладок и страница.
        let tabs_h: i32 = if fs {
            0
        } else if self.settings.compact_tabs {
            28
        } else {
            38
        };
        let toolbar_h: i32 = if fs { 0 } else { 46 };
        let find_h = if self.find_visible { 32 } else { 0 };
        let status_h = if fs || !self.settings.status_bar { 0 } else { 22 };
        // Простой режим: кнопки чуть крупнее под большой шрифт.
        let simple = self.settings.complexity == ComplexityMode::Simple;
        let btn_h: i32 = if simple { 26 } else { 24 };
        let toolbar_y = tabs_h;
        let btn_y = toolbar_y + (toolbar_h - btn_h) / 2;
        self.toolbar_rect = RECT {
            left: 0,
            top: toolbar_y,
            right: w,
            bottom: toolbar_y + toolbar_h,
        };

        // Кнопки навигации слева.
        let mut x = 8;
        for (_, bh) in &self.toolbar_left {
            move_to(*bh, x, btn_y, 30, btn_h);
            x += 32;
        }

        // Кнопки справа; «⋮» добавлена последней и стоит у правого края.
        let mut xr = w - 8;
        for (cmd, bh) in self.toolbar_right.iter().rev() {
            let bw = match *cmd {
                CMD_ZOOM_LABEL => 44,
                _ => 30,
            };
            xr -= bw;
            move_to(*bh, xr, btn_y, bw, btn_h);
            xr -= 2;
        }

        // Адресная строка — скруглённая «пилюля» по центру панели.
        let addr_w = (xr - x - 8).max(80);
        if self.settings.modern_chrome {
            let pill_h = 34;
            let pill_y = toolbar_y + (toolbar_h - pill_h) / 2;
            self.addr_pill = RECT {
                left: x + 2,
                top: pill_y,
                right: x + 2 + addr_w,
                bottom: pill_y + pill_h,
            };
            // Слева внутри пилюли — значок поиска, текст поля начинается после него.
            move_to(self.addr, x + 28, pill_y + 6, (addr_w - 38).max(40), pill_h - 12);
        } else {
            self.addr_pill = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            move_to(self.addr, x + 2, btn_y, addr_w, btn_h);
        }

        // Полоса вкладок сверху: кнопки «＋»/«✕» у правого края, затем вкладки.
        let mut tr = w - 8;
        let tab_btn_h = (tabs_h - 8).max(16);
        for (_, bh) in self.tab_row_btns.iter().rev() {
            tr -= 24;
            move_to(*bh, tr, 4, 24, tab_btn_h);
            tr -= 2;
        }
        move_to(self.tabs, 4, 4, (tr - 8).max(120), tabs_h - 6);

        // Полоса закладок — под панелью инструментов.
        let bm_y = toolbar_y + toolbar_h;
        let bm_h = if self.bookmark_visible() && !self.bookmark_btns.is_empty() {
            32
        } else {
            0
        };
        self.bm_rect = RECT {
            left: 0,
            top: bm_y,
            right: w,
            bottom: bm_y + bm_h,
        };
        if bm_h > 0 {
            let mut bx = 8;
            for (_, _, bh, bw) in &self.bookmark_btns {
                move_to(*bh, bx, bm_y + 5, *bw, 22);
                bx += *bw + 4;
            }
        }
        for (_, _, bh, _) in &self.bookmark_btns {
            let vis = bm_h > 0;
            unsafe {
                let _ = ShowWindow(*bh, if vis { SW_SHOW } else { SW_HIDE });
            }
        }

        let fy = bm_y + bm_h + 4;
        if self.find_controls.len() == 5 {
            move_to(self.find_controls[0], 6, fy, (w - 260).max(120), 24);
            move_to(self.find_controls[1], w - 250, fy, 76, 24);
            move_to(self.find_controls[2], w - 170, fy, 34, 24);
            move_to(self.find_controls[3], w - 134, fy, 34, 24);
            move_to(self.find_controls[4], w - 96, fy, 34, 24);
        }

        unsafe {
            let _ = ShowWindow(
                self.status,
                if status_h > 0 { SW_SHOWNA } else { SW_HIDE },
            );
        }
        move_to(self.status, 0, h - status_h, w, status_h);

        // Боковая панель закладок слева (скрыта в полноэкранном режиме).
        let side_w = if self.settings.sidebar_left && !fs { 240 } else { 0 };
        unsafe {
            let _ = ShowWindow(
                self.sidebar,
                if side_w > 0 { SW_SHOW } else { SW_HIDE },
            );
        }
        let vy = bm_y + bm_h + find_h;
        if side_w > 0 {
            move_to(self.sidebar, 0, vy, side_w, (h - status_h - vy).max(80));
        }

        // Панель оформления справа (как в макете): сжимает область страницы.
        let panel_w = if self.panel_visible && !fs { 320 } else { 0 };
        if panel_w > 0 {
            let ph = (h - status_h - vy).max(120);
            self.layout_panel(w - panel_w, vy, panel_w, ph);
        } else if !self.panel_ctrls.is_empty() {
            for h in &self.panel_ctrls {
                unsafe {
                    let _ = ShowWindow(*h, SW_HIDE);
                }
            }
        }
        move_to(
            self.viewport,
            side_w,
            vy,
            (w - side_w - panel_w).max(100),
            (h - status_h - vy).max(50),
        );
        // Подсказки адресной строки прячем при любой переразметке.
        unsafe {
            let _ = ShowWindow(self.suggest, SW_HIDE);
        }
        self.browser.relayout();
    }

    fn rebuild_toolbar(&mut self) {
        for (_, bh) in self.toolbar_left.drain(..) {
            unsafe {
                let _ = DestroyWindow(bh);
            }
        }
        for (_, bh) in self.toolbar_right.drain(..) {
            unsafe {
                let _ = DestroyWindow(bh);
            }
        }
        for (_, bh) in self.tab_row_btns.drain(..) {
            unsafe {
                let _ = DestroyWindow(bh);
            }
        }
        if !self.zoom_label.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.zoom_label);
            }
            self.zoom_label = null_hwnd();
        }

        let mut v = self.settings.toolbar.clone();
        if self.settings.complexity == ComplexityMode::Simple {
            // Простой режим: только базовые кнопки (масштаб, поиск, история,
            // загрузки — в меню «Файл», масштаб — Ctrl+/-/0).
            v.downloads = false;
            v.history = false;
            v.find = false;
            v.zoom = false;
        }
        let mk = |app: &mut Self, cmd: u16, text: &str, left: bool| {
            let h = ctrl(
                app.hwnd,
                w!("BUTTON"),
                cmd,
                text,
                WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                Default::default(),
                0,
                0,
                26,
                24,
                true,
            );
            unsafe {
                let _ = SetWindowSubclass(h, Some(flat_btn_subclass), 1, app.hwnd.0 as usize);
            }
            if left {
                app.toolbar_left.push((cmd, h));
            } else {
                app.toolbar_right.push((cmd, h));
            }
        };

        if v.back {
            mk(self, CMD_BACK, "←", true);
        }
        if v.forward {
            mk(self, CMD_FORWARD, "→", true);
        }
        if v.reload {
            mk(self, CMD_RELOAD, "↻", true);
        }
        if v.home {
            mk(self, CMD_HOME, "⌂", true);
        }
        if v.bookmark {
            mk(self, CMD_ADD_BOOKMARK, "☆", false);
        }
        if v.downloads {
            mk(self, CMD_DOWNLOADS, "⇩", false);
        }
        if v.history {
            mk(self, CMD_HISTORY, "◷", false);
        }
        if v.bookmarks {
            mk(self, CMD_BOOKMARKS, "★", false);
        }
        if v.settings {
            mk(self, CMD_SETTINGS, "⚙", false);
        }
        if v.find {
            mk(self, CMD_FIND, "⌕", false);
        }
        if v.zoom {
            mk(self, CMD_ZOOM_OUT, "−", false);
            self.zoom_label = ctrl(
                self.hwnd,
                w!("STATIC"),
                CMD_ZOOM_LABEL,
                "100%",
                Default::default(),
                Default::default(),
                0,
                0,
                44,
                24,
                true,
            );
            mk(self, CMD_ZOOM_IN, "+", false);
        }
        if v.new_tab {
            mk(self, CMD_NEW_TAB, "+", false);
            let h = self.toolbar_right.pop().map(|(_, h)| h);
            if let Some(h) = h {
                self.tab_row_btns.push((CMD_NEW_TAB, h));
            }
        }
        if v.close_tab {
            mk(self, CMD_CLOSE_TAB, "✕", false);
            let h = self.toolbar_right.pop().map(|(_, h)| h);
            if let Some(h) = h {
                self.tab_row_btns.push((CMD_CLOSE_TAB, h));
            }
        }
        if self.settings.complexity == ComplexityMode::Advanced {
            mk(self, CMD_DEVTOOLS, "</>", false);
            mk(self, CMD_MEMORY, "RAM", false);
        }
        // Панель оформления, «аватар» профиля и «⋮» — у правого края.
        mk(self, CMD_PANEL, "▤", false);
        mk(self, CMD_AVATAR, "", false);
        mk(self, CMD_MENU, "⋮", false);
        self.layout();
        self.update_zoom_label();
    }

    /// Создаёт элементы панели оформления (справа), как на макете Lumen.
    fn build_panel(&mut self) {
        let hwnd = self.hwnd;
        let stat = |id: u16, text: &str, h: i32| {
            ctrl(
                hwnd,
                w!("STATIC"),
                id,
                text,
                Default::default(),
                Default::default(),
                0,
                0,
                280,
                h,
                false,
            )
        };
        let flat = |app: &mut Self, id: u16, text: &str, w_px: i32, h_px: i32| {
            let h = ctrl(
                app.hwnd,
                w!("BUTTON"),
                id,
                text,
                WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                Default::default(),
                0,
                0,
                w_px,
                h_px,
                false,
            );
            unsafe {
                let _ = SetWindowSubclass(h, Some(flat_btn_subclass), 1, app.hwnd.0 as usize);
            }
            h
        };

        self.panel = stat(IDC_PANEL, "", 400);
        self.panel_ctrls.push(self.panel);
        self.panel_title = stat(IDC_PANEL_TITLE, "Настроить Стриж", 22);
        self.panel_ctrls.push(self.panel_title);
        self.panel_labels = [
            stat(IDC_PANEL_LBL_A, "Цветовая схема", 16),
            stat(IDC_PANEL_LBL_B, "Обои новой вкладки", 16),
            stat(IDC_PANEL_LBL_C, "Интерфейс", 16),
        ];
        for h in self.panel_labels {
            self.panel_ctrls.push(h);
        }
        self.panel_close = flat(self, CMD_PANEL_CLOSE, "✕", 24, 24);
        self.panel_ctrls.push(self.panel_close);
        for (i, c) in ACCENT_PALETTE.iter().enumerate() {
            let _ = c;
            let h = flat(self, CMD_SWATCH_BASE + i as u16, "", 30, 30);
            self.panel_ctrls.push(h);
            self.panel_swatches.push((CMD_SWATCH_BASE + i as u16, h));
        }
        for (i, (key, name)) in NTP_WALLPAPERS.iter().enumerate() {
            let _ = key;
            let h = flat(self, CMD_WP_BASE + i as u16, name, 130, 26);
            self.panel_ctrls.push(h);
            self.panel_wallpapers.push((CMD_WP_BASE + i as u16, h));
        }
        for (id, text) in [
            (CMD_BOOKMARK_BAR, "Панель закладок"),
            (CMD_COMPACT_TABS, "Компактные вкладки"),
            (CMD_NTP_SHORTCUTS, "Ярлыки на новой вкладке"),
            (CMD_SIDEBAR, "Панель слева"),
        ] {
            let h = ctrl(
                hwnd,
                w!("BUTTON"),
                id,
                text,
                WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
                Default::default(),
                0,
                0,
                260,
                22,
                false,
            );
            self.panel_ctrls.push(h);
            self.panel_checks.push((id, h));
        }
        self.sync_panel();
    }

    /// Показывает/прячет элементы панели и обновляет её состояние.
    fn sync_panel(&mut self) {
        let vis = self.panel_visible && !self.fullscreen;
        for h in &self.panel_ctrls {
            if h.0.is_null() {
                continue;
            }
            unsafe {
                let _ = ShowWindow(*h, if vis { SW_SHOWNA } else { SW_HIDE });
            }
        }
        for (_, h) in &self.panel_wallpapers {
            if !h.0.is_null() {
                unsafe {
                    let _ = InvalidateRect(Some(*h), None, true);
                }
            }
        }
        let checks = [
            (CMD_BOOKMARK_BAR, self.settings.bookmarks_bar),
            (CMD_COMPACT_TABS, self.settings.compact_tabs),
            (CMD_NTP_SHORTCUTS, self.settings.ntp_shortcuts),
            (CMD_SIDEBAR, self.settings.sidebar_left),
        ];
        for (id, on) in checks {
            if let Some((_, h)) = self.panel_checks.iter().find(|(c, _)| *c == id) {
                unsafe {
                    let _ = SendMessageW(
                        *h,
                        BM_SETCHECK,
                        Some(WPARAM(if on { BST_CHECKED.0 as usize } else { 0 })),
                        None,
                    );
                }
            }
        }
        for (_, h) in &self.panel_swatches {
            unsafe {
                let _ = InvalidateRect(Some(*h), None, true);
            }
        }
        for (_, h) in &self.panel_wallpapers {
            unsafe {
                let _ = InvalidateRect(Some(*h), None, true);
            }
        }
        if !self.panel.0.is_null() {
            unsafe {
                let _ = InvalidateRect(Some(self.panel), None, true);
            }
        }
    }

    /// Разметка панели оформления при её видимости.
    fn layout_panel(&mut self, px: i32, py: i32, pw: i32, ph: i32) {
        let x0 = px + 22;
        let cw = (pw - 44).max(120);
        let mut y = py + 14;
        move_to(self.panel, px, py, pw, ph);
        move_to(self.panel_title, x0, y, (cw - 40).max(60), 22);
        move_to(self.panel_close, px + pw - 36, y, 24, 22);
        y += 40;
        move_to(self.panel_labels[0], x0, y, cw, 16);
        y += 22;
        let mut sx = x0;
        for (_, h) in &self.panel_swatches {
            move_to(*h, sx, y, 30, 30);
            sx += 36;
        }
        y += 46;
        move_to(self.panel_labels[1], x0, y, cw, 16);
        y += 22;
        let half = (cw - 8) / 2;
        for (i, (_, h)) in self.panel_wallpapers.iter().enumerate() {
            let cx = if i % 2 == 0 { x0 } else { x0 + half + 8 };
            move_to(*h, cx, y + (i as i32 / 2) * 32, half, 28);
        }
        y += 32 * 2 + 14;
        move_to(self.panel_labels[2], x0, y, cw, 16);
        y += 22;
        for (_, h) in &self.panel_checks {
            move_to(*h, x0, y, cw, 22);
            y += 26;
        }
    }

    /// Закрывает вкладку по её индексу в полосе (клик по «✕»).
    fn close_tab_at(&mut self, idx: usize) {
        let id = self.browser.tabs.get(idx).map(|t| t.id);
        if let Some(id) = id {
            if let Err(e) = self.browser.close_tab(id) {
                self.status_hint = Some(e);
            }
            self.refresh_tab_views();
        }
    }

    fn rebuild_accel(&mut self) {
        if let Some(old) = self.accel.take() {
            unsafe { hotkeys::free_accel_table(old) };
        }
        self.accel = build_accel(&self.settings);
    }

    // --- обновление представления ------------------------------------------

    fn sync_tabs(&self) {
        unsafe {
            // Крупные вкладки-карточки: внутренние отступы текста.
            let pad = if self.settings.compact_tabs {
                (6i32 << 16) | 10i32
            } else {
                (10i32 << 16) | 14i32
            };
            SendMessageW(
                self.tabs,
                TCM_SETPADDING_MSG,
                Some(WPARAM(0)),
                Some(LPARAM(pad as isize)),
            );
            SendMessageW(self.tabs, TCM_DELETEALLITEMS, None, None);
            for (i, t) in self.browser.tabs.iter().enumerate() {
                let title = if t.title.is_empty() {
                    format!("Вкладка {}", i + 1)
                } else {
                    t.title.clone()
                };
                let mut text: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
                let item = TCITEMW {
                    mask: TCIF_TEXT,
                    pszText: PWSTR(text.as_mut_ptr()),
                    cchTextMax: text.len() as i32,
                    ..Default::default()
                };
                SendMessageW(
                    self.tabs,
                    TCM_INSERTITEMW,
                    Some(WPARAM(i)),
                    Some(LPARAM(&item as *const TCITEMW as isize)),
                );
            }
            if let Some(idx) = self.browser.tab_index(self.browser.active) {
                SendMessageW(self.tabs, TCM_SETCURSEL, Some(WPARAM(idx)), Some(LPARAM(0)));
            }
            let _ = InvalidateRect(Some(self.tabs), None, true);
        }
    }

    fn update_nav_buttons(&self) {
        let back = self.browser.can_go_back(self.browser.active);
        let fwd = self.browser.can_go_forward(self.browser.active);
        let loading = self
            .browser
            .active_tab()
            .map(|t| t.loading)
            .unwrap_or(false);
        for (cmd, h) in &self.toolbar_left {
            unsafe {
                match *cmd {
                    CMD_BACK => {
                        let _ = EnableWindow(*h, back);
                    }
                    CMD_FORWARD => {
                        let _ = EnableWindow(*h, fwd);
                    }
                    CMD_RELOAD => {
                        let _ = SetWindowTextW(*h, if loading { w!("■") } else { w!("↻") });
                    }
                    _ => {}
                }
            }
        }
    }

    fn update_zoom_label(&self) {
        if self.zoom_label.0.is_null() {
            return;
        }
        let z = self.zoom.get(&self.browser.active).copied().unwrap_or(1.0);
        set_text(self.zoom_label, &format!("{}%", (z * 100.0).round() as i64));
    }

    fn update_status(&self) {
        let tab = self.browser.active_tab();
        let (host, blocked) = match tab {
            Some(t) => (
                url_util::host_of(&t.source).unwrap_or_else(|| "новая вкладка".into()),
                t.blocked,
            ),
            None => ("нет вкладок".into(), 0),
        };
        let z = self.zoom.get(&self.browser.active).copied().unwrap_or(1.0);
        let hint = self.status_hint.clone().unwrap_or_default();
        let loading = tab.map(|t| t.loading).unwrap_or(false);
        let mut text = format!(
            "{host} · масштаб {}% · заблокировано: {blocked}",
            (z * 100.0).round() as i64
        );
        if loading {
            text.insert_str(0, SPINNER_FRAMES[self.spinner_frame % SPINNER_FRAMES.len()]);
            text.insert(0, ' ');
        }
        if !hint.is_empty() {
            text.push_str(" · ");
            text.push_str(&hint);
        }
        set_text(self.status, &text);
    }

    fn sync_menu_checks(&self) {
        let host = self.active_host().unwrap_or_default();
        let dark_on = !host.is_empty()
            && darkmode::should_apply(&self.settings.dark_mode, &host, &self.settings.site_dark_exceptions);
        let adblock_on = !host.is_empty()
            && self.settings.adblock_enabled
            && !list_has_host(&self.settings.site_adblock_exceptions, &host);
        unsafe {
            let menu = GetMenu(self.hwnd);
            let d = if dark_on { MF_CHECKED.0 } else { 0 };
            let a = if adblock_on { MF_CHECKED.0 } else { 0 };
            CheckMenuItem(menu, CMD_TOGGLE_DARK as u32, MF_BYCOMMAND.0 | d);
            CheckMenuItem(menu, CMD_TOGGLE_ADBLOCK as u32, MF_BYCOMMAND.0 | a);
            let mode_id = match self.settings.complexity {
                ComplexityMode::Simple => CMD_MODE_SIMPLE,
                ComplexityMode::Normal => CMD_MODE_NORMAL,
                ComplexityMode::Advanced => CMD_MODE_ADVANCED,
            };
            for id in [CMD_MODE_SIMPLE, CMD_MODE_NORMAL, CMD_MODE_ADVANCED] {
                let flag = if id == mode_id { MF_CHECKED.0 } else { 0 };
                CheckMenuItem(menu, id as u32, MF_BYCOMMAND.0 | flag);
            }
            let fs_flag = if self.fullscreen { MF_CHECKED.0 } else { 0 };
            CheckMenuItem(menu, CMD_FULLSCREEN as u32, MF_BYCOMMAND.0 | fs_flag);
            let mc = if self.settings.modern_chrome { MF_CHECKED.0 } else { 0 };
            CheckMenuItem(menu, CMD_MODERN_CHROME as u32, MF_BYCOMMAND.0 | mc);
            let bb = if self.settings.bookmarks_bar { MF_CHECKED.0 } else { 0 };
            CheckMenuItem(menu, CMD_BOOKMARK_BAR as u32, MF_BYCOMMAND.0 | bb);
            let ct = if self.settings.compact_tabs { MF_CHECKED.0 } else { 0 };
            CheckMenuItem(menu, CMD_COMPACT_TABS as u32, MF_BYCOMMAND.0 | ct);
            let ns = if self.settings.ntp_shortcuts { MF_CHECKED.0 } else { 0 };
            CheckMenuItem(menu, CMD_NTP_SHORTCUTS as u32, MF_BYCOMMAND.0 | ns);
            let sb = if self.settings.sidebar_left { MF_CHECKED.0 } else { 0 };
            CheckMenuItem(menu, CMD_SIDEBAR as u32, MF_BYCOMMAND.0 | sb);
        }
    }

    fn refresh_tab_views(&mut self) {
        self.sync_tabs();
        let active = self.browser.active;
        if let Some(t) = self.browser.tabs.iter().find(|t| t.id == active) {
            unsafe {
                if GetFocus() != self.addr {
                    if t.source == "strizh://newtab" {
                        set_text(self.addr, "");
                    } else {
                        set_text(self.addr, &t.source);
                    }
                }
            }
            let title = if t.title.is_empty() {
                format!("Стриж {VERSION}")
            } else {
                format!("{} — Стриж {VERSION}", t.title)
            };
            set_text(self.hwnd, &title);
        }
        self.last_active.insert(active, Instant::now());
        self.update_nav_buttons();
        self.update_status();
        self.sync_menu_checks();
    }

    fn active_host(&self) -> Option<String> {
        self.browser
            .active_tab()
            .and_then(|t| url_util::host_of(&t.source))
    }

    // --- команды -----------------------------------------------------------

    fn dispatch(&mut self, id: u16) {
        match id {
            CMD_BACK => {
                let a = self.browser.active;
                let _ = self.browser.go_back(a);
                self.update_nav_buttons();
            }
            CMD_FORWARD => {
                let a = self.browser.active;
                let _ = self.browser.go_forward(a);
                self.update_nav_buttons();
            }
            CMD_RELOAD => {
                let a = self.browser.active;
                let loading = self
                    .browser
                    .active_tab()
                    .map(|t| t.loading)
                    .unwrap_or(false);
                let r = if loading {
                    self.browser.stop(a)
                } else {
                    self.browser.reload(a)
                };
                if let Err(e) = r {
                    self.status_hint = Some(e);
                }
                self.update_status();
            }
            CMD_HOME => {
                let url = self.settings.home_page.clone();
                if url.trim().is_empty() || url.starts_with("strizh://newtab") {
                    // Домашняя страница — новая вкладка Стрижа (макет Lumen).
                    let html = self.ntp_html();
                    let a = self.browser.active;
                    if let Err(e) = self.browser.show_ntp(a, &html) {
                        self.status_hint = Some(e);
                    }
                    self.refresh_tab_views();
                } else {
                    self.navigate(&url);
                }
            }
            CMD_NEW_TAB => {
                match self.browser.create_tab(None) {
                    Ok(id) => {
                        let html = self.ntp_html();
                        if let Err(e) = self.browser.show_ntp(id, &html) {
                            self.status_hint = Some(e);
                        }
                    }
                    Err(e) => self.status_hint = Some(e),
                }
                self.refresh_tab_views();
                self.focus_address(true);
            }
            CMD_CLOSE_TAB => {
                let a = self.browser.active;
                if let Err(e) = self.browser.close_tab(a) {
                    self.status_hint = Some(e);
                }
                self.refresh_tab_views();
            }
            CMD_FOCUS_ADDR => self.focus_address(true),
            CMD_FIND => self.show_find(),
            CMD_FIND_NEXT => self.find_step(true),
            CMD_FIND_PREV => self.find_step(false),
            CMD_FIND_CLOSE => self.hide_find(),
            CMD_ZOOM_IN => self.zoom_by(Some(1.1)),
            CMD_ZOOM_OUT => self.zoom_by(Some(1.0 / 1.1)),
            CMD_ZOOM_RESET => self.zoom_by(None),
            CMD_ADD_BOOKMARK => self.add_bookmark(),
            CMD_BOOKMARKS => {
                if let Some(url) = show_bookmarks_dialog(self.hwnd, self.store.clone()) {
                    self.navigate(&url);
                }
                self.rebuild_bookmark_bar();
            }
            CMD_HISTORY => {
                if let Some(url) = show_history_dialog(self.hwnd, self.store.clone()) {
                    self.navigate(&url);
                }
            }
            CMD_DOWNLOADS => {
                show_downloads_dialog(self.hwnd, self.store.clone());
            }
            CMD_SETTINGS => {
                let Some(new) = show_settings_dialog(
                    self.hwnd,
                    &self.settings,
                    self.store.clone(),
                    self.data_path.clone(),
                ) else {
                    return;
                };
                self.apply_settings(new);
            }
            CMD_ABOUT => self.show_about(),
            CMD_EXIT => {
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
            CMD_NEXT_TAB => self.cycle_tab(1),
            CMD_PREV_TAB => self.cycle_tab(-1),
            CMD_TAB_1..=CMD_TAB_8 => self.goto_tab_nth((id - CMD_TAB_1) as usize),
            CMD_NEW_WINDOW => spawn_self(&[]),
            CMD_INCOGNITO => spawn_self(&["--incognito"]),
            CMD_FULLSCREEN => self.toggle_fullscreen(),
            CMD_MENU => self.show_main_menu(),
            CMD_AVATAR => self.show_profile_menu(),
            CMD_PANEL => {
                self.panel_visible = !self.panel_visible;
                self.sync_panel();
                self.layout();
                self.status_hint = Some(if self.panel_visible {
                    "Панель «Настроить Стриж» открыта".into()
                } else {
                    "Панель оформления скрыта".into()
                });
                self.update_status();
            }
            CMD_STATUS_BAR => {
                self.settings.status_bar = !self.settings.status_bar;
                self.persist_settings();
                self.sync_menu_checks();
                self.layout();
                self.status_hint = Some(if self.settings.status_bar {
                    "Строка состояния включена".into()
                } else {
                    "Строка состояния скрыта".into()
                });
                self.update_status();
            }
            CMD_PANEL_CLOSE => {
                self.panel_visible = false;
                self.sync_panel();
                self.layout();
            }
            CMD_WP_BASE..=CMD_WP_LAST => {
                let idx = (id - CMD_WP_BASE) as usize;
                if let Some((key, name)) = NTP_WALLPAPERS.get(idx) {
                    self.settings.ntp_wallpaper = (*key).to_string();
                    self.persist_settings();
                    self.refresh_ntp_if_open();
                    self.sync_panel();
                    self.status_hint = Some(format!("Обои новой вкладки: {name}"));
                    self.update_status();
                }
            }
            CMD_SWATCH_BASE..=CMD_SWATCH_LAST => {
                let idx = (id - CMD_SWATCH_BASE) as usize;
                if let Some(color) = ACCENT_PALETTE.get(idx) {
                    self.settings.accent_color = (*color).to_string();
                    let accent = parse_accent(&self.settings.accent_color);
                    let new_brush = unsafe { CreateSolidBrush(accent) };
                    let old = std::mem::replace(&mut self.accent_brush, new_brush);
                    unsafe {
                        let _ = DeleteObject(HGDIOBJ(old.0));
                    }
                    self.accent = accent;
                    self.persist_settings();
                    self.apply_theme();
                    self.sync_panel();
                    self.refresh_ntp_if_open();
                    self.status_hint = Some(format!("Цветовая схема: {color}"));
                    self.update_status();
                }
            }
            CMD_THEME_LIGHT | CMD_THEME_DARK => {
                self.settings.theme = if id == CMD_THEME_LIGHT {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                };
                self.persist_settings();
                self.apply_theme();
                self.sync_menu_checks();
                self.status_hint = Some(
                    if id == CMD_THEME_LIGHT {
                        "Светлая тема включена"
                    } else {
                        "Тёмная тема включена"
                    }
                    .into(),
                );
                self.update_status();
            }
            CMD_MODERN_CHROME => {
                self.settings.modern_chrome = !self.settings.modern_chrome;
                self.persist_settings();
                self.sync_menu_checks();
                self.layout();
                unsafe {
                    let _ = RedrawWindow(
                        Some(self.hwnd),
                        None,
                        None,
                        RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
                    );
                }
                self.status_hint = Some(if self.settings.modern_chrome {
                    "Современный тёмный вид включён".into()
                } else {
                    "Классический вид включён".into()
                });
                self.update_status();
            }
            CMD_BOOKMARK_BAR => {
                self.settings.bookmarks_bar = !self.settings.bookmarks_bar;
                self.persist_settings();
                self.sync_menu_checks();
                self.rebuild_bookmark_bar();
                self.status_hint = Some(if self.settings.bookmarks_bar {
                    "Полоса закладок включена".into()
                } else {
                    "Полоса закладок скрыта".into()
                });
                self.update_status();
            }
            CMD_COMPACT_TABS => {
                self.settings.compact_tabs = !self.settings.compact_tabs;
                self.persist_settings();
                self.sync_menu_checks();
                self.layout();
                self.status_hint = Some(if self.settings.compact_tabs {
                    "Компактные вкладки включены".into()
                } else {
                    "Обычная полоса вкладок".into()
                });
                self.update_status();
            }
            CMD_NTP_SHORTCUTS => {
                self.settings.ntp_shortcuts = !self.settings.ntp_shortcuts;
                self.persist_settings();
                self.sync_menu_checks();
                self.status_hint = Some(if self.settings.ntp_shortcuts {
                    "Ярлыки на новой вкладке включены".into()
                } else {
                    "Ярлыки на новой вкладке скрыты".into()
                });
                self.update_status();
            }
            CMD_SIDEBAR => {
                self.settings.sidebar_left = !self.settings.sidebar_left;
                self.persist_settings();
                self.sync_menu_checks();
                self.toggle_sidebar();
            }
            CMD_MODE_SIMPLE => self.set_complexity(ComplexityMode::Simple),
            CMD_MODE_NORMAL => self.set_complexity(ComplexityMode::Normal),
            CMD_MODE_ADVANCED => self.set_complexity(ComplexityMode::Advanced),
            CMD_MEMORY => self.show_memory(),
            CMD_TOGGLE_DARK => self.toggle_site_dark(),
            CMD_TOGGLE_ADBLOCK => self.toggle_site_adblock(),
            CMD_CYCLE_ENGINE => self.cycle_search_engine(),
            CMD_DEVTOOLS => {
                if let Some(id) = self.browser.active_tab().map(|t| t.id) {
                    if let Err(e) = self.browser.open_devtools(id) {
                        self.status_hint = Some(e);
                    }
                }
            }
            CMD_COOKIES => show_cookies_dialog(self.hwnd, &self.browser),
            CMD_EXTFOLDER => open_extensions_folder(self.hwnd),
            CMD_PASSWORDS => show_passwords_dialog(self.hwnd, self.passwords.clone()),
            _ => {}
        }
    }

    /// Ctrl+Shift+E: Google → Яндекс → DuckDuckGo → Google…
    fn cycle_search_engine(&mut self) {
        let cur = SEARCH_PRESETS
            .iter()
            .position(|p| *p == self.settings.search_template.as_str())
            .unwrap_or(SEARCH_PRESETS.len());
        let next = if cur >= SEARCH_PRESETS.len() {
            0
        } else {
            (cur + 1) % SEARCH_PRESETS.len()
        };
        self.settings.search_template = SEARCH_PRESETS[next].to_string();
        self.persist_settings();
        self.status_hint = Some(format!("Поиск: {}", SEARCH_ENGINE_NAMES[next]));
        self.update_status();
    }

    fn navigate(&mut self, url: &str) {
        if url.trim().is_empty() {
            return;
        }
        let a = self.browser.active;
        if let Err(e) = self.browser.navigate_tab(a, url) {
            self.status_hint = Some(e);
            self.update_status();
        }
    }

    fn navigate_from_address(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        match url_util::classify_input(text, &self.settings.search_template) {
            NavigationTarget::Url(u) => self.navigate(&u),
            NavigationTarget::Search(u) => self.navigate(&u),
        }
    }

    fn focus_address(&self, select_all: bool) {
        unsafe {
            let _ = SetFocus(Some(self.addr));
            if select_all {
                let _ = SendMessageW(self.addr, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            }
        }
    }

    fn show_find(&mut self) {
        if !self.find_visible {
            self.find_visible = true;
            for h in &self.find_controls {
                unsafe {
                    let _ = ShowWindow(*h, SW_SHOW);
                }
            }
            self.layout();
        }
        unsafe {
            let _ = SetFocus(Some(self.find_edit));
            let _ = SendMessageW(self.find_edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }

    fn hide_find(&mut self) {
        if self.find_visible {
            self.find_visible = false;
            for h in &self.find_controls {
                unsafe {
                    let _ = ShowWindow(*h, SW_HIDE);
                }
            }
            self.layout();
        }
        let a = self.browser.active;
        let _ = self.browser.stop_find(a);
        if let Some(t) = self.browser.active_tab() {
            unsafe {
                let _ = t.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
    }

    fn find_step(&mut self, forward: bool) {
        let term = get_text(self.find_edit);
        if term.is_empty() {
            return;
        }
        let a = self.browser.active;
        if let Err(e) = self.browser.find_on_page(a, &term, forward) {
            self.status_hint = Some(e);
            self.update_status();
        }
    }

    fn zoom_by(&mut self, factor: Option<f64>) {
        let id = self.browser.active;
        let cur = self.zoom.get(&id).copied().unwrap_or(1.0);
        let z = match factor {
            Some(f) => (cur * f).clamp(0.25, 5.0),
            None => 1.0,
        };
        self.zoom.insert(id, z);
        let _ = self.browser.set_zoom(id, z);
        if let Some(host) = self.active_host() {
            let _ = self.store.borrow().set_site_setting(&host, None, None, Some(z));
        }
        self.update_zoom_label();
        self.update_status();
    }

    fn sync_tab_zoom(&mut self, id: TabId) {
        let host = self
            .browser
            .tabs
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| url_util::host_of(&t.source));
        let stored = host
            .as_ref()
            .and_then(|h| self.store.borrow().site_zoom(h).ok().flatten());
        let z = self.zoom.get(&id).copied().or(stored).unwrap_or(1.0);
        self.zoom.insert(id, z);
        let _ = self.browser.set_zoom(id, z);
        self.update_zoom_label();
    }

    fn switch_to(&mut self, id: TabId) {
        if id == self.browser.active {
            return;
        }
        let old = self.browser.active;
        if self.settings.suspend_inactive_tabs {
            let _ = self.browser.suspend_tab(old);
        }
        if let Err(e) = self.browser.activate(id) {
            self.status_hint = Some(e);
        }
        self.last_active.insert(id, Instant::now());
        self.sync_tab_zoom(id);
        self.refresh_tab_views();
        // Вкладка уже грузится — продолжаем анимацию индикатора.
        if self.browser.active_tab().map(|t| t.loading).unwrap_or(false) {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_SPINNER, 140, None);
            }
            self.update_status();
        }
    }

    fn cycle_tab(&mut self, delta: i32) {
        let n = self.browser.tabs.len();
        if n == 0 {
            return;
        }
        let idx = self.browser.tab_index(self.browser.active).unwrap_or(0) as i32;
        let next = ((idx + delta).rem_euclid(n as i32)) as usize;
        let id = self.browser.tabs[next].id;
        self.switch_to(id);
    }

    /// Прямой переход к вкладке по номеру (Ctrl+1…Ctrl+8).
    fn goto_tab_nth(&mut self, n: usize) {
        if let Some(t) = self.browser.tabs.get(n) {
            let id = t.id;
            self.switch_to(id);
        }
    }

    /// Показать/скрыть боковую панель закладок по настройке.
    fn toggle_sidebar(&mut self) {
        if self.settings.sidebar_left {
            self.fill_sidebar();
            unsafe {
                let _ = ShowWindow(self.sidebar, SW_SHOW);
            }
        } else {
            unsafe {
                let _ = ShowWindow(self.sidebar, SW_HIDE);
            }
        }
        self.layout();
    }

    /// Заполнить список боковой панели из базы закладок.
    fn fill_sidebar(&mut self) {
        let entries = self.store.borrow().list_bookmarks().unwrap_or_default();
        lb_reset(self.sidebar);
        for b in &entries {
            let line = if b.title.trim().is_empty() {
                b.url.clone()
            } else {
                b.title.clone()
            };
            lb_add(self.sidebar, &line);
        }
    }

    /// Открыть выделенную закладку боковой панели.
    fn sidebar_open(&mut self) {
        let Some(i) = lb_sel(self.sidebar) else {
            return;
        };
        let entries = self.store.borrow().list_bookmarks().unwrap_or_default();
        if let Some(b) = entries.get(i) {
            let url = b.url.clone();
            self.navigate(&url);
        }
    }

    /// Удалить выделенную закладку боковой панели.
    fn sidebar_delete(&mut self) {
        let Some(i) = lb_sel(self.sidebar) else {
            return;
        };
        let entries = self.store.borrow().list_bookmarks().unwrap_or_default();
        if let Some(b) = entries.get(i) {
            let _ = self.store.borrow().delete_bookmark(b.id);
            self.status_hint = Some(format!("Закладка удалена: {}", b.title));
        }
        self.fill_sidebar();
        self.rebuild_bookmark_bar();
        self.update_status();
    }

    /// Обновить выпадающие подсказки адресной строки (история + закладки).
    fn update_suggest(&mut self) {
        unsafe {
            if GetFocus() != self.addr {
                self.hide_suggest();
                return;
            }
        }
        let text = get_text(self.addr);
        let needle = text.trim().to_lowercase();
        if needle.is_empty() {
            self.hide_suggest();
            return;
        }
        let mut items: Vec<(String, String)> = Vec::new();
        {
            let store = self.store.borrow();
            for h in store.list_history(300).unwrap_or_default() {
                if items.len() >= 8 {
                    break;
                }
                if h.title.to_lowercase().contains(&needle)
                    || h.url.to_lowercase().contains(&needle)
                {
                    if !items.iter().any(|(_, u)| u == &h.url) {
                        items.push((h.title.clone(), h.url.clone()));
                    }
                }
            }
            for b in store.list_bookmarks().unwrap_or_default() {
                if items.len() >= 8 {
                    break;
                }
                if b.title.to_lowercase().contains(&needle)
                    || b.url.to_lowercase().contains(&needle)
                {
                    if !items.iter().any(|(_, u)| u == &b.url) {
                        items.push((b.title.clone(), b.url.clone()));
                    }
                }
            }
        }
        if items.is_empty() {
            self.hide_suggest();
            return;
        }
        lb_reset(self.suggest);
        for (title, url) in &items {
            let label = if title.trim().is_empty() {
                url.clone()
            } else {
                format!("{title} — {url}")
            };
            lb_add(self.suggest, &label);
        }
        self.suggest_items = items.into_iter().map(|(_, u)| u).collect();
        unsafe {
            let _ = SendMessageW(self.suggest, LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
            let mut rc = RECT::default();
            let _ = GetWindowRect(self.addr, &mut rc);
            let h = ((self.suggest_items.len() as i32) * 24 + 6).min(300);
            let _ = SetWindowPos(
                self.suggest,
                Some(HWND_TOP),
                rc.left,
                rc.bottom + 2,
                (rc.right - rc.left).max(280),
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.suggest, SW_SHOWNOACTIVATE);
        }
    }

    /// Скрыть подсказки адресной строки.
    fn hide_suggest(&mut self) {
        unsafe {
            let _ = ShowWindow(self.suggest, SW_HIDE);
        }
        self.suggest_items.clear();
    }

    /// Открыть выделенную подсказку (Enter / двойной клик).
    fn open_suggest(&mut self, idx: Option<usize>) {
        let idx = idx.or_else(|| lb_sel(self.suggest));
        let Some(i) = idx else {
            return;
        };
        if let Some(url) = self.suggest_items.get(i).cloned() {
            self.hide_suggest();
            self.navigate(&url);
        }
    }

    /// HTML новой вкладки: обои, лого, поиск, ярлыки, футер (макет Lumen).
    fn ntp_html(&self) -> String {
        let wp = self.settings.ntp_wallpaper.as_str();
        let (wp_name, wp_css) = match wp {
            "none" => (
                "Чистый фон",
                "background:linear-gradient(160deg,#10161a 0%,#1b2530 100%)".to_string(),
            ),
            "dune" => (
                "Светлые дюны",
                format!(
                    "background-image:url(data:image/jpeg;base64,{});background-size:cover;background-position:center",
                    b64_encode(include_bytes!("../assets/ntp_dune.jpg"))
                ),
            ),
            "ocean" => (
                "Тихий горизонт",
                format!(
                    "background-image:url(data:image/jpeg;base64,{});background-size:cover;background-position:center",
                    b64_encode(include_bytes!("../assets/ntp_ocean.jpg"))
                ),
            ),
            _ => (
                "Альпийские сумерки",
                format!(
                    "background-image:url(data:image/jpeg;base64,{});background-size:cover;background-position:center",
                    b64_encode(include_bytes!("../assets/ntp_alpine.jpg"))
                ),
            ),
        };
        let accent = if self.settings.accent_color.starts_with('#') {
            self.settings.accent_color.clone()
        } else {
            format!("#{}", self.settings.accent_color)
        };

        // Ярлыки: закладки пользователя + дефолтные + спец-плитки.
        let mut tiles: Vec<(String, String, String)> = Vec::new(); // (title, url, glyph)
        if self.settings.ntp_shortcuts {
            let bm = self.store.borrow().list_bookmarks().unwrap_or_default();
            for b in bm.iter().take(6) {
                let title = if b.title.trim().is_empty() {
                    b.url.clone()
                } else {
                    b.title.clone()
                };
                let glyph: String = title
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "★".into());
                tiles.push((title, b.url.clone(), glyph));
            }
            for (t, u) in NTP_DEFAULT_SHORTCUTS {
                if tiles.len() >= 6 {
                    break;
                }
                if !tiles.iter().any(|x| x.1 == u) {
                    tiles.push((
                        t.to_string(),
                        u.to_string(),
                        t.chars().next().unwrap_or('★').to_uppercase().to_string(),
                    ));
                }
            }
            tiles.push(("Расширения".into(), "strizh://extensions".into(), "🧩".into()));
            tiles.push(("Настройки".into(), "strizh://settings".into(), "⚙".into()));
        }

        let mut tiles_html = String::new();
        for (title, url, glyph) in &tiles {
            let esc = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
            tiles_html.push_str(&format!(
                "<a class=\"tile\" href=\"{}\"><span class=\"ic\">{}</span><span class=\"lb\">{}</span></a>",
                esc(url),
                esc(glyph),
                esc(title),
            ));
        }
        let shortcuts_style = if self.settings.ntp_shortcuts && !tiles.is_empty() {
            ""
        } else {
            "display:none"
        };

        format!(
            r#"<!DOCTYPE html>
<html lang="ru"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Новая вкладка</title>
<style>
*{{box-sizing:border-box;margin:0;padding:0}}
html,body{{height:100%}}
body{{font-family:'Segoe UI',system-ui,sans-serif;color:#eef3f7;{wp_css};
background-color:#141b22;overflow:hidden}}
.veil{{position:fixed;inset:0;background:linear-gradient(180deg,rgba(8,12,16,.45),rgba(8,12,16,.62))}}
.wrap{{position:relative;height:100%;display:flex;flex-direction:column;padding:26px 44px}}
nav{{align-self:flex-end;display:flex;gap:26px;font-size:14px}}
nav a{{color:rgba(255,255,255,.85);text-decoration:none}}
nav a:hover{{color:#fff;text-decoration:underline}}
main{{flex:1;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:34px;margin-top:-40px}}
.logo{{font-size:64px;font-weight:700;letter-spacing:2px;text-shadow:0 2px 18px rgba(0,0,0,.45)}}
form{{display:flex;align-items:center;gap:10px;width:min(620px,86%);background:rgba(255,255,255,.14);
border:1px solid rgba(255,255,255,.3);border-radius:999px;padding:14px 22px;backdrop-filter:blur(6px)}}
form input{{flex:1;background:none;border:none;outline:none;color:#fff;font-size:16px}}
form input::placeholder{{color:rgba(255,255,255,.65)}}
form button{{background:none;border:none;color:rgba(255,255,255,.85);font-size:17px;cursor:pointer}}
#tiles{{display:grid;grid-template-columns:repeat(4,1fr);gap:26px 44px;{shortcuts_style}}}
.tile{{display:flex;flex-direction:column;align-items:center;gap:10px;text-decoration:none;color:#fff;width:110px}}
.tile .ic{{width:56px;height:56px;border-radius:50%;background:rgba(255,255,255,.92);color:#1b2530;
display:flex;align-items:center;justify-content:center;font-size:24px;font-weight:600;
box-shadow:0 3px 10px rgba(0,0,0,.35);transition:transform .15s}}
.tile:hover .ic{{transform:scale(1.08)}}
.tile .lb{{font-size:13px;text-align:center;text-shadow:0 1px 6px rgba(0,0,0,.7)}}
footer{{display:flex;justify-content:space-between;align-items:center;font-size:13px;color:rgba(255,255,255,.75)}}
footer .cfg{{display:flex;align-items:center;gap:8px;background:rgba(255,255,255,.16);
border:1px solid rgba(255,255,255,.3);color:#fff;border-radius:999px;padding:9px 18px;
text-decoration:none;font-size:14px}}
footer .cfg:hover{{background:rgba(255,255,255,.26)}}
.accent{{color:{accent}}}
</style></head>
<body>
<div class="veil"></div>
<div class="wrap">
<nav><a href="strizh://bookmarks">Закладки</a><a href="strizh://history">История</a></nav>
<main>
<div class="logo">Стриж</div>
<form action="strizh://search" method="get">
<button type="submit" aria-label="Поиск">🔍</button>
<input name="q" autocomplete="off" placeholder="Найдите в сети или введите адрес страницы">
</form>
<div id="tiles">{tiles_html}</div>
</main>
<footer><span>Фон: {wp_name}</span><a class="cfg" href="strizh://appearance">⚙ Настроить Стриж</a></footer>
</div>
</body></html>"#,
            wp_css = wp_css,
            accent = accent,
            tiles_html = tiles_html,
            shortcuts_style = shortcuts_style,
            wp_name = wp_name,
        )
    }

    /// Внутренние ссылки strizh://… (новая вкладка и её кнопки).
    fn handle_strizh_url(&mut self, rest: &str) {
        let (cmd, query) = match rest.split_once('?') {
            Some((c, q)) => (c, Some(q)),
            None => (rest, None),
        };
        match cmd {
            "search" => {
                let raw = percent_decode(query.unwrap_or(""));
                let q = raw.trim();
                if !q.is_empty() {
                    // Поисковый запрос или прямой URL — как в адресной строке.
                    let url = self
                        .settings
                        .search_template
                        .replace("{q}", &percent_encode(q));
                    self.navigate(&url);
                }
            }
            "settings" => self.dispatch(CMD_SETTINGS),
            "appearance" => self.dispatch(CMD_PANEL),
            "bookmarks" => self.dispatch(CMD_BOOKMARKS),
            "history" => self.dispatch(CMD_HISTORY),
            "extensions" => self.dispatch(CMD_EXTFOLDER),
            _ => {}
        }
    }

    /// Полоса закладок видима (включена настройкой и не в полноэкранном режиме).
    fn bookmark_visible(&self) -> bool {
        self.settings.bookmarks_bar && !self.fullscreen
    }

    /// Пересобирает кнопки полосы закладок из базы.
    fn rebuild_bookmark_bar(&mut self) {
        for (_, _, bh, _) in self.bookmark_btns.drain(..) {
            unsafe {
                let _ = DestroyWindow(bh);
            }
        }
        if !self.settings.bookmarks_bar {
            self.layout();
            return;
        }
        let entries = self.store.borrow().list_bookmarks().unwrap_or_default();
        for (i, b) in entries.iter().take(12).enumerate() {
            let title = if b.title.trim().is_empty() {
                b.url.clone()
            } else {
                b.title.clone()
            };
            let short: String = title.chars().take(16).collect();
            let w = (short.chars().count() * 8 + 24).clamp(72, 150) as i32;
            let cmd = CMD_BM_OPEN + i as u16;
            let h = ctrl(
                self.hwnd,
                w!("BUTTON"),
                cmd,
                &short,
                WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                Default::default(),
                0,
                0,
                w,
                19,
                false,
            );
            unsafe {
                let _ = SetWindowSubclass(h, Some(flat_btn_subclass), 1, self.hwnd.0 as usize);
            }
            self.bookmark_btns.push((cmd, b.url.clone(), h, w));
        }
        self.fill_sidebar();
        self.layout();
    }

    /// Действия кнопок полосы закладок: открыть (600+i) / удалить (700+i).
    fn bookmark_bar_action(&mut self, id: u16) {
        if id >= CMD_BM_DELETE {
            let idx = (id - CMD_BM_DELETE) as usize;
            let entries = self.store.borrow().list_bookmarks().unwrap_or_default();
            if let Some(b) = entries.get(idx) {
                let url = b.url.clone();
                let _ = self.store.borrow().delete_bookmark(b.id);
                self.status_hint = Some(format!("Закладка удалена: {url}"));
            }
            self.rebuild_bookmark_bar();
        } else {
            let idx = (id - CMD_BM_OPEN) as usize;
            if let Some((_, url, _, _)) = self.bookmark_btns.get(idx) {
                let url = url.clone();
                self.navigate(&url);
            }
        }
        self.update_status();
    }

    fn add_bookmark(&mut self) {
        let page = self.browser.active_tab().map(|t| (t.source.clone(), t.title.clone()));
        match page {
            Some((url, title)) if url.starts_with("http") => {
                let r = self.store.borrow().add_bookmark(&url, &title);
                self.status_hint = Some(match r {
                    Ok(()) => "Закладка сохранена".into(),
                    Err(e) => format!("Ошибка закладки: {e}"),
                });
            }
            _ => {
                self.status_hint = Some("На этой вкладке нет страницы".into());
            }
        }
        self.rebuild_bookmark_bar();
        self.update_status();
    }

    fn toggle_site_dark(&mut self) {
        let Some(host) = self.active_host() else {
            self.status_hint = Some("Сначала откройте сайт".into());
            self.update_status();
            return;
        };
        let on = if list_has_host(&self.settings.site_dark_exceptions, &host) {
            self.settings
                .site_dark_exceptions
                .retain(|e| !e.eq_ignore_ascii_case(&host));
            false
        } else {
            self.settings.site_dark_exceptions.push(host.clone());
            true
        };
        self.persist_settings();
        self.browser.update_settings(self.settings.clone());
        let a = self.browser.active;
        let _ = self.browser.apply_dark_now(a);
        self.status_hint = Some(if on {
            format!("Тёмный режим включён для {host}")
        } else {
            format!("Тёмный режим выключен для {host}")
        });
        self.sync_menu_checks();
        self.update_status();
    }

    fn toggle_site_adblock(&mut self) {
        let Some(host) = self.active_host() else {
            self.status_hint = Some("Сначала откройте сайт".into());
            self.update_status();
            return;
        };
        let on = if list_has_host(&self.settings.site_adblock_exceptions, &host) {
            self.settings
                .site_adblock_exceptions
                .retain(|e| !e.eq_ignore_ascii_case(&host));
            false
        } else {
            self.settings.site_adblock_exceptions.push(host.clone());
            true
        };
        self.persist_settings();
        self.browser.update_settings(self.settings.clone());
        self.status_hint = Some(if on {
            format!("Реклама блокируется на {host}")
        } else {
            format!("Реклама разрешена на {host}")
        });
        self.sync_menu_checks();
        self.update_status();
    }

    fn persist_settings(&mut self) {
        let _ = self.store.borrow().save_settings(&self.settings);
        *settings::global()
            .write()
            .unwrap_or_else(|e| e.into_inner()) = self.settings.clone();
    }

    fn apply_settings(&mut self, s: Settings) {
        let _ = self.store.borrow().save_settings(&s);
        *settings::global().write().unwrap_or_else(|e| e.into_inner()) = s.clone();
        self.settings = s;
        self.browser.update_settings(self.settings.clone());
        let _ = self
            .browser
            .adblocker
            .rebuild_from_store(&self.store.borrow());
        self.rebuild_accel();
        self.rebuild_toolbar();
        self.rebuild_bookmark_bar();
        let accent = parse_accent(&self.settings.accent_color);
        let new_brush = unsafe { CreateSolidBrush(accent) };
        let old = std::mem::replace(&mut self.accent_brush, new_brush);
        unsafe {
            let _ = DeleteObject(HGDIOBJ(old.0));
        }
        self.accent = accent;
        self.apply_theme();
        self.update_timer();
        self.sync_menu_checks();
        self.update_status();
    }

    /// Обновляет страницу новой вкладки, если она сейчас открыта.
    fn refresh_ntp_if_open(&mut self) {
        let open = self
            .browser
            .active_tab()
            .map(|t| t.source == "strizh://newtab")
            .unwrap_or(false);
        if !open {
            return;
        }
        let html = self.ntp_html();
        let a = self.browser.active;
        if let Err(e) = self.browser.show_ntp(a, &html) {
            self.status_hint = Some(e);
        }
        self.refresh_tab_views();
    }

    /// Меню «аватара»: быстрый доступ к профилю и его данным.
    fn show_profile_menu(&mut self) {
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
            return;
        };
        unsafe {
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, w!("Профиль Стриж"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, w!(""));
            let _ = AppendMenuW(menu, MF_STRING, CMD_BOOKMARKS as usize, w!("Закладки…"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_HISTORY as usize, w!("История…"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_PASSWORDS as usize, w!("Пароли…"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, w!(""));
            let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS as usize, w!("Настройки…"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_ABOUT as usize, w!("О программе…"));
            let mut pt = POINT::default();
            let mut found = false;
            for (cmd, h) in &self.toolbar_right {
                if *cmd == CMD_AVATAR {
                    let mut rc = RECT::default();
                    let _ = GetWindowRect(*h, &mut rc);
                    pt = POINT {
                        x: rc.left,
                        y: rc.bottom + 4,
                    };
                    found = true;
                }
            }
            if !found {
                let mut rc = RECT::default();
                let _ = GetWindowRect(self.hwnd, &mut rc);
                pt = POINT {
                    x: rc.right - 90,
                    y: rc.top + 90,
                };
            }
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN,
                pt.x,
                pt.y,
                None,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            if cmd.0 != 0 {
                self.dispatch(cmd.0 as u16);
            }
        }
    }

    /// Меню «⋮» на панели инструментов — заменяет классическую строку меню.
    fn show_main_menu(&mut self) {
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
            return;
        };
        let on = |v: bool| if v { MF_STRING | MF_CHECKED } else { MF_STRING };
        let light = matches!(self.settings.theme, ThemeMode::Light);
        let dark = matches!(self.settings.theme, ThemeMode::Dark);
        unsafe {
            let _ = AppendMenuW(menu, MF_STRING, CMD_NEW_TAB as usize, w!("Новая вкладка"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_NEW_WINDOW as usize, w!("Новое окно"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_INCOGNITO as usize, w!("Окно инкогнито"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, w!(""));
            let _ = AppendMenuW(menu, MF_STRING, CMD_BOOKMARKS as usize, w!("Закладки…"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_HISTORY as usize, w!("История…"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_DOWNLOADS as usize, w!("Загрузки…"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, w!(""));
            let _ = AppendMenuW(menu, MF_STRING, CMD_FIND as usize, w!("Найти на странице…"));
            let _ = AppendMenuW(
                menu,
                on(self.settings.sidebar_left),
                CMD_SIDEBAR as usize,
                w!("Панель закладок слева"),
            );
            let _ = AppendMenuW(
                menu,
                on(self.settings.bookmarks_bar),
                CMD_BOOKMARK_BAR as usize,
                w!("Панель закладок"),
            );
            let _ = AppendMenuW(
                menu,
                on(self.settings.ntp_shortcuts),
                CMD_NTP_SHORTCUTS as usize,
                w!("Ярлыки на новой вкладке"),
            );
            let _ = AppendMenuW(
                menu,
                on(self.settings.compact_tabs),
                CMD_COMPACT_TABS as usize,
                w!("Компактные вкладки"),
            );
            let _ = AppendMenuW(
                menu,
                on(self.settings.status_bar),
                CMD_STATUS_BAR as usize,
                w!("Строка состояния"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, w!(""));
            let _ = AppendMenuW(menu, on(light), CMD_THEME_LIGHT as usize, w!("Светлая тема"));
            let _ = AppendMenuW(menu, on(dark), CMD_THEME_DARK as usize, w!("Тёмная тема"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, w!(""));
            let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS as usize, w!("Настройки…"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_ABOUT as usize, w!("О программе…"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT as usize, w!("Выход"));

            // Меню выпадает из-под кнопки «⋮».
            let mut pt = POINT::default();
            let mut found = false;
            for (cmd, h) in &self.toolbar_right {
                if *cmd == CMD_MENU {
                    let mut rc = RECT::default();
                    let _ = GetWindowRect(*h, &mut rc);
                    pt = POINT {
                        x: rc.left,
                        y: rc.bottom + 4,
                    };
                    found = true;
                }
            }
            if !found {
                let mut rc = RECT::default();
                let _ = GetWindowRect(self.hwnd, &mut rc);
                pt = POINT {
                    x: rc.right - 60,
                    y: rc.top + 90,
                };
            }
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN,
                pt.x,
                pt.y,
                None,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            if cmd.0 != 0 {
                self.dispatch(cmd.0 as u16);
            }
        }
    }

    fn apply_theme(&mut self) {
        let dark = match self.settings.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => system_dark_mode(),
        };
        set_pal(if dark { PAL_DARK } else { PAL_LIGHT });
        let p = pal();
        unsafe {
            for b in [
                self.chrome_brush,
                self.toolbar_brush,
                self.omnibox_brush,
                self.tab_brush,
            ] {
                if !b.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(b.0));
                }
            }
            self.chrome_brush = CreateSolidBrush(p.chrome);
            self.toolbar_brush = CreateSolidBrush(p.toolbar);
            self.omnibox_brush = CreateSolidBrush(p.omnibox);
            self.tab_brush = CreateSolidBrush(p.tab_active);
        }
        set_dark_title(self.hwnd, dark);
        unsafe {
            let _ = RedrawWindow(
                Some(self.hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
        }
    }

    fn update_timer(&mut self) {
        unsafe {
            // Таймер крутит выгрузку по времени И сторож памяти.
            if self.settings.unload_inactive_tabs || self.settings.suspend_inactive_tabs {
                let _ = SetTimer(Some(self.hwnd), TIMER_UNLOAD, 60_000, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_UNLOAD);
            }
        }
    }

    fn unload_idle_tabs(&mut self) {
        if !self.settings.unload_inactive_tabs && !self.settings.suspend_inactive_tabs {
            return;
        }
        let active = self.browser.active;

        // 1. По таймеру: неактивные вкладки уходят в suspend.
        if self.settings.unload_inactive_tabs {
            let idle = Duration::from_secs(self.settings.unload_after_minutes as u64 * 60);
            let now = Instant::now();
            let stale: Vec<TabId> = self
                .browser
                .tabs
                .iter()
                .filter(|t| t.id != active && !t.suspended)
                .filter(|t| {
                    self.last_active
                        .get(&t.id)
                        .map(|i| now.duration_since(*i) >= idle)
                        .unwrap_or(false)
                })
                .map(|t| t.id)
                .collect();
            for id in stale {
                let _ = self.browser.suspend_tab(id);
            }
        }

        // 2. Сторож памяти: компьютер перегружен — фон спит немедленно.
        if self.settings.suspend_inactive_tabs {
            if let Some(load) = mem::memory_load_percent() {
                if load >= MEM_WATCH_SUSPEND {
                    let bg: Vec<TabId> = self
                        .browser
                        .tabs
                        .iter()
                        .filter(|t| t.id != active && !t.suspended)
                        .map(|t| t.id)
                        .collect();
                    if !bg.is_empty() {
                        for id in bg {
                            let _ = self.browser.suspend_tab(id);
                            self.browser.set_memory_target_low(id, true);
                        }
                        self.status_hint = Some(format!(
                            "память {load}% — {} фон. вкладок выгружено",
                            self.browser.tabs.iter().filter(|t| t.suspended).count()
                        ));
                        self.update_status();
                    }
                } else if load < MEM_WATCH_NORMAL {
                    for t in &self.browser.tabs {
                        if t.suspended {
                            self.browser.set_memory_target_low(t.id, false);
                        }
                    }
                }
            }
        }
    }

    /// Полноэкранный режим (F11): скрывает панели, окно на весь экран.
    fn toggle_fullscreen(&mut self) {
        unsafe {
            if !self.fullscreen {
                self.saved_style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
                self.saved_ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
                let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                let _ = GetWindowRect(self.hwnd, &mut rc);
                self.saved_rect = rc;
                self.saved_menu = Some(GetMenu(self.hwnd));
                let _ = SetMenu(self.hwnd, None);
                let _ = DrawMenuBar(self.hwnd);
                // Скрыть все элементы оболочки (find-панель управляется отдельно).
                let hide = |h: HWND| {
                    if !h.0.is_null() {
                        let _ = ShowWindow(h, SW_HIDE);
                    }
                };
                hide(self.addr);
                hide(self.tabs);
                hide(self.status);
                if !self.zoom_label.0.is_null() {
                    hide(self.zoom_label);
                }
                for (_, bh) in &self.toolbar_left {
                    hide(*bh);
                }
                for (_, bh) in &self.toolbar_right {
                    hide(*bh);
                }
                for (_, bh) in &self.tab_row_btns {
                    hide(*bh);
                }
                // Окно на весь экран без рамки.
                SetWindowLongPtrW(
                    self.hwnd,
                    GWL_STYLE,
                    (WS_POPUP.0 | WS_VISIBLE.0) as isize,
                );
                let sw = GetSystemMetrics(SM_CXSCREEN);
                let sh = GetSystemMetrics(SM_CYSCREEN);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOP),
                    0,
                    0,
                    sw,
                    sh,
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
                self.fullscreen = true;
            } else {
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, self.saved_style);
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, self.saved_ex);
                if let Some(m) = self.saved_menu.take() {
                    let _ = SetMenu(self.hwnd, Some(m));
                    let _ = DrawMenuBar(self.hwnd);
                }
                let show = |h: HWND| {
                    if !h.0.is_null() {
                        let _ = ShowWindow(h, SW_SHOWNA);
                    }
                };
                show(self.addr);
                show(self.tabs);
                show(self.status);
                if !self.zoom_label.0.is_null() {
                    show(self.zoom_label);
                }
                for (_, bh) in &self.toolbar_left {
                    show(*bh);
                }
                for (_, bh) in &self.toolbar_right {
                    show(*bh);
                }
                for (_, bh) in &self.tab_row_btns {
                    show(*bh);
                }
                if self.find_visible {
                    for h in &self.find_controls {
                        show(*h);
                    }
                }
                let r = self.saved_rect;
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOP),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
                self.fullscreen = false;
            }
        }
        self.layout();
        self.status_hint = Some(if self.fullscreen {
            "Полноэкранный режим — F11, чтобы выйти".into()
        } else {
            "Обычный режим окна".into()
        });
        self.update_status();
    }

    /// Смена режима интерфейса (простой/обычный/продвинутый).
    fn set_complexity(&mut self, m: ComplexityMode) {
        if self.settings.complexity == m {
            return;
        }
        self.settings.complexity = m;
        if self.settings.complexity == ComplexityMode::Simple {
            // Простой режим всегда с крупным интерфейсом.
            self.settings.ui_large = true;
        }
        self.apply_settings(self.settings.clone());
        self.status_hint = Some(match self.settings.complexity {
            ComplexityMode::Simple => {
                "Простой режим: крупный интерфейс и упрощённая панель (шрифт обновится в новых окнах и после перезапуска)".into()
            }
            ComplexityMode::Normal => "Обычный режим интерфейса".into(),
            ComplexityMode::Advanced => {
                "Продвинутый режим: на панели появились DevTools и память".into()
            }
        });
        self.update_status();
    }

    /// Сохраняет открытые вкладки для восстановления при следующем запуске.
    fn save_open_tabs(&self) {
        let urls: Vec<String> = self
            .browser
            .tabs
            .iter()
            .map(|t| t.source.clone())
            .filter(|u| u.starts_with("http"))
            .collect();
        let json = serde_json::to_string(&urls).unwrap_or_else(|_| "[]".into());
        let _ = self.store.borrow().meta_set("open_tabs", &json);
    }

    fn show_about(&mut self) {
        let ver = self.browser.browser_version();
        let m = mem::measure_tree();
        let text = format!(
            "Стриж {}\n\nТехнология рендеринга: Microsoft Edge WebView2 Evergreen ({ver})\n\nПамять дерева процессов WebView2: {} из {} процессов\n(всего дерево: {})\n\nКомпоненты:\n• adblock-rust 0.14.0 — MPL-2.0\n• Dark Reader {} — MIT\n• rusqlite (SQLite) — MIT\n\nИнтерфейс: нативный Win32, Rust.",
            env!("CARGO_PKG_VERSION"),
            mem::format_bytes(m.webview_bytes),
            m.webview_count,
            mem::format_bytes(m.total_bytes),
            crate::darkmode::DARKREADER_VERSION
        );
        unsafe {
            let _ = MessageBoxW(
                Some(self.hwnd),
                &HSTRING::from(text),
                w!("О программе"),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }

    fn show_memory(&mut self) {
        let m = mem::measure_tree();
        let text = format!(
            "Дерево процессов Стрижа:\n\nВсего: {} ({} процессов)\nВ том числе WebView2: {} ({} процессов)\n\nСтриж (Rust) считается в общем итоге.\nЗамер выполняется по запросу, без фонового опроса.",
            mem::format_bytes(m.total_bytes),
            m.process_count,
            mem::format_bytes(m.webview_bytes),
            m.webview_count
        );
        unsafe {
            let _ = MessageBoxW(
                Some(self.hwnd),
                &HSTRING::from(text),
                w!("Память процессов"),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }

    // --- события WebView2 ---------------------------------------------------

    fn on_event(&mut self, e: TabEvent) {
        match e {
            TabEvent::TitleChanged(id, title) => {
                if let Some(t) = self.browser.tabs.iter_mut().find(|t| t.id == id) {
                    t.title = title.clone();
                }
                if id == self.browser.active {
                    let t = if title.is_empty() {
                        format!("Стриж {VERSION}")
                    } else {
                        format!("{title} — Стриж {VERSION}")
                    };
                    set_text(self.hwnd, &t);
                }
                self.sync_tabs();
            }
            TabEvent::SourceChanged(id, url) => {
                if let Some(t) = self.browser.tabs.iter_mut().find(|t| t.id == id) {
                    t.source = url.clone();
                }
                self.last_active.insert(id, Instant::now());
                if id == self.browser.active {
                    unsafe {
                        if GetFocus() != self.addr {
                            set_text(self.addr, &url);
                        }
                    }
                    self.sync_menu_checks();
                    self.update_status();
                }
            }
            TabEvent::NavigationStarted(id) => {
                if let Some(t) = self.browser.tabs.iter_mut().find(|t| t.id == id) {
                    t.loading = true;
                }
                self.last_active.insert(id, Instant::now());
                if id == self.browser.active {
                    self.status_hint = Some("Загрузка…".into());
                    // Анимация: пульсирующий индикатор в статус-баре.
                    unsafe {
                        let _ = SetTimer(Some(self.hwnd), TIMER_SPINNER, 140, None);
                    }
                    self.update_nav_buttons();
                    self.update_status();
                }
            }
            TabEvent::NavigationCompleted(id, ok) => {
                let mut info = None;
                if let Some(t) = self.browser.tabs.iter_mut().find(|t| t.id == id) {
                    t.loading = false;
                    info = Some((t.source.clone(), t.title.clone(), t.blocked));
                }
                let (source, title, blocked) = match info {
                    Some(x) => x,
                    None => return,
                };
                #[allow(clippy::collapsible_if)]
                if ok && source.starts_with("http") && !INCOGNITO.load(std::sync::atomic::Ordering::Relaxed) {
                    if self.last_history.get(&id) != Some(&source) {
                        let _ = self.store.borrow().add_history(&source, &title);
                        self.last_history.insert(id, source.clone());
                    }
                }
                if blocked > 0 {
                    if let Some(host) = url_util::host_of(&source) {
                        let _ = self.store.borrow().add_blocked(&host, blocked as i64);
                    }
                    if let Some(t) = self.browser.tabs.iter_mut().find(|t| t.id == id) {
                        t.blocked = 0;
                    }
                }
                if id == self.browser.active {
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_SPINNER);
                    }
                    self.spinner_frame = 0;
                    self.status_hint = None;
                    self.update_nav_buttons();
                    self.update_status();
                    self.sync_menu_checks();
                }
            }
            TabEvent::HistoryChanged(id) => {
                if id == self.browser.active {
                    self.update_nav_buttons();
                }
            }
            TabEvent::NewWindowRequested(url) => {
                if let Err(e) = self.browser.create_tab(Some(&url)) {
                    self.status_hint = Some(e);
                }
                self.refresh_tab_views();
            }
            TabEvent::DownloadStarted { url, path } => {
                let name = Path::new(&path)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.clone());
                self.status_hint = Some(format!("Загрузка «{name}» с {url}"));
                self.update_status();
            }
            TabEvent::DownloadFinished { path, completed } => {
                let name = Path::new(&path)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.clone());
                self.status_hint = Some(if completed {
                    format!("Сохранено: {name}")
                } else {
                    format!("Загрузка прервана: {name}")
                });
                self.update_status();
            }
            TabEvent::ExternalScheme(url) => {
                if let Some(rest) = url.strip_prefix("strizh://") {
                    self.handle_strizh_url(rest);
                } else {
                    unsafe {
                        let res = MessageBoxW(
                    Some(self.hwnd),
                    &HSTRING::from(format!("Перейти во внешнее приложение?\n\n{url}")),
                    w!("Внешняя ссылка"),
                    MB_YESNO | MB_ICONQUESTION,
                );
                        if res == IDYES {
                            let _ = ShellExecuteW(
                                Some(self.hwnd),
                                w!("open"),
                                &HSTRING::from(url.as_str()),
                                None::<&PCWSTR>,
                                None::<&PCWSTR>,
                                SW_SHOWNORMAL,
                            );
                        }
                    }
                }
            }
            TabEvent::ProcessFailed(text) => unsafe {
                let _ = MessageBoxW(
                    Some(self.hwnd),
                    &HSTRING::from(text),
                    w!("Сбой процесса страницы"),
                    MB_OK | MB_ICONWARNING,
                );
            },
            TabEvent::BlockedRequest(id) => {
                if let Some(t) = self.browser.tabs.iter_mut().find(|t| t.id == id) {
                    t.blocked += 1;
                }
                if id == self.browser.active {
                    self.update_status();
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Процедура главного окна
// ---------------------------------------------------------------------------

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SIZE => {
            if let Some(app) = app_mut(hwnd) {
                app.layout();
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let notif = (wparam.0 >> 16) as u32;
            if (CMD_BM_OPEN..CMD_BM_DELETE + 100).contains(&id) {
                if let Some(app) = app_mut(hwnd) {
                    app.bookmark_bar_action(id);
                }
            } else if id == IDC_ADDR && notif == EN_CHANGE {
                if let Some(app) = app_mut(hwnd) {
                    app.update_suggest();
                }
            } else if id == IDC_SUGGEST && notif == LBN_DBLCLK {
                if let Some(app) = app_mut(hwnd) {
                    app.open_suggest(None);
                }
            } else if id == IDC_SIDEBAR && notif == LBN_DBLCLK {
                if let Some(app) = app_mut(hwnd) {
                    app.sidebar_open();
                }
            } else if id == CMD_SB_OPEN {
                if let Some(app) = app_mut(hwnd) {
                    app.sidebar_open();
                }
            } else if id == CMD_SB_DELETE {
                if let Some(app) = app_mut(hwnd) {
                    app.sidebar_delete();
                }
            } else if id != 0 && id < 200 {
                if let Some(app) = app_mut(hwnd) {
                    app.dispatch(id);
                }
            }
            LRESULT(0)
        }
        WM_NOTIFY => {
            if let Some(app) = app_mut(hwnd) {
                let hdr = &*(lparam.0 as *const NMHDR);
                if hdr.hwndFrom == app.tabs && hdr.code == TCN_SELCHANGE {
                    let idx = SendMessageW(app.tabs, TCM_GETCURSEL, None, None).0;
                    let target = if idx >= 0 {
                        app.browser.tabs.get(idx as usize).map(|t| t.id)
                    } else {
                        None
                    };
                    if let Some(id) = target {
                        app.switch_to(id);
                    }
                }
            }
            LRESULT(0)
        }
        WM_EVENTS => {
            let events: Vec<TabEvent> = match app_mut(hwnd) {
                Some(app) => app.events.borrow_mut().drain(..).collect(),
                None => Vec::new(),
            };
            for e in events {
                if let Some(app) = app_mut(hwnd) {
                    app.on_event(e);
                }
            }
            LRESULT(0)
        }
        WM_FILL_PASSWORD => {
            let pair = PENDING_FILL
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some((user, pass)) = pair {
                if let Some(app) = app_mut(hwnd) {
                    let active = app.browser.active_tab().map(|t| t.id);
                    if let Some(id) = active {
                        match app.browser.fill_password(id, &user, &pass) {
                            Ok(()) => app.status_hint = Some("Пароль вставлен в форму".into()),
                            Err(e) => app.status_hint = Some(format!("Вставка: {e}")),
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_FILTERS_UPDATED => {
            if let Some(app) = app_mut(hwnd) {
                let n = wparam.0;
                let bytes = lparam.0;
                let _ = app.browser.adblocker.rebuild_from_store(&app.store.borrow());
                app.status_hint = Some(if n > 0 {
                    format!(
                        "Списки фильтров обновлены: {n} ({})",
                        mem::format_bytes(bytes as u64)
                    )
                } else {
                    "Обновление списков завершено (без изменений или с ошибками)".into()
                });
                app.update_status();
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_UNLOAD {
                if let Some(app) = app_mut(hwnd) {
                    app.unload_idle_tabs();
                }
            } else if wparam.0 == TIMER_SPINNER {
                if let Some(app) = app_mut(hwnd) {
                    let loading = app
                        .browser
                        .active_tab()
                        .map(|t| t.loading)
                        .unwrap_or(false);
                    if loading {
                        app.spinner_frame = (app.spinner_frame + 1) % SPINNER_FRAMES.len();
                        app.update_status();
                    } else {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_SPINNER);
                        }
                        app.spinner_frame = 0;
                    }
                }
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            if let Some(app) = app_mut(hwnd) {
                if app.settings.modern_chrome {
                    unsafe {
                        let hdc = HDC(wparam.0 as *mut c_void);
                        let rc = client_rect(hwnd);
                        let _ = FillRect(hdc, &rc, app.chrome_brush);
                    }
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_PAINT => {
            if let Some(app) = app_mut(hwnd) {
                if app.settings.modern_chrome {
                    unsafe {
                        let mut ps = PAINTSTRUCT::default();
                        let hdc = BeginPaint(hwnd, &mut ps);
                        let rc = client_rect(hwnd);
                        let _ = FillRect(hdc, &rc, app.chrome_brush);
                        // Панель инструментов и полоса закладок — светлее фона вкладок.
                        for area in [app.toolbar_rect, app.bm_rect] {
                            if area.bottom > area.top && area.right > area.left {
                                let _ = FillRect(hdc, &area, app.toolbar_brush);
                            }
                        }
                        // Тонкие разделители между полосами.
                        let line = CreateSolidBrush(pal().border);
                        for area in [app.toolbar_rect, app.bm_rect] {
                            if area.bottom > area.top {
                                let sep = RECT {
                                    left: 0,
                                    top: area.bottom - 1,
                                    right: rc.right,
                                    bottom: area.bottom,
                                };
                                let _ = FillRect(hdc, &sep, line);
                            }
                        }
                        let _ = DeleteObject(HGDIOBJ(line.0));
                        // «Пилюля» адресной строки: скруглённая заливка + рамка.
                        let pill = app.addr_pill;
                        if pill.right > pill.left {
                            let focused = app.addr_focused;
                            let border = if focused { app.accent } else { pal().border };
                            let pen = CreatePen(PS_SOLID, if focused { 2 } else { 1 }, border);
                            let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
                            let old_br = SelectObject(hdc, HGDIOBJ(app.omnibox_brush.0));
                            let _ = RoundRect(
                                hdc,
                                pill.left,
                                pill.top,
                                pill.right,
                                pill.bottom,
                                16,
                                16,
                            );
                            let _ = SelectObject(hdc, old_br);
                            let _ = SelectObject(hdc, old_pen);
                            let _ = DeleteObject(HGDIOBJ(pen.0));
                            // Значок поиска в начале пилюли: кружок и «ручка».
                            let pen = CreatePen(PS_SOLID, 2, pal().text_dim);
                            let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
                            let old_br = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                            let cy = (pill.top + pill.bottom) / 2;
                            let _ = Ellipse(hdc, pill.left + 11, cy - 6, pill.left + 23, cy + 6);
                            let _ = MoveToEx(hdc, pill.left + 22, cy + 5, None);
                            let _ = LineTo(hdc, pill.left + 27, cy + 10);
                            let _ = SelectObject(hdc, old_br);
                            let _ = SelectObject(hdc, old_pen);
                            let _ = DeleteObject(HGDIOBJ(pen.0));
                        }
                        let _ = EndPaint(hwnd, &ps);
                    }
                    return LRESULT(0);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLOREDIT => {
            let child = HWND(lparam.0 as *mut c_void);
            if let Some(app) = app_mut(hwnd) {
                if app.settings.modern_chrome && (child == app.addr || child == app.find_edit) {
                    unsafe {
                        let hdc = HDC(wparam.0 as *mut c_void);
                        let _ = SetBkColor(hdc, pal().omnibox);
                        let _ = SetTextColor(hdc, pal().text);
                    }
                    return LRESULT(app.omnibox_brush.0 as isize);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DRAWITEM => {
            let di = &*(lparam.0 as *const DRAWITEMSTRUCT);
            if di.CtlType == ODT_BUTTON {
                if let Some(app) = app_mut(hwnd) {
                    unsafe {
                        draw_flat_button(app, di);
                    }
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLORSTATIC => {
            let child = HWND(lparam.0 as *mut c_void);
            let id = GetDlgCtrlID(child);
            if id == IDC_STATUS as i32 {
                if let Some(app) = app_mut(hwnd) {
                    let hdc = HDC(wparam.0 as *mut c_void);
                    if app.settings.modern_chrome {
                        let _ = SetBkColor(hdc, pal().chrome);
                        let _ = SetTextColor(hdc, pal().text_dim);
                        let _ = SetBkMode(hdc, TRANSPARENT);
                        return LRESULT(app.chrome_brush.0 as isize);
                    }
                    let _ = SetBkColor(hdc, app.accent);
                    let _ = SetTextColor(hdc, COLORREF(0x00FF_FFFF));
                    let _ = SetBkMode(hdc, TRANSPARENT);
                    return LRESULT(app.accent_brush.0 as isize);
                }
            } else if let Some(app) = app_mut(hwnd) {
                if app.panel_ctrls.contains(&child) {
                    // Панель оформления — светлая, как панель инструментов.
                    let hdc = HDC(wparam.0 as *mut c_void);
                    let _ = SetBkColor(hdc, pal().toolbar);
                    let _ = SetTextColor(hdc, pal().text);
                    let _ = SetBkMode(hdc, TRANSPARENT);
                    return LRESULT(app.toolbar_brush.0 as isize);
                }
                if app.settings.modern_chrome {
                    // Надписи оболочки (масштаб и др.) на тёмном фоне.
                    let hdc = HDC(wparam.0 as *mut c_void);
                    let _ = SetBkColor(hdc, pal().chrome);
                    let _ = SetTextColor(hdc, pal().text);
                    let _ = SetBkMode(hdc, TRANSPARENT);
                    return LRESULT(app.chrome_brush.0 as isize);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SETFOCUS => {
            if let Some(app) = app_mut(hwnd) {
                if let Some(t) = app.browser.active_tab() {
                    let _ = t.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p != 0 {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let app = Box::from_raw(p as *mut App);
                app.save_open_tabs();
                for t in &app.browser.tabs {
                    let _ = t.controller.Close();
                }
                if let Some(a) = app.accel {
                    hotkeys::free_accel_table(a);
                }
                let _ = DeleteObject(HGDIOBJ(app.accent_brush.0));
                let _ = DeleteObject(HGDIOBJ(app.chrome_brush.0));
                let _ = DeleteObject(HGDIOBJ(app.omnibox_brush.0));
                let _ = DeleteObject(HGDIOBJ(app.tab_brush.0));
                drop(app);
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------------------
// Подклассы элементов управления
// ---------------------------------------------------------------------------

unsafe extern "system" fn addr_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    refdata: usize,
) -> LRESULT {
    if msg == WM_CHAR && wparam.0 == 13 {
        // Enter: открытые подсказки — переход к выделенной, иначе ввод.
        if let Some(app) = app_mut(HWND(refdata as *mut c_void)) {
            if !app.suggest_items.is_empty() {
                let sel = lb_sel(app.suggest);
                if sel.is_some() {
                    app.open_suggest(sel);
                    return LRESULT(0);
                }
            }
            let text = get_text(hwnd);
            app.navigate_from_address(&text);
        }
        return LRESULT(0);
    }
    if msg == WM_KEYDOWN && wparam.0 == 27 {
        if let Some(app) = app_mut(HWND(refdata as *mut c_void)) {
            if !app.suggest_items.is_empty() {
                app.hide_suggest();
                return LRESULT(0);
            }
            if let Some(t) = app.browser.active_tab() {
                let _ = t.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
        return LRESULT(0);
    }
    if msg == WM_KILLFOCUS {
        // Клик по подсказкам: курсор ещё над ними — не прячем.
        if let Some(app) = app_mut(HWND(refdata as *mut c_void)) {
            if !app.suggest_items.is_empty() {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                if WindowFromPoint(pt) != app.suggest {
                    app.hide_suggest();
                }
            }
        }
    }
    if msg == WM_SETFOCUS || msg == WM_KILLFOCUS {
        if let Some(app) = app_mut(HWND(refdata as *mut c_void)) {
            app.addr_focused = msg == WM_SETFOCUS;
            unsafe {
                let _ = InvalidateRect(Some(app.hwnd), None, false);
            }
        }
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// Отрисовка полосы вкладок в современном тёмном стиле (активная вкладка —
/// скруглённый «пилюль» с акцентным подчёркиванием).
unsafe extern "system" fn tabs_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    refdata: usize,
) -> LRESULT {
    if msg == WM_MOUSEMOVE {
        let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
        let count = SendMessageW(hwnd, TCM_GETITEMCOUNT, None, None).0 as i32;
        let mut hot = -1i32;
        let mut close = -1i32;
        for i in 0..count {
            let mut rc_i = RECT::default();
            SendMessageW(
                hwnd,
                TCM_GETITEMRECT,
                Some(WPARAM(i as usize)),
                Some(LPARAM(&mut rc_i as *mut RECT as isize)),
            );
            if x >= rc_i.left && x < rc_i.right && y >= rc_i.top && y < rc_i.bottom {
                hot = i;
                if x >= rc_i.right - 26 {
                    close = i;
                }
                break;
            }
        }
        let mut dirty = TAB_HOT.swap(hot, std::sync::atomic::Ordering::Relaxed) != hot;
        if TAB_CLOSE_HOT.swap(close, std::sync::atomic::Ordering::Relaxed) != close {
            dirty = true;
        }
        if dirty {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        if GetWindowLongPtrW(hwnd, GWLP_USERDATA) == 0 {
            let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
        }
        return DefSubclassProc(hwnd, msg, wparam, lparam);
    }
    if msg == WM_MOUSELEAVE {
        let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let mut dirty = TAB_HOT.swap(-1, std::sync::atomic::Ordering::Relaxed) != -1;
        if TAB_CLOSE_HOT.swap(-1, std::sync::atomic::Ordering::Relaxed) != -1 {
            dirty = true;
        }
        if dirty {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return DefSubclassProc(hwnd, msg, wparam, lparam);
    }
    if msg == WM_LBUTTONDOWN {
        // Клик по «✕» закрывает именно эту вкладку.
        let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
        let count = SendMessageW(hwnd, TCM_GETITEMCOUNT, None, None).0 as i32;
        for i in 0..count {
            let mut rc_i = RECT::default();
            SendMessageW(
                hwnd,
                TCM_GETITEMRECT,
                Some(WPARAM(i as usize)),
                Some(LPARAM(&mut rc_i as *mut RECT as isize)),
            );
            if y >= rc_i.top && y < rc_i.bottom && x >= rc_i.right - 26 && x < rc_i.right {
                let main = HWND(refdata as *mut c_void);
                if let Some(app) = app_mut(main) {
                    app.close_tab_at(i as usize);
                }
                return LRESULT(0);
            }
        }
    }
    if msg == WM_PAINT {
        let main = HWND(refdata as *mut c_void);
        let modern = app_mut(main).map(|a| a.settings.modern_chrome).unwrap_or(false);
        if modern {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let rc = client_rect(hwnd);
            if let Some(a) = app_mut(main) {
                let _ = FillRect(hdc, &rc, a.chrome_brush);
            }
            let count = SendMessageW(hwnd, TCM_GETITEMCOUNT, None, None).0 as i32;
            let sel = SendMessageW(hwnd, TCM_GETCURSEL, None, None).0 as i32;
            let old_font = SelectObject(hdc, ui_font());
            let mut buf = vec![0u16; 256];
            for i in 0..count {
                let mut rc_i = RECT::default();
                SendMessageW(
                    hwnd,
                    TCM_GETITEMRECT,
                    Some(WPARAM(i as usize)),
                    Some(LPARAM(&mut rc_i as *mut RECT as isize)),
                );
                if rc_i.right <= rc_i.left {
                    continue;
                }
                let active = i == sel;
                // Тонкий разделитель между неактивными вкладками — как в Chrome.
                if !active && i + 1 < count {
                    let sep = RECT {
                        left: rc_i.right - 1,
                        top: rc_i.top + 6,
                        right: rc_i.right,
                        bottom: rc_i.bottom - 6,
                    };
                    let br = CreateSolidBrush(pal().border);
                    let _ = FillRect(hdc, &sep, br);
                    let _ = DeleteObject(HGDIOBJ(br.0));
                }
                if !active && TAB_HOT.load(std::sync::atomic::Ordering::Relaxed) == i as i32 {
                    if app_mut(main).is_some() {
                        let br = CreateSolidBrush(pal().hover);
                        let old_br = SelectObject(hdc, HGDIOBJ(br.0));
                        let _ = RoundRect(
                            hdc,
                            rc_i.left + 2,
                            rc_i.top,
                            rc_i.right - 4,
                            rc_i.bottom + 2,
                            10,
                            10,
                        );
                        let _ = SelectObject(hdc, old_br);
                        let _ = DeleteObject(HGDIOBJ(br.0));
                    }
                }
                if active {
                    if let Some(a) = app_mut(main) {
                        let old_br = SelectObject(hdc, HGDIOBJ(a.tab_brush.0));
                        let _ = RoundRect(
                            hdc,
                            rc_i.left + 2,
                            rc_i.top,
                            rc_i.right - 4,
                            rc_i.bottom + 2,
                            10,
                            10,
                        );
                        let _ = SelectObject(hdc, old_br);
                        // Активная вкладка «сливается» с панелью инструментов.
                        let merge = RECT {
                            left: rc_i.left + 4,
                            top: rc_i.bottom - 2,
                            right: rc_i.right - 6,
                            bottom: rc_i.bottom + 3,
                        };
                        let br = CreateSolidBrush(pal().tab_active);
                        let _ = FillRect(hdc, &merge, br);
                        let _ = DeleteObject(HGDIOBJ(br.0));
                    }
                }
                let mut item = TCITEMW {
                    mask: TCIF_TEXT,
                    pszText: PWSTR(buf.as_mut_ptr()),
                    cchTextMax: buf.len() as i32,
                    ..Default::default()
                };
                SendMessageW(
                    hwnd,
                    TCM_GETITEMW,
                    Some(WPARAM(i as usize)),
                    Some(LPARAM(&mut item as *mut TCITEMW as isize)),
                );
                let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
                if len > 0 {
                    let _ = SetBkMode(hdc, TRANSPARENT);
                    // Аватар-буква (имитация фавикона) — кружок слева от заголовка.
                    let glyph_u = buf[0];
                    let glyph: String = std::char::from_u32(glyph_u as u32)
                        .map(|c| c.to_uppercase().collect())
                        .unwrap_or_default();
                    if !glyph.is_empty() {
                        let cy = (rc_i.top + rc_i.bottom) / 2;
                        let pen = CreatePen(PS_SOLID, 1, pal().press);
                        let br = CreateSolidBrush(pal().press);
                        let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
                        let old_br = SelectObject(hdc, HGDIOBJ(br.0));
                        let _ = Ellipse(hdc, rc_i.left + 6, cy - 7, rc_i.left + 20, cy + 7);
                        let _ = SelectObject(hdc, old_br);
                        let _ = SelectObject(hdc, old_pen);
                        let _ = DeleteObject(HGDIOBJ(pen.0));
                        let _ = DeleteObject(HGDIOBJ(br.0));
                        let mut rc_g = RECT {
                            left: rc_i.left + 6,
                            top: cy - 7,
                            right: rc_i.left + 20,
                            bottom: cy + 7,
                        };
                        let mut g: Vec<u16> = glyph.encode_utf16().collect();
                        let _ = SetTextColor(hdc, pal().text);
                        let _ = DrawTextW(
                            hdc,
                            &mut g,
                            &mut rc_g,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                        rc_i.left += 18;
                    }
                    // «✕» закрытия вкладки у правого края.
                    let cx = rc_i.right - 14;
                    let cy = (rc_i.top + rc_i.bottom) / 2;
                    let mut x_glyph: Vec<u16> = "✕".encode_utf16().collect();
                    let mut rc_x = RECT {
                        left: cx - 9,
                        top: cy - 9,
                        right: cx + 9,
                        bottom: cy + 9,
                    };
                    let close_hot = TAB_CLOSE_HOT.load(std::sync::atomic::Ordering::Relaxed) == i as i32;
                    let _ = SetTextColor(
                        hdc,
                        if close_hot { pal().text } else { pal().text_dim },
                    );
                    let _ = DrawTextW(
                        hdc,
                        &mut x_glyph,
                        &mut rc_x,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    rc_i.right -= 24;
                    let _ = SetTextColor(hdc, if active { pal().text } else { pal().text_dim });
                    let _ = DrawTextW(
                        hdc,
                        &mut buf[..len],
                        &mut rc_i,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
            let _ = SelectObject(hdc, old_font);
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// Плоские кнопки оболочки: прозрачный фон, подсветка при наведении,
/// контекстное меню для полосы закладок.
unsafe extern "system" fn flat_btn_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    refdata: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            if GetWindowLongPtrW(hwnd, GWLP_USERDATA) == 0 {
                let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        WM_MOUSELEAVE => {
            let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        WM_RBUTTONUP => {
            // Полоса закладок: правый клик — «Открыть» / «Удалить».
            let id = GetDlgCtrlID(hwnd) as u16;
            if (CMD_BM_OPEN..CMD_BM_OPEN + 100).contains(&id) {
                let main = HWND(refdata as *mut c_void);
                let idx = (id - CMD_BM_OPEN) as usize;
                if let Ok(menu) = CreatePopupMenu() {
                    let _ = AppendMenuW(
                        menu,
                        MF_STRING,
                        (CMD_BM_OPEN + idx as u16) as usize,
                        w!("Открыть"),
                    );
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, w!(""));
                    let _ = AppendMenuW(
                        menu,
                        MF_STRING,
                        (CMD_BM_DELETE + idx as u16) as usize,
                        w!("Удалить закладку"),
                    );
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let cmd = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON,
                        pt.x,
                        pt.y,
                        None,
                        main,
                        None,
                    );
                    let _ = DestroyMenu(menu);
                    if cmd.0 != 0 {
                        let _ = SendMessageW(
                            main,
                            WM_COMMAND,
                            Some(WPARAM(cmd.0 as usize)),
                            Some(LPARAM(0)),
                        );
                    }
                }
                return LRESULT(0);
            }
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// Боковая панель закладок: двойной клик открывает (LBN_DBLCLK),
/// правый клик — «Открыть» / «Удалить».
unsafe extern "system" fn sidebar_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    refdata: usize,
) -> LRESULT {
    if msg == WM_RBUTTONUP {
        if lb_sel(hwnd).is_some() {
            let main = HWND(refdata as *mut c_void);
            if let Ok(menu) = CreatePopupMenu() {
                let _ = AppendMenuW(menu, MF_STRING, CMD_SB_OPEN as usize, w!("Открыть"));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, w!(""));
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_SB_DELETE as usize,
                    w!("Удалить закладку"),
                );
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let cmd = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_RIGHTBUTTON,
                    pt.x,
                    pt.y,
                    None,
                    main,
                    None,
                );
                let _ = DestroyMenu(menu);
                if cmd.0 != 0 {
                    let _ = SendMessageW(
                        main,
                        WM_COMMAND,
                        Some(WPARAM(cmd.0 as usize)),
                        Some(LPARAM(0)),
                    );
                }
            }
            return LRESULT(0);
        }
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// Отрисовка owner-draw кнопки оболочки (WM_DRAWITEM).
unsafe fn draw_flat_button(app: &App, di: &DRAWITEMSTRUCT) {
    let hdc = di.hDC;
    // Кружки цветовых схем на панели оформления.
    if (CMD_SWATCH_BASE..=CMD_SWATCH_LAST).contains(&(di.CtlID as u16)) {
        let idx = (di.CtlID as u16 - CMD_SWATCH_BASE) as usize;
        let color = ACCENT_PALETTE
            .get(idx)
            .map(|c| parse_accent(c))
            .unwrap_or(app.accent);
        let r = di.rcItem;
        let d = (r.bottom - r.top).min(r.right - r.left) - 8;
        let cx = (r.left + r.right) / 2;
        let cy = (r.top + r.bottom) / 2;
        let bg = CreateSolidBrush(pal().toolbar);
        let _ = FillRect(hdc, &r, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        let br = CreateSolidBrush(color);
        let pen = CreatePen(PS_SOLID, 1, color);
        let old_br = SelectObject(hdc, HGDIOBJ(br.0));
        let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = Ellipse(hdc, cx - d / 2, cy - d / 2, cx + d / 2, cy + d / 2);
        let _ = SelectObject(hdc, old_br);
        let _ = SelectObject(hdc, old_pen);
        let _ = DeleteObject(HGDIOBJ(br.0));
        let _ = DeleteObject(HGDIOBJ(pen.0));
        // Текущая схема обведена акцентным кольцом.
        if color.0 == app.accent.0 {
            let ring = CreatePen(PS_SOLID, 2, app.accent);
            let old_pen = SelectObject(hdc, HGDIOBJ(ring.0));
            let old_br = SelectObject(hdc, GetStockObject(NULL_BRUSH));
            let r0 = d / 2 + 4;
            let _ = Ellipse(hdc, cx - r0, cy - r0, cx + r0, cy + r0);
            let _ = SelectObject(hdc, old_br);
            let _ = SelectObject(hdc, old_pen);
            let _ = DeleteObject(HGDIOBJ(ring.0));
        }
        return;
    }
    // «Аватар» профиля: кружок акцентного цвета с буквой.
    if di.CtlID as u16 == CMD_AVATAR {
        let r = di.rcItem;
        let d = (r.bottom - r.top).min(r.right - r.left) - 4;
        let cx = (r.left + r.right) / 2;
        let cy = (r.top + r.bottom) / 2;
        let br = CreateSolidBrush(app.accent);
        let pen = CreatePen(PS_SOLID, 1, app.accent);
        let old_br = SelectObject(hdc, HGDIOBJ(br.0));
        let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = Ellipse(hdc, cx - d / 2, cy - d / 2, cx + d / 2, cy + d / 2);
        let _ = SelectObject(hdc, old_br);
        let _ = SelectObject(hdc, old_pen);
        let _ = DeleteObject(HGDIOBJ(br.0));
        let _ = DeleteObject(HGDIOBJ(pen.0));
        let mut text: Vec<u16> = "С".encode_utf16().collect();
        let mut rc = RECT {
            left: cx - d / 2,
            top: cy - d / 2,
            right: cx + d / 2,
            bottom: cy + d / 2,
        };
        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, COLORREF(0x00FF_FFFF));
        let old = SelectObject(hdc, ui_font());
        let _ = DrawTextW(
            hdc,
            &mut text,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let _ = SelectObject(hdc, old);
        return;
    }
    let selected = di.itemState.0 & ODS_SELECTED.0 != 0;
    let disabled = di.itemState.0 & ODS_DISABLED.0 != 0;
    let hovered = GetWindowLongPtrW(di.hwndItem, GWLP_USERDATA) != 0;
    let modern = app.settings.modern_chrome;
    let (bg, fg) = if !modern {
        if disabled {
            (COLORREF(0x00E0_E0E0), COLORREF(0x0080_8080))
        } else if selected {
            (COLORREF(0x00D0_D0D0), COLORREF(0x0020_2020))
        } else if hovered {
            (COLORREF(0x00E8_E8E8), COLORREF(0x0020_2020))
        } else {
            (COLORREF(0x00EF_EFEF), COLORREF(0x0020_2020))
        }
    } else if disabled {
        (pal().chrome, pal().text_dim)
    } else if selected {
        (pal().press, pal().text)
    } else if hovered {
        (pal().hover, pal().text)
    } else {
        (pal().chrome, pal().text)
    };
    // Название текущих обоев подсвечивается акцентом.
    let cur_wallpaper = (CMD_WP_BASE..=CMD_WP_LAST).contains(&(di.CtlID as u16))
        && NTP_WALLPAPERS
            .get((di.CtlID as u16 - CMD_WP_BASE) as usize)
            .map(|(k, _)| *k == app.settings.ntp_wallpaper)
            .unwrap_or(false);
    let fg = if cur_wallpaper { app.accent } else { fg };
    let br = CreateSolidBrush(bg);
    if modern && (hovered || selected) {
        // Круглая подсветка кнопок панели — как в Chrome.
        let old_br = SelectObject(hdc, HGDIOBJ(br.0));
        let pen = CreatePen(PS_SOLID, 1, bg);
        let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = RoundRect(
            hdc,
            di.rcItem.left + 1,
            di.rcItem.top,
            di.rcItem.right - 1,
            di.rcItem.bottom,
            14,
            14,
        );
        let _ = SelectObject(hdc, old_pen);
        let _ = SelectObject(hdc, old_br);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    } else {
        let _ = FillRect(hdc, &di.rcItem, br);
    }
    let _ = DeleteObject(HGDIOBJ(br.0));
    let mut text: Vec<u16> = get_text(di.hwndItem).encode_utf16().collect();
    if text.is_empty() {
        return;
    }
    // Полоса закладок: кружок с буквой + название — как «чипы» в Chrome.
    if (CMD_BM_OPEN..CMD_BM_OPEN + 100).contains(&(di.CtlID as u16)) {
        let r = di.rcItem;
        let cy = (r.top + r.bottom) / 2;
        let d = 16;
        let br = CreateSolidBrush(app.accent);
        let pen = CreatePen(PS_SOLID, 1, app.accent);
        let old_br = SelectObject(hdc, HGDIOBJ(br.0));
        let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = Ellipse(hdc, r.left + 8, cy - d / 2, r.left + 8 + d, cy + d / 2);
        let _ = SelectObject(hdc, old_br);
        let _ = SelectObject(hdc, old_pen);
        let _ = DeleteObject(HGDIOBJ(br.0));
        let _ = DeleteObject(HGDIOBJ(pen.0));
        let glyph: String = std::char::from_u32(text[0] as u32)
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default();
        let mut g: Vec<u16> = glyph.encode_utf16().collect();
        let mut rc_g = RECT {
            left: r.left + 8,
            top: cy - d / 2,
            right: r.left + 8 + d,
            bottom: cy + d / 2,
        };
        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, COLORREF(0x00FF_FFFF));
        let old_font = SelectObject(hdc, ui_font());
        let _ = DrawTextW(
            hdc,
            &mut g,
            &mut rc_g,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let mut rc = RECT {
            left: r.left + 30,
            top: r.top,
            right: r.right - 6,
            bottom: r.bottom,
        };
        let _ = SetTextColor(hdc, fg);
        let _ = DrawTextW(
            hdc,
            &mut text,
            &mut rc,
            DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let _ = SelectObject(hdc, old_font);
        return;
    }
    let mut rc = di.rcItem;
    let _ = SetBkMode(hdc, TRANSPARENT);
    let _ = SetTextColor(hdc, fg);
    let old = SelectObject(hdc, ui_font());
    let _ = DrawTextW(
        hdc,
        &mut text,
        &mut rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    let _ = SelectObject(hdc, old);
}

unsafe extern "system" fn find_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    refdata: usize,
) -> LRESULT {
    if msg == WM_CHAR && wparam.0 == 13 {
        if let Some(app) = app_mut(HWND(refdata as *mut c_void)) {
            app.find_step(true);
        }
        return LRESULT(0);
    }
    if msg == WM_KEYDOWN && wparam.0 == 27 {
        if let Some(app) = app_mut(HWND(refdata as *mut c_void)) {
            app.hide_find();
        }
        return LRESULT(0);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

// ---------------------------------------------------------------------------
// Подтверждение загрузки (вызывается из обработчика DownloadStarting)
// ---------------------------------------------------------------------------

/// Возвращает путь сохранения или `None` — отмена.
pub fn confirm_download(url: &str, suggested: &str) -> Option<String> {
    let s = match settings::global().read() {
        Ok(g) => g.clone(),
        Err(e) => e.into_inner().clone(),
    };
    let _ = url;
    if !s.ask_before_download {
        let folder = if !s.download_folder.trim().is_empty() {
            PathBuf::from(s.download_folder.trim())
        } else {
            Path::new(suggested)
                .parent()
                .map(|p| p.to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(default_downloads)
        };
        let _ = std::fs::create_dir_all(&folder);
        let target = download_target(&folder, suggested);
        return Some(target.to_string_lossy().to_string());
    }
    let owner = main_hwnd().unwrap_or_else(null_hwnd);
    let initial = if suggested.is_empty() {
        default_downloads()
            .join("download")
            .to_string_lossy()
            .to_string()
    } else {
        suggested.to_string()
    };
    pick_file(
        owner,
        true,
        "Сохранить файл",
        "Все файлы (*.*)\0*.*\0\0",
        &initial,
    )
    .map(|p| p.to_string_lossy().to_string())
}

// ---------------------------------------------------------------------------
// Диалог «Настройки»
// ---------------------------------------------------------------------------

struct SettingsState {
    outcome: Rc<RefCell<Option<Settings>>>,
    base: Settings,
    store: Rc<RefCell<Store>>,
    data_path: PathBuf,
    home: HWND,
    search: HWND,
    engine: HWND,
    folder: HWND,
    minutes: HWND,
    theme: HWND,
    darkpage: HWND,
    accent: HWND,
    list_url: HWND,
    list_hwnd: HWND,
    ua: HWND,
    complexity: HWND,
    wallpaper: HWND,
    checks: Vec<(u16, HWND)>,
    hotkeys: [HWND; 9],
    lists: Vec<FilterList>,
}

impl SettingsState {
    fn build_controls(&mut self, dlg: HWND) {
        let r = client_rect(dlg);
        let cw = r.right;
        let _ = cw;

        let lbl = |x: i32, y: i32, w: i32, text: &str| {
            ctrl(
                dlg,
                w!("STATIC"),
                0,
                text,
                Default::default(),
                Default::default(),
                x,
                y,
                w,
                20,
                true,
            )
        };

        lbl(16, 14, 220, "Домашняя страница:");
        self.home = ctrl(
            dlg,
            w!("EDIT"),
            ID_SET_HOME,
            "",
            WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            WS_EX_CLIENTEDGE,
            244,
            12,
            544,
            22,
            true,
        );
        lbl(16, 42, 220, "Поиск ({q}):");
        self.engine = ctrl(
            dlg,
            w!("COMBOBOX"),
            ID_SET_ENGINE,
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            Default::default(),
            244,
            40,
            190,
            220,
            true,
        );
        for name in SEARCH_ENGINE_NAMES {
            combo_add(self.engine, name);
        }
        self.search = ctrl(
            dlg,
            w!("EDIT"),
            ID_SET_SEARCH,
            "",
            WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            WS_EX_CLIENTEDGE,
            440,
            40,
            348,
            22,
            true,
        );

        lbl(530, 70, 96, "Режим:");
        self.complexity = ctrl(
            dlg,
            w!("COMBOBOX"),
            ID_SET_COMPLEXITY,
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            Default::default(),
            630,
            68,
            158,
            220,
            true,
        );
        combo_add(self.complexity, "Простой");
        combo_add(self.complexity, "Обычный");
        combo_add(self.complexity, "Продвинутый");

        lbl(16, 70, 220, "Тема окна:");
        self.theme = ctrl(
            dlg,
            w!("COMBOBOX"),
            ID_SET_THEME,
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            Default::default(),
            244,
            68,
            280,
            220,
            true,
        );
        for p in THEME_PRESETS {
            combo_add(self.theme, p.name);
        }

        lbl(16, 98, 220, "Тёмный режим страниц:");
        self.darkpage = ctrl(
            dlg,
            w!("COMBOBOX"),
            ID_SET_DARKPAGE,
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            Default::default(),
            244,
            96,
            280,
            220,
            true,
        );
        combo_add(self.darkpage, "Выкл.");
        combo_add(self.darkpage, "Системный");
        combo_add(self.darkpage, "Тёмный всегда");

        lbl(16, 126, 220, "Цвет акцента (статус-бар):");
        self.accent = ctrl(
            dlg,
            w!("COMBOBOX"),
            ID_SET_ACCENT,
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            Default::default(),
            244,
            124,
            280,
            220,
            true,
        );
        for c in ACCENT_PALETTE {
            combo_add(self.accent, c);
        }

        let mk_check = |id: u16, y: i32, text: &str, state: &mut Self| {
            let h = ctrl(
                dlg,
                w!("BUTTON"),
                id,
                text,
                WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
                Default::default(),
                16,
                y,
                420,
                20,
                true,
            );
            state.checks.push((id, h));
        };
        mk_check(ID_SET_ADBLOCK, 156, "Блокировка рекламы", self);
        mk_check(ID_SET_GPU, 178, "Аппаратное ускорение (диагностика)", self);
        mk_check(ID_SET_SUSPEND, 200, "Приостанавливать фоновые вкладки", self);
        mk_check(ID_SET_UNLOAD, 222, "Выгружать неактивные вкладки", self);
        // «через N минут» — левее, чтобы правая колонка (UA/DevTools/куки/расширения) свободно стояла.
        lbl(244, 222, 44, "через");
        self.minutes = ctrl(
            dlg,
            w!("EDIT"),
            ID_SET_MINUTES,
            "30",
            WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            WS_EX_CLIENTEDGE,
            290,
            220,
            50,
            22,
            true,
        );
        lbl(344, 222, 60, "минут");
        mk_check(ID_SET_ASKDL, 244, "Спрашивать перед каждой загрузкой", self);
        mk_check(ID_SET_EXT, 266, "Подтверждать внешние протоколы", self);
        mk_check(ID_SET_RESTORE, 288, "Восстанавливать вкладки при запуске", self);

        // Правая колонка v1.2: User-Agent, DevTools, куки, расширения.
        lbl(448, 156, 336, "User-Agent (пусто — стандартный)");
        self.ua = ctrl(
            dlg,
            w!("EDIT"),
            ID_SET_UA,
            "",
            WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            WS_EX_CLIENTEDGE,
            448,
            178,
            336,
            22,
            true,
        );
        // Чеки правой колонки — отдельное замыкание: mk_check всегда x=16.
        let mk_right = |id: u16, y: i32, text: &str, state: &mut Self| {
            let h = ctrl(
                dlg,
                w!("BUTTON"),
                id,
                text,
                WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
                Default::default(),
                448,
                y,
                336,
                20,
                true,
            );
            state.checks.push((id, h));
        };
        mk_right(ID_SET_DEVTOOLS, 206, "Разрешить DevTools (F12)", self);
        mk_right(ID_SET_EXTON, 230, "Загружать расширения из папки", self);
        ctrl(
            dlg,
            w!("BUTTON"),
            ID_SET_EXPOPEN,
            "Открыть папку расширений",
            WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            Default::default(),
            448,
            256,
            336,
            25,
            true,
        );
        mk_right(ID_SET_UI_LARGE, 290, "Крупный интерфейс (после перезапуска)", self);

        lbl(16, 294, 220, "Папка загрузок:");
        self.folder = ctrl(
            dlg,
            w!("EDIT"),
            ID_SET_FOLDER,
            "",
            WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            WS_EX_CLIENTEDGE,
            244,
            292,
            544,
            22,
            true,
        );
        lbl(244, 318, 544, "пусто — папка «Загрузки» пользователя");

        // Обои новой вкладки (правая колонка, под чеками).
        lbl(448, 344, 142, "Обои новой вкладки:");
        self.wallpaper = ctrl(
            dlg,
            w!("COMBOBOX"),
            ID_SET_WALLPAPER,
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            Default::default(),
            594,
            340,
            190,
            240,
            true,
        );
        for (_, name) in NTP_WALLPAPERS {
            combo_add(self.wallpaper, name);
        }

        // Панель инструментов
        ctrl(
            dlg,
            w!("BUTTON"),
            0,
            "Кнопки панели инструментов",
            WINDOW_STYLE(BS_GROUPBOX as u32),
            Default::default(),
            16,
            368,
            772,
            86,
            true,
        );
        const TB: [&str; 13] = [
            "Назад",
            "Вперёд",
            "Обновить",
            "Домой",
            "Новая вкл.",
            "Закрыть вкл.",
            "☆ Закладка",
            "Поиск",
            "Масштаб",
            "Загрузки",
            "История",
            "Закладки",
            "Настройки",
        ];
        for (i, name) in TB.iter().enumerate() {
            let id = ID_SET_TB_BASE + i as u16;
            let x = 28 + (i % 7) as i32 * 108;
            let y = 390 + (i / 7) as i32 * 24;
            let h = ctrl(
                dlg,
                w!("BUTTON"),
                id,
                name,
                WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
                Default::default(),
                x,
                y,
                104,
                20,
                true,
            );
            self.checks.push((id, h));
        }

        // Горячие клавиши (9 строк: 5 слева + 4 справа)
        ctrl(
            dlg,
            w!("BUTTON"),
            0,
            "Горячие клавиши",
            WINDOW_STYLE(BS_GROUPBOX as u32),
            Default::default(),
            16,
            462,
            772,
            140,
            true,
        );
        const HK: [&str; 9] = [
            "Новая вкладка",
            "Закрыть вкладку",
            "Обновить",
            "Адрес",
            "Найти на странице",
            "Масштаб +",
            "Масштаб −",
            "Масштаб 0",
            "Смена поисковика",
        ];
        for (i, name) in HK.iter().enumerate() {
            let col = (i / 5) as i32;
            let row = (i % 5) as i32;
            let x_lbl = 28 + col * 372;
            let x_ed = x_lbl + 148;
            let y = 484 + row * 24;
            lbl(x_lbl, y + 2, 144, name);
            let ed = ctrl(
                dlg,
                w!("EDIT"),
                ID_SET_HK_BASE + (i as u16) * 2 + 1,
                "",
                WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                WS_EX_CLIENTEDGE,
                x_ed,
                y,
                210,
                22,
                true,
            );
            self.hotkeys[i] = ed;
        }

        // Списки фильтров (сдвинуты на 24 px из-за 9-й строки горячих клавиш)
        ctrl(
            dlg,
            w!("BUTTON"),
            0,
            "Списки фильтров (только HTTPS-адреса)",
            WINDOW_STYLE(BS_GROUPBOX as u32),
            Default::default(),
            16,
            610,
            772,
            148,
            true,
        );
        self.list_url = ctrl(
            dlg,
            w!("EDIT"),
            ID_SET_FL_URL,
            "",
            WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            WS_EX_CLIENTEDGE,
            28,
            632,
            744,
            22,
            true,
        );
        self.list_hwnd = ctrl(
            dlg,
            w!("LISTBOX"),
            ID_SET_FL_LIST,
            "",
            WS_TABSTOP
                | WS_VSCROLL
                | WS_HSCROLL
                | WS_BORDER
                | WINDOW_STYLE(LBS_NOTIFY as u32)
                | WINDOW_STYLE(LBS_NOINTEGRALHEIGHT as u32),
            Default::default(),
            28,
            658,
            744,
            62,
            true,
        );
        let mk_btn = |id: u16, x: i32, text: &str| {
            ctrl(
                dlg,
                w!("BUTTON"),
                id,
                text,
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                x,
                724,
                108,
                24,
                true,
            )
        };
        mk_btn(ID_SET_FL_ADD, 28, "Добавить");
        mk_btn(ID_SET_FL_TOGGLE, 144, "Вкл/Выкл");
        mk_btn(ID_SET_FL_UPDATE, 260, "Обновить");
        mk_btn(ID_SET_FL_UPDALL, 376, "Обновить все");
        mk_btn(ID_SET_FL_DEL, 492, "Удалить");

        // Нижние кнопки
        let bottom = r.bottom - 36;
        let mk_cmd = |id: u16, x: i32, w: i32, text: &str| {
            ctrl(
                dlg,
                w!("BUTTON"),
                id,
                text,
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                x,
                bottom,
                w,
                26,
                true,
            )
        };
        mk_cmd(ID_SET_OK, 16, 120, "Сохранить");
        mk_cmd(ID_SET_RESET, 142, 110, "Сбросить");
        mk_cmd(ID_SET_EXPORT, 258, 120, "Экспорт…");
        mk_cmd(ID_SET_IMPORT, 384, 120, "Импорт…");
        mk_cmd(ID_SET_CANCEL, 510, 110, "Отмена");

        // Начальное заполнение из текущих настроек.
        let base = self.base.clone();
        self.fill(&base);
    }

    fn reload_lists(&mut self) {
        let lists = self.store.borrow().list_filter_lists().unwrap_or_default();
        lb_reset(self.list_hwnd);
        for l in &lists {
            let line = format!(
                "{} — {}{}{}",
                l.name,
                l.url,
                if l.enabled { "  [вкл]" } else { "  [выкл]" },
                if l.updated_at.is_empty() {
                    String::new()
                } else {
                    format!("  ·  обновлён: {}", l.updated_at)
                }
            );
            lb_add(self.list_hwnd, &line);
        }
        self.lists = lists;
    }

    fn fill(&mut self, s: &Settings) {
        // Служебный адрес новой вкладки в поле не показываем — пустое значит «Стриж».
        let home_text = if s.home_page.starts_with(settings::NEWTAB_URL) {
            String::new()
        } else {
            s.home_page.clone()
        };
        set_text(self.home, &home_text);
        set_text(self.search, &s.search_template);
        let eng = SEARCH_PRESETS
            .iter()
            .position(|p| *p == s.search_template.as_str())
            .unwrap_or(SEARCH_PRESETS.len());
        combo_select(self.engine, eng);
        set_text(self.folder, &s.download_folder);
        set_text(self.minutes, &s.unload_after_minutes.to_string());
        set_text(self.ua, &s.user_agent);
        // Тема: сначала ищем точное совпадение пресета (режим+акцент+фон),
        // иначе — по режиму окна (пользовательские акцент/фон сохраняются).
        let preset = THEME_PRESETS.iter().position(|p| {
            p.theme == s.theme
                && p.accent.eq_ignore_ascii_case(&s.accent_color)
                && p.page_bg == s.page_bg.as_str()
        });
        let theme_idx = preset.unwrap_or(match s.theme {
            ThemeMode::System => 0,
            ThemeMode::Light => 1,
            ThemeMode::Dark => 2,
        });
        combo_select(self.theme, theme_idx);
        combo_select(
            self.complexity,
            match s.complexity {
                ComplexityMode::Simple => 0,
                ComplexityMode::Normal => 1,
                ComplexityMode::Advanced => 2,
            },
        );
        combo_select(
            self.darkpage,
            match s.dark_mode {
                DarkMode::Off => 0,
                DarkMode::System => 1,
                DarkMode::Always => 2,
            },
        );
        combo_select(
            self.wallpaper,
            NTP_WALLPAPERS
                .iter()
                .position(|(id, _)| *id == s.ntp_wallpaper.as_str())
                .unwrap_or(1),
        );
        unsafe {
            SendMessageW(self.accent, CB_RESETCONTENT, None, None);
        }
        for c in ACCENT_PALETTE {
            combo_add(self.accent, c);
        }
        let mut idx = ACCENT_PALETTE
            .iter()
            .position(|p| p.eq_ignore_ascii_case(&s.accent_color));
        if idx.is_none() {
            combo_add(self.accent, &s.accent_color);
            idx = Some(ACCENT_PALETTE.len());
        }
        combo_select(self.accent, idx.unwrap_or(0));

        for (id, h) in &self.checks {
            let on = match *id {
                ID_SET_ADBLOCK => s.adblock_enabled,
                ID_SET_GPU => s.hardware_acceleration,
                ID_SET_SUSPEND => s.suspend_inactive_tabs,
                ID_SET_UNLOAD => s.unload_inactive_tabs,
                ID_SET_ASKDL => s.ask_before_download,
                ID_SET_EXT => s.confirm_external_protocols,
                ID_SET_DEVTOOLS => s.devtools_enabled,
                ID_SET_EXTON => s.load_extensions,
                ID_SET_UI_LARGE => s.ui_large,
                ID_SET_RESTORE => s.restore_tabs,
                430 => s.toolbar.back,
                431 => s.toolbar.forward,
                432 => s.toolbar.reload,
                433 => s.toolbar.home,
                434 => s.toolbar.new_tab,
                435 => s.toolbar.close_tab,
                436 => s.toolbar.bookmark,
                437 => s.toolbar.find,
                438 => s.toolbar.zoom,
                439 => s.toolbar.downloads,
                440 => s.toolbar.history,
                441 => s.toolbar.bookmarks,
                442 => s.toolbar.settings,
                _ => false,
            };
            set_check(*h, on);
        }

        let hk: [&String; 9] = [
            &s.hotkeys.new_tab,
            &s.hotkeys.close_tab,
            &s.hotkeys.reload,
            &s.hotkeys.address,
            &s.hotkeys.find,
            &s.hotkeys.zoom_in,
            &s.hotkeys.zoom_out,
            &s.hotkeys.zoom_reset,
            &s.hotkeys.cycle_engine,
        ];
        for (i, h) in self.hotkeys.iter().enumerate() {
            set_text(*h, hk[i]);
        }
        self.reload_lists();
    }

    fn build(&self, dlg: HWND) -> Option<Settings> {
        let mut s = self.base.clone();
        let home_text = get_text(self.home);
        s.home_page = if home_text.trim().is_empty() {
            settings::NEWTAB_URL.to_string()
        } else {
            home_text
        };
        s.search_template = match combo_sel(self.engine) {
            Some(i) if i < SEARCH_PRESETS.len() => SEARCH_PRESETS[i].to_string(),
            _ => get_text(self.search),
        };
        s.download_folder = get_text(self.folder);
        s.user_agent = get_text(self.ua);
        s.unload_after_minutes = get_text(self.minutes).trim().parse().unwrap_or(30);
        // Пресеты «Сепия/Ночь/Терминал» задают режим+акцент+фон целиком;
        // базовые (Системная/Светлая/Тёмная) меняют только режим и фон,
        // пользовательский акцент при этом не сбрасывается.
        match combo_sel(self.theme) {
            Some(i) if i >= 3 => {
                let p = &THEME_PRESETS[i];
                s.theme = p.theme.clone();
                s.accent_color = p.accent.to_string();
                s.page_bg = p.page_bg.to_string();
            }
            Some(1) => {
                s.theme = ThemeMode::Light;
                s.page_bg = String::new();
            }
            Some(2) => {
                s.theme = ThemeMode::Dark;
                s.page_bg = String::new();
            }
            _ => {
                s.theme = ThemeMode::System;
                s.page_bg = String::new();
            }
        }
        s.dark_mode = match combo_sel(self.darkpage) {
            Some(2) => DarkMode::Always,
            Some(1) => DarkMode::System,
            _ => DarkMode::Off,
        };
        if let Some(i) = combo_sel(self.accent) {
            let t = combo_text(self.accent, i);
            if !t.is_empty() {
                s.accent_color = t;
            }
        }
        s.complexity = match combo_sel(self.complexity) {
            Some(0) => ComplexityMode::Simple,
            Some(2) => ComplexityMode::Advanced,
            _ => ComplexityMode::Normal,
        };
        if let Some(i) = combo_sel(self.wallpaper) {
            if let Some((id, _)) = NTP_WALLPAPERS.get(i) {
                s.ntp_wallpaper = id.to_string();
            }
        }
        for (id, h) in &self.checks {
            let on = get_check(*h);
            match *id {
                ID_SET_ADBLOCK => s.adblock_enabled = on,
                ID_SET_GPU => s.hardware_acceleration = on,
                ID_SET_SUSPEND => s.suspend_inactive_tabs = on,
                ID_SET_UNLOAD => s.unload_inactive_tabs = on,
                ID_SET_ASKDL => s.ask_before_download = on,
                ID_SET_EXT => s.confirm_external_protocols = on,
                ID_SET_DEVTOOLS => s.devtools_enabled = on,
                ID_SET_EXTON => s.load_extensions = on,
                ID_SET_UI_LARGE => s.ui_large = on,
                ID_SET_RESTORE => s.restore_tabs = on,
                430 => s.toolbar.back = on,
                431 => s.toolbar.forward = on,
                432 => s.toolbar.reload = on,
                433 => s.toolbar.home = on,
                434 => s.toolbar.new_tab = on,
                435 => s.toolbar.close_tab = on,
                436 => s.toolbar.bookmark = on,
                437 => s.toolbar.find = on,
                438 => s.toolbar.zoom = on,
                439 => s.toolbar.downloads = on,
                440 => s.toolbar.history = on,
                441 => s.toolbar.bookmarks = on,
                442 => s.toolbar.settings = on,
                _ => {}
            }
        }
        s.hotkeys.new_tab = get_text(self.hotkeys[0]);
        s.hotkeys.close_tab = get_text(self.hotkeys[1]);
        s.hotkeys.reload = get_text(self.hotkeys[2]);
        s.hotkeys.address = get_text(self.hotkeys[3]);
        s.hotkeys.find = get_text(self.hotkeys[4]);
        s.hotkeys.zoom_in = get_text(self.hotkeys[5]);
        s.hotkeys.zoom_out = get_text(self.hotkeys[6]);
        s.hotkeys.zoom_reset = get_text(self.hotkeys[7]);
        s.hotkeys.cycle_engine = get_text(self.hotkeys[8]);

        let names = [
            "новая вкладка",
            "закрыть вкладку",
            "обновить",
            "адрес",
            "поиск",
            "масштаб +",
            "масштаб −",
            "масштаб 0",
            "смена поисковика",
        ];
        let specs = [
            s.hotkeys.new_tab.as_str(),
            s.hotkeys.close_tab.as_str(),
            s.hotkeys.reload.as_str(),
            s.hotkeys.address.as_str(),
            s.hotkeys.find.as_str(),
            s.hotkeys.zoom_in.as_str(),
            s.hotkeys.zoom_out.as_str(),
            s.hotkeys.zoom_reset.as_str(),
            s.hotkeys.cycle_engine.as_str(),
        ];
        for (name, spec) in names.iter().zip(specs.iter()) {
            if hotkeys::parse(spec).is_none() {
                msgbox(
                    dlg,
                    &format!(
                        "Неверная горячая клавиша ({name}): «{spec}».\n\nПримеры: Ctrl+T, Ctrl+Shift+W, Alt+Left, F5, Ctrl+Plus."
                    ),
                );
                return None;
            }
        }
        Some(s.migrated())
    }

    fn add_list(&mut self, dlg: HWND) {
        let url = get_text(self.list_url).trim().to_string();
        if !url.starts_with("https://") {
            msgbox(dlg, "Укажите официальный адрес списка по HTTPS (https://…).");
            return;
        }
        let host = url::Url::parse(&url)
            .ok()
            .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()));
        let Some(host) = host else {
            msgbox(dlg, "Некорректный URL.");
            return;
        };
        if let Err(e) = self.store.borrow().upsert_filter_list(&host, &url, true, "") {
            msgbox(dlg, &format!("Не удалось добавить: {e}"));
            return;
        }
        set_text(self.list_url, "");
        self.reload_lists();
    }

    fn toggle_list(&mut self, dlg: HWND) {
        let Some(i) = lb_sel(self.list_hwnd) else {
            msgbox(dlg, "Выберите список в списке.");
            return;
        };
        if let Some(l) = self.lists.get(i) {
            let _ = self.store.borrow().set_filter_enabled(l.id, !l.enabled);
        }
        self.reload_lists();
    }

    fn delete_list(&mut self, dlg: HWND) {
        let Some(i) = lb_sel(self.list_hwnd) else {
            msgbox(dlg, "Выберите список в списке.");
            return;
        };
        let res = unsafe {
            MessageBoxW(
                Some(dlg),
                w!("Удалить выбранный список фильтров?"),
                w!("Подтверждение"),
                MB_YESNO | MB_ICONQUESTION,
            )
        };
        if res != IDYES {
            return;
        }
        if let Some(l) = self.lists.get(i) {
            let _ = self.store.borrow().delete_filter_list(l.id);
        }
        self.reload_lists();
    }

    fn update_sel(&self, dlg: HWND) {
        let Some(i) = lb_sel(self.list_hwnd) else {
            msgbox(dlg, "Выберите список в списке.");
            return;
        };
        let Some(l) = self.lists.get(i).cloned() else {
            return;
        };
        spawn_list_update(self.data_path.clone(), l.id, l.url);
    }

    fn update_all(&self) {
        spawn_filter_update(self.data_path.clone());
    }
}

fn spawn_list_update(path: PathBuf, id: i64, url: String) {
    std::thread::spawn(move || {
        if let Ok(s2) = Store::open(&path) {
            let out = filters::update_list(&s2, id, &url);
            if let Some(h) = main_hwnd() {
                unsafe {
                    let _ = PostMessageW(
                        Some(h),
                        WM_FILTERS_UPDATED,
                        WPARAM(if out.ok { 1 } else { 0 }),
                        LPARAM(0),
                    );
                }
            }
        }
    });
}

fn spawn_filter_update(path: PathBuf) {
    std::thread::spawn(move || {
        if let Ok(s2) = Store::open(&path) {
            let (tx, rx) = std::sync::mpsc::channel();
            filters::update_all_enabled(s2, tx);
            let mut ok = 0usize;
            let mut ok_bytes = 0usize;
            let mut errors: Vec<String> = Vec::new();
            while let Ok(o) = rx.try_recv() {
                if o.ok {
                    ok += 1;
                    ok_bytes += o.bytes;
                } else {
                    errors.push(format!("{} — {}", o.url, o.message));
                }
            }

            if let Some(h) = main_hwnd() {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_FILTERS_UPDATED, WPARAM(ok), LPARAM(ok_bytes as isize));
                }
            }
            if !errors.is_empty() {
                unsafe {
                    let _ = MessageBoxW(
                        None,
                        &HSTRING::from(format!(
                            "Не обновились:\n\n{}",
                            errors.join("\n")
                        )),
                        w!("Обновление фильтров"),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
        }
    });
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let state = cs.lpCreateParams as *mut SettingsState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            (*state).build_controls(hwnd);
            apply_dark_to_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p == 0 {
                return LRESULT(0);
            }
            let state = &mut *(p as *mut SettingsState);
            match id {
                ID_SET_ENGINE => {
                    // Смена поисковика подставляет его шаблон в поле ниже.
                    if let Some(i) = combo_sel(state.engine) {
                        if let Some(p) = SEARCH_PRESETS.get(i) {
                            set_text(state.search, p);
                        }
                    }
                }
                ID_SET_OK => {
                    if let Some(s) = state.build(hwnd) {
                        *state.outcome.borrow_mut() = Some(s);
                        let _ = DestroyWindow(hwnd);
                    }
                }
                ID_SET_RESET => {
                    let d = Settings::default();
                    state.base = d.clone();
                    state.fill(&d);
                }
                ID_SET_EXPORT => {
                    if let Some(s) = state.build(hwnd) {
                        let json = s.to_json().unwrap_or_default();
                        if let Some(path) = pick_file(
                            hwnd,
                            true,
                            "Экспорт настроек",
                            "JSON (*.json)\0*.json\0\0",
                            "strizh-settings.json",
                        ) {
                            match std::fs::write(&path, json) {
                                Ok(()) => msgbox(hwnd, "Настройки экспортированы."),
                                Err(e) => msgbox(hwnd, &format!("Ошибка записи: {e}")),
                            }
                        }
                    }
                }
                ID_SET_IMPORT => {
                    if let Some(path) = pick_file(
                        hwnd,
                        false,
                        "Импорт настроек",
                        "JSON (*.json)\0*.json\0\0",
                        "",
                    ) {
                        let result = std::fs::read_to_string(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|t| Settings::from_json(&t).map_err(|e| e.to_string()));
                        match result {
                            Ok(s) => {
                                state.base = s.clone();
                                state.fill(&s);
                            }
                            Err(e) => msgbox(hwnd, &format!("Не удалось импортировать: {e}")),
                        }
                    }
                }
                ID_SET_CANCEL => {
                    let _ = DestroyWindow(hwnd);
                }
                ID_SET_EXPOPEN => open_extensions_folder(hwnd),
                ID_SET_FL_ADD => state.add_list(hwnd),
                ID_SET_FL_TOGGLE => state.toggle_list(hwnd),
                ID_SET_FL_UPDATE => state.update_sel(hwnd),
                ID_SET_FL_UPDALL => state.update_all(),
                ID_SET_FL_DEL => state.delete_list(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p != 0 {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(p as *mut SettingsState));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn show_settings_dialog(
    owner: HWND,
    base: &Settings,
    store: Rc<RefCell<Store>>,
    data_path: PathBuf,
) -> Option<Settings> {
    register_class(w!("StrizhSettings"), Some(settings_wnd_proc));
    let outcome: Rc<RefCell<Option<Settings>>> = Rc::new(RefCell::new(None));
    let state = Box::new(SettingsState {
        outcome: outcome.clone(),
        base: base.clone(),
        store,
        data_path,
        home: null_hwnd(),
        search: null_hwnd(),
        engine: null_hwnd(),
        folder: null_hwnd(),
        minutes: null_hwnd(),
        theme: null_hwnd(),
        darkpage: null_hwnd(),
        accent: null_hwnd(),
        list_url: null_hwnd(),
        list_hwnd: null_hwnd(),
        ua: null_hwnd(),
        complexity: null_hwnd(),
        wallpaper: null_hwnd(),
        checks: Vec::new(),
        hotkeys: [null_hwnd(); 9],
        lists: Vec::new(),
    });
    let ptr = Box::into_raw(state);
    let Some(dlg) = create_dialog(
        owner,
        w!("StrizhSettings"),
        w!("Настройки — Стриж"),
        820,
        824,
        ptr as *mut c_void,
    ) else {
        unsafe {
            drop(Box::from_raw(ptr));
        }
        return None;
    };
    run_modal(owner, dlg);
    let r = outcome.borrow_mut().take();
    r
}

// ---------------------------------------------------------------------------
// Диалог «Закладки»
// ---------------------------------------------------------------------------

struct BookmarksState {
    outcome: Rc<RefCell<Option<String>>>,
    store: Rc<RefCell<Store>>,
    entries: Vec<Bookmark>,
    list: HWND,
}

impl BookmarksState {
    fn reload(&mut self) {
        self.entries = self.store.borrow().list_bookmarks().unwrap_or_default();
        lb_reset(self.list);
        for b in &self.entries {
            let line = if b.title.is_empty() {
                b.url.clone()
            } else {
                format!("{} — {}", b.title, b.url)
            };
            lb_add(self.list, &line);
        }
    }

    fn open(&mut self, dlg: HWND) {
        let Some(i) = lb_sel(self.list) else {
            return;
        };
        if let Some(b) = self.entries.get(i) {
            *self.outcome.borrow_mut() = Some(b.url.clone());
            unsafe { let _ = DestroyWindow(dlg); }
        }
    }

    fn delete(&mut self, dlg: HWND) {
        let Some(i) = lb_sel(self.list) else {
            msgbox(dlg, "Выберите закладку.");
            return;
        };
        if let Some(b) = self.entries.get(i) {
            let _ = self.store.borrow().delete_bookmark(b.id);
        }
        self.reload();
    }
}

unsafe extern "system" fn bookmarks_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let state = cs.lpCreateParams as *mut BookmarksState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            let r = client_rect(hwnd);
            (*state).list = ctrl(
                hwnd,
                w!("LISTBOX"),
                ID_BM_LIST,
                "",
                WS_TABSTOP
                    | WS_VSCROLL
                    | WS_HSCROLL
                    | WS_BORDER
                    | WINDOW_STYLE(LBS_NOTIFY as u32)
                    | WINDOW_STYLE(LBS_NOINTEGRALHEIGHT as u32),
                Default::default(),
                12,
                12,
                r.right - 24,
                r.bottom - 70,
                true,
            );
            let by = r.bottom - 38;
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_BM_OPEN,
                "Открыть",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                12,
                by,
                110,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_BM_DEL,
                "Удалить",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                130,
                by,
                110,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_BM_CLOSE,
                "Закрыть",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                r.right - 122,
                by,
                110,
                26,
                true,
            );
            (*state).reload();
            apply_dark_to_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p == 0 {
                return LRESULT(0);
            }
            let state = &mut *(p as *mut BookmarksState);
            match id {
                ID_BM_OPEN => state.open(hwnd),
                ID_BM_DEL => state.delete(hwnd),
                ID_BM_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                }
                ID_BM_LIST if code == LBN_DBLCLK as u16 => state.open(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p != 0 {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(p as *mut BookmarksState));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn show_bookmarks_dialog(owner: HWND, store: Rc<RefCell<Store>>) -> Option<String> {
    register_class(w!("StrizhBookmarks"), Some(bookmarks_wnd_proc));
    let outcome: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let state = Box::new(BookmarksState {
        outcome: outcome.clone(),
        store,
        entries: Vec::new(),
        list: null_hwnd(),
    });
    let ptr = Box::into_raw(state);
    let Some(dlg) = create_dialog(
        owner,
        w!("StrizhBookmarks"),
        w!("Закладки — Стриж"),
        680,
        440,
        ptr as *mut c_void,
    ) else {
        unsafe {
            drop(Box::from_raw(ptr));
        }
        return None;
    };
    run_modal(owner, dlg);
    let r = outcome.borrow_mut().take();
    r
}

// ---------------------------------------------------------------------------
// Диалог «История»
// ---------------------------------------------------------------------------

struct HistoryState {
    outcome: Rc<RefCell<Option<String>>>,
    store: Rc<RefCell<Store>>,
    entries: Vec<HistoryEntry>,
    list: HWND,
}

impl HistoryState {
    fn reload(&mut self) {
        self.entries = self.store.borrow().list_history(500).unwrap_or_default();
        lb_reset(self.list);
        for h in &self.entries {
            let line = if h.title.is_empty() {
                format!("{}  ·  {}", h.visited_at, h.url)
            } else {
                format!("{}  ·  {}  —  {}", h.visited_at, h.title, h.url)
            };
            lb_add(self.list, &line);
        }
    }

    fn open(&mut self, dlg: HWND) {
        let Some(i) = lb_sel(self.list) else {
            return;
        };
        if let Some(h) = self.entries.get(i) {
            *self.outcome.borrow_mut() = Some(h.url.clone());
            unsafe { let _ = DestroyWindow(dlg); }
        }
    }

    fn clear(&mut self, dlg: HWND) {
        let res = unsafe {
            MessageBoxW(
                Some(dlg),
                w!("Очистить всю историю просмотра?"),
                w!("Подтверждение"),
                MB_YESNO | MB_ICONQUESTION,
            )
        };
        if res == IDYES {
            let _ = self.store.borrow().clear_history();
            self.reload();
        }
    }
}

unsafe extern "system" fn history_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let state = cs.lpCreateParams as *mut HistoryState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            let r = client_rect(hwnd);
            (*state).list = ctrl(
                hwnd,
                w!("LISTBOX"),
                ID_HI_LIST,
                "",
                WS_TABSTOP
                    | WS_VSCROLL
                    | WS_HSCROLL
                    | WS_BORDER
                    | WINDOW_STYLE(LBS_NOTIFY as u32)
                    | WINDOW_STYLE(LBS_NOINTEGRALHEIGHT as u32),
                Default::default(),
                12,
                12,
                r.right - 24,
                r.bottom - 70,
                true,
            );
            let by = r.bottom - 38;
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_HI_OPEN,
                "Открыть",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                12,
                by,
                110,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_HI_CLEAR,
                "Очистить",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                130,
                by,
                110,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_HI_CLOSE,
                "Закрыть",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                r.right - 122,
                by,
                110,
                26,
                true,
            );
            (*state).reload();
            apply_dark_to_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p == 0 {
                return LRESULT(0);
            }
            let state = &mut *(p as *mut HistoryState);
            match id {
                ID_HI_OPEN => state.open(hwnd),
                ID_HI_CLEAR => state.clear(hwnd),
                ID_HI_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                }
                ID_HI_LIST if code == LBN_DBLCLK as u16 => state.open(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p != 0 {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(p as *mut HistoryState));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn show_history_dialog(owner: HWND, store: Rc<RefCell<Store>>) -> Option<String> {
    register_class(w!("StrizhHistory"), Some(history_wnd_proc));
    let outcome: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let state = Box::new(HistoryState {
        outcome: outcome.clone(),
        store,
        entries: Vec::new(),
        list: null_hwnd(),
    });
    let ptr = Box::into_raw(state);
    let Some(dlg) = create_dialog(
        owner,
        w!("StrizhHistory"),
        w!("История — Стриж"),
        700,
        460,
        ptr as *mut c_void,
    ) else {
        unsafe {
            drop(Box::from_raw(ptr));
        }
        return None;
    };
    run_modal(owner, dlg);
    let r = outcome.borrow_mut().take();
    r
}

// ---------------------------------------------------------------------------
// Диалог «Загрузки»
// ---------------------------------------------------------------------------

struct DownloadsState {
    entries: Vec<DownloadEntry>,
    list: HWND,
}

impl DownloadsState {
    fn reload(&mut self, store: &Rc<RefCell<Store>>) {
        self.entries = store.borrow().list_downloads().unwrap_or_default();
        lb_reset(self.list);
        for d in &self.entries {
            let line = if d.url.is_empty() {
                format!("[{}] {}  —  {}", d.status, d.started_at, d.path)
            } else {
                format!("[{}] {}  —  {}  ← {}", d.status, d.started_at, d.path, d.url)
            };
            lb_add(self.list, &line);
        }
    }
}

unsafe extern "system" fn downloads_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let state = cs.lpCreateParams as *mut DownloadsState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            let r = client_rect(hwnd);
            (*state).list = ctrl(
                hwnd,
                w!("LISTBOX"),
                ID_DL_LIST,
                "",
                WS_TABSTOP
                    | WS_VSCROLL
                    | WS_HSCROLL
                    | WS_BORDER
                    | WINDOW_STYLE(LBS_NOTIFY as u32)
                    | WINDOW_STYLE(LBS_NOINTEGRALHEIGHT as u32),
                Default::default(),
                12,
                12,
                r.right - 24,
                r.bottom - 70,
                true,
            );
            let by = r.bottom - 38;
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_DL_OPEN,
                "Открыть файл",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                12,
                by,
                130,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_DL_SHOW,
                "Показать в папке",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                150,
                by,
                150,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_DL_CLOSE,
                "Закрыть",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                r.right - 122,
                by,
                110,
                26,
                true,
            );
            apply_dark_to_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p == 0 {
                return LRESULT(0);
            }
            let state = &mut *(p as *mut DownloadsState);
            let sel = lb_sel(state.list).and_then(|i| state.entries.get(i).map(|d| d.path.clone()));
            match id {
                ID_DL_OPEN => {
                    if let Some(path) = sel {
                        let _ = ShellExecuteW(
                            Some(hwnd),
                            w!("open"),
                            &HSTRING::from(path.as_str()),
                            None::<&PCWSTR>,
                            None::<&PCWSTR>,
                            SW_SHOWNORMAL,
                        );
                    } else {
                        msgbox(hwnd, "Выберите загрузку.");
                    }
                }
                ID_DL_SHOW => {
                    if let Some(path) = sel {
                        let params = format!("/select,\"{path}\"");
                        let _ = ShellExecuteW(
                            Some(hwnd),
                            w!("open"),
                            w!("explorer.exe"),
                            &HSTRING::from(params.as_str()),
                            None::<&PCWSTR>,
                            SW_SHOWNORMAL,
                        );
                    } else {
                        msgbox(hwnd, "Выберите загрузку.");
                    }
                }
                ID_DL_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p != 0 {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(p as *mut DownloadsState));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn show_downloads_dialog(owner: HWND, store: Rc<RefCell<Store>>) {
    register_class(w!("StrizhDownloads"), Some(downloads_wnd_proc));
    let state = Box::new(DownloadsState {
        entries: Vec::new(),
        list: null_hwnd(),
    });
    let ptr = Box::into_raw(state);
    let Some(dlg) = create_dialog(
        owner,
        w!("StrizhDownloads"),
        w!("Загрузки — Стриж"),
        700,
        440,
        ptr as *mut c_void,
    ) else {
        unsafe {
            drop(Box::from_raw(ptr));
        }
        return;
    };
    unsafe {
        let p = GetWindowLongPtrW(dlg, GWLP_USERDATA);
        if p != 0 {
            (*(p as *mut DownloadsState)).reload(&store);
        }
    }
    run_modal(owner, dlg);
}

// ---------------------------------------------------------------------------
// Менеджер куков (v1.2)
// ---------------------------------------------------------------------------

struct CookiesState {
    mgr: ICoreWebView2CookieManager,
    cookies: Vec<ICoreWebView2Cookie>,
    strings: Vec<String>,
    list: HWND,
}

impl CookiesState {
    fn new(mgr: ICoreWebView2CookieManager, cookies: Vec<ICoreWebView2Cookie>) -> Self {
        let strings = cookies.iter().map(cookie_line).collect();
        Self { mgr, cookies, strings, list: null_hwnd() }
    }

    fn refresh(&self) {
        lb_reset(self.list);
        for s in &self.strings {
            lb_add(self.list, s);
        }
    }
}

/// Свойство куки: PWSTR-выход, память под COM-строку освобождаем.
fn cookie_prop(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    unsafe {
        let mut p = PWSTR::null();
        if read(&mut p).is_ok() && !p.is_null() {
            let s = webview2_com::string_from_pcwstr(&PCWSTR(p.0));
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
            s
        } else {
            String::new()
        }
    }
}

/// «имя = значение (≤20 символов) · домен путь»
fn cookie_line(c: &ICoreWebView2Cookie) -> String {
    let name = cookie_prop(|p| unsafe { c.Name(p) });
    let mut value = cookie_prop(|p| unsafe { c.Value(p) });
    let domain = cookie_prop(|p| unsafe { c.Domain(p) });
    let path = cookie_prop(|p| unsafe { c.Path(p) });
    if value.chars().count() > 20 {
        value = format!("{}…", value.chars().take(20).collect::<String>());
    }
    format!("{name} = {value} · {domain}{path}")
}

unsafe extern "system" fn cookies_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let state = cs.lpCreateParams as *mut CookiesState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            let r = client_rect(hwnd);
            (*state).list = ctrl(
                hwnd,
                w!("LISTBOX"),
                ID_CK_LIST,
                "",
                WS_TABSTOP
                    | WS_VSCROLL
                    | WS_HSCROLL
                    | WS_BORDER
                    | WINDOW_STYLE(LBS_NOTIFY as u32)
                    | WINDOW_STYLE(LBS_NOINTEGRALHEIGHT as u32),
                Default::default(),
                12,
                12,
                r.right - 24,
                r.bottom - 70,
                true,
            );
            let by = r.bottom - 38;
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_CK_DEL,
                "Удалить",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                12,
                by,
                110,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_CK_DELALL,
                "Удалить все",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                130,
                by,
                130,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_CK_CLOSE,
                "Закрыть",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                r.right - 122,
                by,
                110,
                26,
                true,
            );
            (*state).refresh();
            apply_dark_to_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p == 0 {
                return LRESULT(0);
            }
            let st = &mut *(p as *mut CookiesState);
            match id {
                ID_CK_DEL => {
                    if let Some(i) = lb_sel(st.list) {
                        if i < st.cookies.len() {
                            let _ = st.mgr.DeleteCookie(&st.cookies[i]);
                            st.cookies.remove(i);
                            st.strings.remove(i);
                            SendMessageW(st.list, LB_DELETESTRING, Some(WPARAM(i)), None);
                        }
                    } else {
                        msgbox(hwnd, "Выберите куку.");
                    }
                }
                ID_CK_DELALL => {
                    let _ = st.mgr.DeleteAllCookies();
                    st.cookies.clear();
                    st.strings.clear();
                    lb_reset(st.list);
                }
                ID_CK_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p != 0 {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(p as *mut CookiesState));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Раскрыть `%LOCALAPPDATA%\Strizh\Extensions` в Проводнике (создав папку).
fn open_extensions_folder(owner: HWND) {
    let dir = store::default_data_dir().join("Extensions");
    let _ = std::fs::create_dir_all(&dir);
    unsafe {
        let _ = ShellExecuteW(
            Some(owner),
            w!("open"),
            &HSTRING::from(dir.to_string_lossy().to_string()),
            None::<&PCWSTR>,
            None::<&PCWSTR>,
            SW_SHOWNORMAL,
        );
    }
}

/// Скопировать текст в буфер обмена (Unicode).
fn copy_text_to_clipboard(text: &str) {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        let bytes = wide.len() * 2;
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return;
        };
        let ptr = GlobalLock(h) as *mut u16;
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(h);
        }
        let _ = SetClipboardData(CF_UNICODETEXT, Some(windows::Win32::Foundation::HANDLE(h.0)));
        let _ = CloseClipboard();
    }
}

/// Сервис → Куков…: все куки профиля, удаление одной/всех.
fn show_cookies_dialog(owner: HWND, browser: &Browser) {
    let (mgr, cookies) = match browser.fetch_cookies() {
        Ok(x) => x,
        Err(e) => {
            msgbox(owner, &format!("Куков: {e}"));
            return;
        }
    };
    register_class(w!("StrizhCookies"), Some(cookies_wnd_proc));
    let state = Box::new(CookiesState::new(mgr, cookies));
    let ptr = Box::into_raw(state);
    let Some(dlg) = create_dialog(
        owner,
        w!("StrizhCookies"),
        w!("Куков — Стриж"),
        640,
        460,
        ptr as *mut c_void,
    ) else {
        unsafe {
            drop(Box::from_raw(ptr));
        }
        return;
    };
    run_modal(owner, dlg);
}

// ---------------------------------------------------------------------------
// Менеджер паролей (v1.3): отдельный контейнер + импорт из браузеров
// ---------------------------------------------------------------------------

struct PasswordsState {
    store: Rc<RefCell<PasswordStore>>,
    list: HWND,
}

impl PasswordsState {
    fn refresh(&self) {
        lb_reset(self.list);
        for e in &self.store.borrow().entries {
            lb_add(
                self.list,
                &format!("{} — {}", e.origin, e.username),
            );
        }
    }

    fn import(&mut self, hwnd: HWND, src: ImportSource) {
        let name = match src {
            ImportSource::Chrome => "Chrome",
            ImportSource::Yandex => "Yandex Browser",
            ImportSource::Firefox => "Firefox",
        };
        let result = self.store.borrow_mut().import(src);
        match result {
            Ok((added, updated)) => {
                self.refresh();
                msgbox(
                    hwnd,
                    &format!(
                        "{name}: импортировано новых — {added}, обновлено — {updated}."
                    ),
                );
            }
            Err(e) => msgbox(hwnd, &format!("{name}: импорт не удался.\n\n{e}")),
        }
    }
}

unsafe extern "system" fn passwords_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let state = cs.lpCreateParams as *mut PasswordsState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            let r = client_rect(hwnd);
            (*state).list = ctrl(
                hwnd,
                w!("LISTBOX"),
                ID_PM_LIST,
                "",
                WS_TABSTOP
                    | WS_VSCROLL
                    | WS_HSCROLL
                    | WS_BORDER
                    | WINDOW_STYLE(LBS_NOTIFY as u32)
                    | WINDOW_STYLE(LBS_NOINTEGRALHEIGHT as u32),
                Default::default(),
                12,
                12,
                r.right - 24,
                r.bottom - 78,
                true,
            );
            // Строка импорта.
            let by1 = r.bottom - 70;
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_PM_IMPCH,
                "Импорт: Chrome",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                12,
                by1,
                150,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_PM_IMPYA,
                "Импорт: Yandex",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                170,
                by1,
                150,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_PM_IMPFX,
                "Импорт: Firefox",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                328,
                by1,
                150,
                26,
                true,
            );
            // Строка действий.
            let by2 = r.bottom - 38;
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_PM_COPY,
                "Копировать пароль",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                12,
                by2,
                170,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_PM_FILL,
                "Заполнить на странице",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                190,
                by2,
                180,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_PM_DEL,
                "Удалить",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                378,
                by2,
                110,
                26,
                true,
            );
            ctrl(
                hwnd,
                w!("BUTTON"),
                ID_PM_CLOSE,
                "Закрыть",
                WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                Default::default(),
                r.right - 122,
                by2,
                110,
                26,
                true,
            );
            (*state).refresh();
            apply_dark_to_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p == 0 {
                return LRESULT(0);
            }
            let st = &mut *(p as *mut PasswordsState);
            match id {
                ID_PM_IMPCH => st.import(hwnd, ImportSource::Chrome),
                ID_PM_IMPYA => st.import(hwnd, ImportSource::Yandex),
                ID_PM_IMPFX => st.import(hwnd, ImportSource::Firefox),
                ID_PM_COPY => {
                    if let Some(i) = lb_sel(st.list) {
                        let entry = st.store.borrow().entries.get(i).cloned();
                        match entry {
                            Some(e) => {
                                copy_text_to_clipboard(&e.password);
                                msgbox(hwnd, "Пароль скопирован в буфер обмена.");
                            }
                            None => msgbox(hwnd, "Запись не найдена."),
                        }
                    } else {
                        msgbox(hwnd, "Выберите запись.");
                    }
                }
                ID_PM_FILL => {
                    if let Some(i) = lb_sel(st.list) {
                        let pair = st
                            .store
                            .borrow()
                            .entries
                            .get(i)
                            .map(|e| (e.username.clone(), e.password.clone()));
                        match pair {
                            Some((user, pass)) => {
                                *PENDING_FILL
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner()) =
                                    Some((user, pass));
                                if let Some(main) = main_hwnd() {
                                    let _ = PostMessageW(
                                        Some(main),
                                        WM_FILL_PASSWORD,
                                        WPARAM(0),
                                        LPARAM(0),
                                    );
                                }
                            }
                            None => msgbox(hwnd, "Запись не найдена."),
                        }
                    } else {
                        msgbox(hwnd, "Выберите запись.");
                    }
                }
                ID_PM_DEL => {
                    if let Some(i) = lb_sel(st.list) {
                        st.store.borrow_mut().remove(i);
                        if let Err(e) = st.store.borrow().save() {
                            msgbox(hwnd, &format!("Сохранение: {e}"));
                        }
                        SendMessageW(st.list, LB_DELETESTRING, Some(WPARAM(i)), None);
                    } else {
                        msgbox(hwnd, "Выберите запись.");
                    }
                }
                ID_PM_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p != 0 {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(p as *mut PasswordsState));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Сервис → Пароли…: список зашифрованного контейнера, импорт, копирование,
/// вставка в форму на странице.
fn show_passwords_dialog(owner: HWND, store: Rc<RefCell<PasswordStore>>) {
    register_class(w!("StrizhPasswords"), Some(passwords_wnd_proc));
    let state = Box::new(PasswordsState { store, list: null_hwnd() });
    let ptr = Box::into_raw(state);
    let Some(dlg) = create_dialog(
        owner,
        w!("StrizhPasswords"),
        w!("Пароли — Стриж"),
        680,
        480,
        ptr as *mut c_void,
    ) else {
        unsafe {
            drop(Box::from_raw(ptr));
        }
        return;
    };
    run_modal(owner, dlg);
}

// ---------------------------------------------------------------------------
// Точка входа
// ---------------------------------------------------------------------------

pub fn run(incognito: bool) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok();
    }
    INCOGNITO.store(incognito, std::sync::atomic::Ordering::Relaxed);

    let data_dir = store::default_data_dir();
    let db_path = data_dir.join("strizh.db");
    let store_obj = Store::open(&db_path).map_err(|e| format!("база данных: {e}"))?;
    let settings0 = store_obj.load_settings().unwrap_or_default().migrated();
    *settings::global()
        .write()
        .unwrap_or_else(|e| e.into_inner()) = settings0.clone();

    // Режим инкогнито: временный профиль WebView2 в %TEMP%, при выходе удаляется.
    let incognito_dir = if incognito {
        let tmp = std::env::temp_dir();
        if let Ok(rd) = std::fs::read_dir(&tmp) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with("StrizhIncognito-") {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        tmp.join(format!("StrizhIncognito-{}", std::process::id()))
    } else {
        PathBuf::new()
    };

    // Первый запуск: официальный HTTPS-список EasyList (можно удалить
    // или заменить в настройках — больше список никогда не добавляется сам).
    if store_obj.meta_get("seeded").ok().flatten().is_none() {
        let _ = store_obj.upsert_filter_list(
            "EasyList",
            "https://easylist.to/easylist/easylist.txt",
            true,
            "",
        );
        let _ = store_obj.meta_set("seeded", "1");
    }

    // Проверка WebView2 Runtime до создания интерфейса.
    if crate::webview::Browser::runtime_version().is_none() {
        unsafe {
            let _ = MessageBoxW(
                None,
                w!("Для работы Стрижа требуется Microsoft Edge WebView2 Runtime (Evergreen).\n\nНажмите «ОК», чтобы открыть страницу установки. Установите рантайм и запустите Стриж повторно."),
                w!("Стриж — не найден WebView2"),
                MB_OK | MB_ICONWARNING,
            );
            let _ = ShellExecuteW(
                None,
                w!("open"),
                w!("https://go.microsoft.com/fwlink/p/?LinkId=2124703"),
                None::<&PCWSTR>,
                None::<&PCWSTR>,
                SW_SHOWNORMAL,
            );
        }
        return Err("не установлен WebView2 Runtime".into());
    }

    // Вкладки прошлой сессии (настройка «Восстанавливать вкладки при запуске»).
    let restore_urls: Vec<String> = if settings0.restore_tabs {
        store_obj
            .meta_get("open_tabs")
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str::<Vec<String>>(&j).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|u| u.starts_with("http"))
            .collect()
    } else {
        Vec::new()
    };

    let hinstance = unsafe {
        let h = GetModuleHandleW(None::<&PCWSTR>).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        HINSTANCE(h.0)
    };

    register_class(w!("StrizhMain"), Some(main_wnd_proc));
    let window_title = if incognito {
        HSTRING::from(format!("Стриж {VERSION} — инкогнито"))
    } else {
        HSTRING::from(format!("Стриж {VERSION}"))
    };
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("StrizhMain"),
            &window_title,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1280,
            860,
            None,
            None,
            Some(hinstance),
            None,
        )
        .map_err(|e| format!("создание окна: {e}"))?
    };
    let _ = MAIN_HWND.set(hwnd.0 as isize);

    // Элементы управления.
    let addr = ctrl(
        hwnd,
        w!("EDIT"),
        IDC_ADDR,
        "",
        WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        Default::default(),
        0,
        0,
        200,
        24,
        true,
    );
    let tabs = ctrl(
        hwnd,
        w!("SysTabControl32"),
        IDC_TABS,
        "",
        WS_TABSTOP,
        Default::default(),
        4,
        36,
        800,
        26,
        true,
    );
    let status = ctrl(
        hwnd,
        w!("STATIC"),
        IDC_STATUS,
        "",
        Default::default(),
        Default::default(),
        0,
        0,
        100,
        22,
        true,
    );
    let viewport = ctrl(
        hwnd,
        w!("STATIC"),
        IDC_VIEWPORT,
        "",
        Default::default(),
        Default::default(),
        0,
        0,
        100,
        100,
        true,
    );
    let find_edit = ctrl(
        hwnd,
        w!("EDIT"),
        IDC_FIND_EDIT,
        "",
        WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        WS_EX_CLIENTEDGE,
        0,
        0,
        200,
        24,
        false,
    );
    let find_go = ctrl(
        hwnd,
        w!("BUTTON"),
        CMD_FIND_NEXT,
        "Найти",
        WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
        Default::default(),
        0,
        0,
        76,
        24,
        false,
    );
    let find_prev = ctrl(
        hwnd,
        w!("BUTTON"),
        CMD_FIND_PREV,
        "←",
        WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
        Default::default(),
        0,
        0,
        34,
        24,
        false,
    );
    let find_next = ctrl(
        hwnd,
        w!("BUTTON"),
        CMD_FIND_NEXT,
        "→",
        WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
        Default::default(),
        0,
        0,
        34,
        24,
        false,
    );
    let find_close = ctrl(
        hwnd,
        w!("BUTTON"),
        CMD_FIND_CLOSE,
        "✕",
        WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
        Default::default(),
        0,
        0,
        34,
        24,
        false,
    );

    // Боковая панель закладок (показывается настройкой «Панель закладок слева»).
    let sidebar = ctrl(
        hwnd,
        w!("LISTBOX"),
        IDC_SIDEBAR,
        "",
        WS_TABSTOP
            | WS_VSCROLL
            | WS_BORDER
            | WINDOW_STYLE(LBS_NOTIFY as u32)
            | WINDOW_STYLE(LBS_NOINTEGRALHEIGHT as u32),
        Default::default(),
        0,
        0,
        240,
        300,
        false,
    );
    // Выпадающие подсказки адресной строки (popup, без активации).
    let suggest = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("LISTBOX"),
            &HSTRING::new(),
            WS_POPUP
                | WS_BORDER
                | WS_VSCROLL
                | WINDOW_STYLE(LBS_NOTIFY as u32)
                | WINDOW_STYLE(LBS_NOINTEGRALHEIGHT as u32),
            0,
            0,
            320,
            200,
            Some(hwnd),
            None,
            None,
            None,
        )
        .unwrap_or_else(|_| null_hwnd())
    };
    unsafe {
        // Подсказка внутри пустой адресной строки — как в макете.
        let cue = CUE_ADDR.get_or_init(|| {
            "Поиск в Стриже или введите адрес"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect()
        });
        let _ = SendMessageW(
            addr,
            EM_SETCUEBANNER_MSG,
            Some(WPARAM(1)),
            Some(LPARAM(cue.as_ptr() as isize)),
        );
        let _ = SetWindowSubclass(addr, Some(addr_subclass), 1, hwnd.0 as usize);
        let _ = SetWindowSubclass(find_edit, Some(find_subclass), 2, hwnd.0 as usize);
        let _ = SetWindowSubclass(tabs, Some(tabs_subclass), 3, hwnd.0 as usize);
        let _ = SetWindowSubclass(sidebar, Some(sidebar_subclass), 4, hwnd.0 as usize);
        for h in [find_go, find_prev, find_next, find_close] {
            let _ = SetWindowSubclass(h, Some(flat_btn_subclass), 1, hwnd.0 as usize);
        }
    }

    // Классическая строка меню больше не занимает место: все команды
    // собраны в меню «⋮» на панели инструментов (см. show_main_menu).
    let menu = build_menu().map_err(|e| e.to_string())?;
    unsafe {
        let _ = SetMenu(hwnd, None);
        let _ = DrawMenuBar(hwnd);
        let _ = DestroyMenu(menu);
    }

    // Окружение WebView2 и приложение.
    let eb_path = if incognito {
        incognito_dir.clone()
    } else {
        data_dir.join("EBWebView")
    };
    let env = Browser::create_environment(&eb_path, &settings0)?;
    let queue: Rc<RefCell<Vec<TabEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::new(PostSink {
        hwnd,
        queue: queue.clone(),
    });
    let store_rc = Rc::new(RefCell::new(store_obj));
    let accent = parse_accent(&settings0.accent_color);
    let mut app = Box::new(App {
        hwnd,
        viewport,
        addr,
        tabs,
        status,
        zoom_label: null_hwnd(),
        find_edit,
        find_controls: vec![find_edit, find_go, find_prev, find_next, find_close],
        sidebar,
        suggest,
        suggest_items: Vec::new(),
        panel: null_hwnd(),
        panel_visible: false,
        panel_title: null_hwnd(),
        panel_labels: [null_hwnd(); 3],
        panel_close: null_hwnd(),
        panel_wallpapers: Vec::new(),
        panel_swatches: Vec::new(),
        panel_checks: Vec::new(),
        panel_ctrls: Vec::new(),
        toolbar_left: Vec::new(),
        toolbar_right: Vec::new(),
        tab_row_btns: Vec::new(),
        browser: Browser::new(
            env,
            viewport,
            store_rc.clone(),
            settings0.clone(),
            sink,
        ),
        store: store_rc,
        settings: settings0.clone(),
        accel: None,
        events: queue,
        zoom: HashMap::new(),
        last_active: HashMap::new(),
        last_history: HashMap::new(),
        find_visible: false,
        status_hint: None,
        fullscreen: false,
        saved_style: 0,
        saved_ex: 0,
        saved_rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        saved_menu: None,
        accent,
        accent_brush: unsafe { CreateSolidBrush(accent) },
        data_path: db_path.clone(),
        spinner_frame: 0,
        passwords: Rc::new(RefCell::new(PasswordStore::open_default())),
        chrome_brush: unsafe { CreateSolidBrush(pal().chrome) },
        toolbar_brush: unsafe { CreateSolidBrush(pal().toolbar) },
        omnibox_brush: unsafe { CreateSolidBrush(pal().omnibox) },
        tab_brush: unsafe { CreateSolidBrush(pal().tab_active) },
        toolbar_rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        bm_rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        addr_pill: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        addr_focused: false,
        bookmark_btns: Vec::new(),
    });

    app.browser.set_adblock_enabled(app.settings.adblock_enabled);
    app.browser
        .adblocker
        .set_exceptions(app.settings.site_adblock_exceptions.clone());
    let _ = app
        .browser
        .adblocker
        .rebuild_from_store(&app.store.borrow());
    app.rebuild_accel();
    app.rebuild_toolbar();
    app.build_panel();
    app.rebuild_bookmark_bar();
    app.toggle_sidebar();
    app.apply_theme();
    app.update_timer();
    app.sync_menu_checks();

    let ptr = Box::into_raw(app);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
    }
    let app = unsafe { &mut *ptr };
    if restore_urls.is_empty() {
        let home = settings0.home_page.trim().to_string();
        if home.is_empty() || home.starts_with("strizh://newtab") {
            // Стартуем с новой вкладки — как в макете (обои, лого, ярлыки).
            match app.browser.create_tab(None) {
                Ok(id) => {
                    let html = app.ntp_html();
                    if let Err(e) = app.browser.show_ntp(id, &html) {
                        app.status_hint = Some(e);
                    }
                }
                Err(e) => app.status_hint = Some(e),
            }
        } else if let Err(e) = app.browser.create_tab(Some(&home)) {
            app.status_hint = Some(e);
        }
        app.zoom.insert(app.browser.active, 1.0);
    } else {
        let first = restore_urls[0].clone();
        for u in &restore_urls {
            if let Err(e) = app.browser.create_tab(Some(u)) {
                app.status_hint = Some(e);
            }
            app.zoom.insert(app.browser.active, 1.0);
        }
        // Активна первая восстановленная вкладка.
        if let Some(t) = app.browser.tabs.iter().find(|t| t.source == first) {
            let id = t.id;
            app.switch_to(id);
        }
        app.status_hint = Some(format!("Восстановлено вкладок: {}", restore_urls.len()));
    }
    app.refresh_tab_views();

    // Фоновое обновление списков фильтров: отдельный поток, отдельное
    // соединение с БД; главный поток только пересобирает движок по WM_APP+1.
    spawn_filter_update(db_path.clone());

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    if let Some(t) = app.browser.active_tab() {
        unsafe {
            let _ = t.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    // Цикл сообщений.
    let mut msg = MSG::default();
    loop {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if r <= 0 {
            break;
        }
        let accel = unsafe {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p != 0 {
                (*(p as *const App)).accel
            } else {
                None
            }
        };
        let handled = match accel {
            Some(a) => unsafe { TranslateAcceleratorW(hwnd, a, &msg) != 0 },
            None => false,
        };
        if handled {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    // Инкогнито: временный профиль удаляется после закрытия окна.
    if incognito {
        let _ = std::fs::remove_dir_all(&incognito_dir);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_parses_hex() {
        assert_eq!(parse_accent("#2f6fed"), COLORREF(0x00ED_6F2F));
        assert_eq!(parse_accent("c0392b"), COLORREF(0x002B_39C0));
        assert_eq!(parse_accent("bad"), COLORREF(0x00ED_6F2F));
    }

    #[test]
    fn host_list_matching() {
        let list = vec!["example.com".to_string()];
        assert!(list_has_host(&list, "example.com"));
        assert!(list_has_host(&list, "www.example.com"));
        assert!(!list_has_host(&list, "notexample.com"));
        assert!(!list_has_host(&list, "other.org"));
    }

    // Инварианты нумерации проверяются на этапе компиляции.
    const _: () = {
        assert!(CMD_ZOOM_LABEL < IDC_ADDR);
        assert!(ID_SET_CANCEL < ID_BM_LIST);
        assert!(CMD_TAB_1 <= CMD_TAB_8);
        assert!(CMD_INCOGNITO < CMD_ZOOM_LABEL);
        assert!(ID_SET_RESTORE < ID_SET_TB_BASE);
    };
}
