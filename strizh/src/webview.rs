//! Контроллер вкладок на WebView2 (webview2-com 0.39, WebView2 SDK 1.0.3800).
//!
//! Архитектура: один `ICoreWebView2Environment` на процесс; каждая вкладка —
//! свой `ICoreWebView2Controller`, дочерний к общей области просмотра.
//! Активная вкладка видима и занимает область; фоновые — `SetIsVisible(false)`
//! и не перезагружаются. Новая вкладка не навигируется, пока пользователь
//! не введёт адрес (или не откроет ссылку), — фоновых загрузок нет.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DocumentTitleChangedEventHandler,
    DownloadStartingEventHandler, ExecuteScriptCompletedHandler, FindStartCompletedHandler,
    GetCookiesCompletedHandler, HistoryChangedEventHandler, LaunchingExternalUriSchemeEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, ProcessFailedEventHandler,
    ProfileAddBrowserExtensionCompletedHandler, ScriptDialogOpeningEventHandler,
    SourceChangedEventHandler, StateChangedEventHandler, TrySuspendCompletedHandler,
    WebResourceRequestedEventHandler, string_from_pcwstr,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR};

use crate::adblocker::{request_type_from_context, Adblocker, RequestDecision};
use crate::darkmode;
use crate::settings::Settings;
use crate::store::Store;

pub type TabId = usize;

/// Событие вкладки, которое главное окно получает через `AppEventSink`.
#[derive(Debug, Clone)]
pub enum TabEvent {
    TitleChanged(TabId, String),
    SourceChanged(TabId, String),
    NavigationStarted(TabId),
    NavigationCompleted(TabId, bool),
    HistoryChanged(TabId),
    NewWindowRequested(String),
    DownloadStarted { url: String, path: String },
    DownloadFinished { path: String, completed: bool },
    ExternalScheme(String),
    ProcessFailed(String),
    BlockedRequest(TabId),
}

/// Канал событий из обработчиков WebView2 в главное окно.
pub trait AppEventSink {
    fn emit(&self, event: TabEvent);
}

pub struct Tab {
    pub id: TabId,
    pub controller: ICoreWebView2Controller,
    pub webview: ICoreWebView2,
    pub title: String,
    pub source: String,
    pub loading: bool,
    pub dark_script_id: Option<String>,
    pub suspended: bool,
    pub blocked: u64,
    /// Стандартный User-Agent вкладки — на случай сброса пользовательского.
    pub default_ua: String,
}

pub struct Browser {
    env: ICoreWebView2Environment,
    viewport: HWND,
    pub tabs: Vec<Tab>,
    pub active: TabId,
    next_id: TabId,
    pub adblocker: Rc<Adblocker>,
    pub store: Rc<RefCell<Store>>,
    settings: Settings,
    sink: Rc<dyn AppEventSink>,
    /// Расширения уже загружены в профиль (один раз на процесс).
    extensions_loaded: bool,
}

fn rect_of(hwnd: HWND) -> RECT {
    unsafe {
        let mut r = RECT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r);
        r
    }
}

/// Текущий User-Agent вкладки (до наших переопределений).
fn read_user_agent(wv: &ICoreWebView2) -> String {
    unsafe {
        if let Ok(st) = wv.Settings() {
            if let Ok(st2) = st.cast::<ICoreWebView2Settings2>() {
                let mut p = windows::core::PWSTR::null();
                if st2.UserAgent(&mut p).is_ok() && !p.is_null() {
                    let s = string_from_pcwstr(&PCWSTR(p.0));
                    windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                    return s;
                }
            }
        }
    }
    String::new()
}

impl Browser {
    pub fn new(
        env: ICoreWebView2Environment,
        viewport: HWND,
        store: Rc<RefCell<Store>>,
        settings: Settings,
        sink: Rc<dyn AppEventSink>,
    ) -> Self {
        let adblocker = Rc::new(Adblocker::new());
        Self {
            env,
            viewport,
            tabs: Vec::new(),
            active: 0,
            next_id: 0,
            adblocker,
            store,
            settings,
            sink,
            extensions_loaded: false,
        }
    }

    pub fn update_settings(&mut self, settings: Settings) {
        self.settings = settings;
        self.adblocker.set_enabled(self.settings.adblock_enabled);
        self.adblocker
            .set_exceptions(self.settings.site_adblock_exceptions.clone());
        let bootstrap = darkmode::bootstrap_script(
            &self.settings.dark_mode,
            &self.settings.site_dark_exceptions,
            &self.settings.page_bg,
        );
        for tab in &self.tabs {
            let wv = tab.webview.clone();
            let old = tab.dark_script_id.clone();
            let script = bootstrap.clone();
            unsafe {
                if let Some(id) = old {
                    let _ = wv.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id.as_str()));
                }
                let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(
                    Box::new(move |_hr, _id| Ok(())),
                );
                let _ = wv.AddScriptToExecuteOnDocumentCreated(
                    &HSTRING::from(script.as_str()),
                    &handler,
                );
            }
            // User-Agent и DevTools — тоже живые настройки.
            self.apply_web_settings(tab);
        }
        // Загрузка расширений, включённых после старта, — на первой вкладке.
        if self.settings.load_extensions && !self.extensions_loaded {
            if let Some(tab) = self.tabs.first() {
                self.extensions_loaded = true;
                self.load_extensions(&tab.webview);
            }
        }
    }

    /// Пользовательский User-Agent и DevTools для одной вкладки.
    fn apply_web_settings(&self, tab: &Tab) {
        unsafe {
            if let Ok(st) = tab.webview.Settings() {
                let _ = st.SetAreDevToolsEnabled(self.settings.devtools_enabled);
                if let Ok(st2) = st.cast::<ICoreWebView2Settings2>() {
                    let ua = if self.settings.user_agent.trim().is_empty() {
                        tab.default_ua.clone()
                    } else {
                        self.settings.user_agent.trim().to_string()
                    };
                    if !ua.is_empty() {
                        let _ = st2.SetUserAgent(&HSTRING::from(ua.as_str()));
                    }
                }
            }
        }
    }

    /// Открыть DevTools активной вкладки (F12).
    pub fn open_devtools(&self, id: TabId) -> Result<(), String> {
        if !self.settings.devtools_enabled {
            return Err("DevTools отключены в настройках".into());
        }
        let tab = self.tab(id)?;
        unsafe { tab.webview.OpenDevToolsWindow().map_err(|e| format!("DevTools: {e}")) }
    }

    /// Менеджер куков (v0.39: живёт на ICoreWebView2Profile5 активной вкладки).
    pub fn cookie_manager(&self) -> Result<ICoreWebView2CookieManager, String> {
        let tab = self
            .active_tab()
            .or_else(|| self.tabs.first())
            .ok_or("нет вкладок")?;
        unsafe {
            let profile = tab
                .webview
                .cast::<ICoreWebView2_13>()
                .map_err(|e| format!("ICoreWebView2_13: {e}"))?
                .Profile()
                .map_err(|e| format!("Profile: {e}"))?;
            let p5 = profile
                .cast::<ICoreWebView2Profile5>()
                .map_err(|e| format!("ICoreWebView2Profile5: {e}"))?;
            p5.CookieManager().map_err(|e| format!("CookieManager: {e}"))
        }
    }

    /// Все куки профиля (синхронно, с прокруткой очереди сообщений).
    pub fn fetch_cookies(
        &self,
    ) -> Result<(ICoreWebView2CookieManager, Vec<ICoreWebView2Cookie>), String> {
        let mgr = self.cookie_manager()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let handler = GetCookiesCompletedHandler::create(Box::new(move |hr, list| {
            let mut v = Vec::new();
            if let (Ok(()), Some(list)) = (hr, list) {
                unsafe {
                    let mut n = 0u32;
                    let _ = list.Count(&mut n);
                    for i in 0..n {
                        if let Ok(c) = list.GetValueAtIndex(i) {
                            v.push(c);
                        }
                    }
                }
            }
            let _ = tx.send(v);
            Ok(())
        }));
        unsafe {
            mgr.GetCookies(&HSTRING::from(""), &handler)
                .map_err(|e| format!("GetCookies: {e}"))?;
        }
        let cookies =
            webview2_com::wait_with_pump(rx).map_err(|e| format!("куки: {e:?}"))?;
        Ok((mgr, cookies))
    }

    /// Загружает расширения из `%LOCALAPPDATA%\Strizh\Extensions\<папка>`
    /// (unpacked-расширения Chromium). Один раз на профиль.
    fn load_extensions(&self, webview: &ICoreWebView2) {
        if !self.settings.load_extensions {
            return;
        }
        let dir = crate::store::default_data_dir().join("Extensions");
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return;
        };
        let profile = unsafe {
            webview
                .cast::<ICoreWebView2_13>()
                .ok()
                .and_then(|p| p.Profile().ok())
        };
        let Some(profile) = profile else {
            return;
        };
        // v0.39: AddBrowserExtension живёт на ICoreWebView2Profile7.
        let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
            return;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let hs = HSTRING::from(path.to_string_lossy().to_string());
            let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(
                |_hr, _ext| Ok(()),
            ));
            unsafe {
                let _ = profile7.AddBrowserExtension(&hs, &handler);
            }
        }
    }

    /// Создаёт среду WebView2 (один раз на процесс).
    pub fn create_environment(
        user_data: &Path,
        settings: &Settings,
    ) -> Result<ICoreWebView2Environment, String> {
        let user_data_str = user_data.to_string_lossy().to_string();
        let mut args = String::new();
        if !settings.hardware_acceleration {
            // Диагностический переключатель: по умолчанию ускорение включено.
            args.push_str(" --disable-gpu");
        }
        let options = webview2_com::CoreWebView2EnvironmentOptions::default();
        unsafe {
            options.set_additional_browser_arguments(args);
            options.set_language("ru-RU".to_string());
            // Расширения Chromium (ICoreWebView2EnvironmentOptions6).
            options.set_are_browser_extensions_enabled(true);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        unsafe {
            let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                move |hr, env| {
                    if hr.is_ok() {
                        if let Some(e) = env {
                            let _ = tx.send(Ok(e));
                            return Ok(());
                        }
                    }
                    let _ = tx.send(Err(format!("создание среды WebView2: {hr:?}")));
                    Ok(())
                },
            ));
            let ud = HSTRING::from(user_data_str.as_str());
            let opts = ICoreWebView2EnvironmentOptions::from(options);
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &ud, &opts, &handler)
                .map_err(|e| format!("CreateCoreWebView2EnvironmentWithOptions: {e}"))?;
        }
        webview2_com::wait_with_pump(rx).map_err(|e| format!("ожидание среды WebView2: {e:?}"))?
    }

    /// Проверяет, установлен ли WebView2 Runtime.
    pub fn runtime_version() -> Option<String> {
        unsafe {
            let mut p: windows::core::PWSTR = windows::core::PWSTR::null();
            let hr = GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut p);
            if hr.is_ok() && !p.is_null() {
                let s = string_from_pcwstr(&PCWSTR(p.0));
                CoTaskMemFree(Some(p.0 as *const _));
                Some(s)
            } else {
                None
            }
        }
    }

    /// Показать новую вкладку (NTP): локальный HTML-экран с обоями,
    /// поиском и ярлыками. source фиксируется как strizh://newtab.
    pub fn show_ntp(&mut self, id: TabId, html: &str) -> Result<(), String> {
        let tab = self
            .tabs
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| "вкладка не найдена".to_string())?;
        unsafe {
            tab.webview
                .NavigateToString(&HSTRING::from(html))
                .map_err(|e| format!("NavigateToString: {e}"))?;
        }
        tab.source = "strizh://newtab".to_string();
        Ok(())
    }

    pub fn create_tab(&mut self, initial_url: Option<&str>) -> Result<TabId, String> {
        let id = self.next_id;
        self.next_id += 1;
        let parent = self.viewport;
        let (tx, rx) = std::sync::mpsc::channel();
        unsafe {
            let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |hr, ctrl| {
                    if hr.is_ok() {
                        if let Some(c) = ctrl {
                            let _ = tx.send(Ok(c));
                            return Ok(());
                        }
                    }
                    let _ = tx.send(Err(format!("создание контроллера: {hr:?}")));
                    Ok(())
                },
            ));
            self.env
                .CreateCoreWebView2Controller(parent, &handler)
                .map_err(|e| format!("CreateCoreWebView2Controller: {e}"))?;
        }
        let controller = webview2_com::wait_with_pump(rx)
            .map_err(|e| format!("ожидание контроллера: {e:?}"))??;
        let webview = unsafe {
            controller
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2: {e}"))?
        };

        let r = rect_of(parent);
        unsafe {
            controller.SetBounds(r).map_err(|e| format!("SetBounds: {e}"))?;
            controller
                .SetIsVisible(true)
                .map_err(|e| format!("SetIsVisible: {e}"))?;
            let settings_obj = webview.Settings().map_err(|e| format!("Settings: {e}"))?;
            settings_obj.SetIsStatusBarEnabled(false).ok();
            settings_obj.SetAreDefaultContextMenusEnabled(true).ok();
            settings_obj.SetIsZoomControlEnabled(false).ok(); // масштаб — нашими хоткеями
            settings_obj
                .SetAreDevToolsEnabled(self.settings.devtools_enabled)
                .ok();
            settings_obj.SetIsScriptEnabled(true).ok();
            settings_obj.SetIsWebMessageEnabled(false).ok(); // сайты не шлют сообщения хосту
            settings_obj.SetAreHostObjectsAllowed(false).ok();
            settings_obj.SetAreDefaultScriptDialogsEnabled(true).ok();
            settings_obj.SetIsBuiltInErrorPageEnabled(true).ok();
        }

        let default_ua = read_user_agent(&webview);
        let mut tab = Tab {
            id,
            controller,
            webview,
            title: String::new(),
            source: String::new(),
            loading: false,
            dark_script_id: None,
            suspended: false,
            blocked: 0,
            default_ua,
        };

        self.attach_handlers(&mut tab)?;
        self.register_dark_script(&mut tab)?;
        self.apply_web_settings(&tab);
        if !self.extensions_loaded {
            self.extensions_loaded = true;
            self.load_extensions(&tab.webview);
        }

        // Фильтр блокировки: перехватываем все ресурсы.
        unsafe {
            let filter = HSTRING::from("*://*/*");
            if let Ok(wv22) = tab.webview.cast::<ICoreWebView2_22>() {
                let _ = wv22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &filter,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                );
            } else {
                let _ = tab
                    .webview
                    .AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
            }
        }

        if let Some(url) = initial_url {
            let target = url.to_string();
            unsafe {
                tab.webview
                    .Navigate(&HSTRING::from(target.as_str()))
                    .map_err(|e| format!("Navigate: {e}"))?;
            }
        }

        self.tabs.push(tab);
        self.active = id;
        self.layout_active();
        Ok(id)
    }

    fn register_dark_script(&self, tab: &mut Tab) -> Result<(), String> {
        let script = format!(
            "{}\n{}",
            darkmode::DARKREADER_JS,
            darkmode::bootstrap_script(
                &self.settings.dark_mode,
                &self.settings.site_dark_exceptions,
                &self.settings.page_bg
            )
        );
        let (tx, rx) = std::sync::mpsc::channel();
        unsafe {
            let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(
                Box::new(move |_hr, id| {
                    let _ = tx.send(id);
                    Ok(())
                }),
            );
            tab.webview
                .AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script.as_str()), &handler)
                .map_err(|e| format!("AddScriptToExecuteOnDocumentCreated: {e}"))?;
        }
        let id = webview2_com::wait_with_pump(rx).map_err(|e| format!("ожидание скрипта: {e:?}"))?;
        if !id.is_empty() {
            tab.dark_script_id = Some(id);
        }
        Ok(())
    }

    fn attach_handlers(&self, tab: &mut Tab) -> Result<(), String> {
        let sink = self.sink.clone();
        let id = tab.id;
        let store = self.store.clone();
        let adblocker = self.adblocker.clone();
        let env = self.env.clone();
        let webview = tab.webview.clone();
        let confirm_external = self.settings.confirm_external_protocols;
        let mut token = 0i64;

        unsafe {
            // Заголовок.
            let s = sink.clone();
            webview
                .add_DocumentTitleChanged(
                    &DocumentTitleChangedEventHandler::create(Box::new(move |wv, _| {
                        if let Some(wv) = wv {
                            let mut p = windows::core::PWSTR::null();
                            if wv.DocumentTitle(&mut p).is_ok() && !p.is_null() {
                                let t = string_from_pcwstr(&PCWSTR(p.0));
                                CoTaskMemFree(Some(p.0 as *const _));
                                s.emit(TabEvent::TitleChanged(id, t));
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|e| format!("add_DocumentTitleChanged: {e}"))?;

            // URL документа.
            let s = sink.clone();
            webview
                .add_SourceChanged(
                    &SourceChangedEventHandler::create(Box::new(move |wv, _| {
                        if let Some(wv) = wv {
                            let mut p = windows::core::PWSTR::null();
                            if wv.Source(&mut p).is_ok() && !p.is_null() {
                                let u = string_from_pcwstr(&PCWSTR(p.0));
                                CoTaskMemFree(Some(p.0 as *const _));
                                s.emit(TabEvent::SourceChanged(id, u));
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|e| format!("add_SourceChanged: {e}"))?;

            // Навигация: разрешаем http/https/about/data/blob, прочее — через подтверждение.
            let s = sink.clone();
            webview
                .add_NavigationStarting(
                    &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                        if let Some(args) = args {
                            let mut p = windows::core::PWSTR::null();
                            if args.Uri(&mut p).is_ok() && !p.is_null() {
                                let u = string_from_pcwstr(&PCWSTR(p.0));
                                CoTaskMemFree(Some(p.0 as *const _));
                                if u.starts_with("http://")
                                    || u.starts_with("https://")
                                    || u.starts_with("about:")
                                    || u.starts_with("data:")
                                    || u.starts_with("blob:")
                                {
                                    s.emit(TabEvent::NavigationStarted(id));
                                } else {
                                    args.SetCancel(true).ok();
                                    s.emit(TabEvent::ExternalScheme(u));
                                }
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|e| format!("add_NavigationStarting: {e}"))?;

            let s = sink.clone();
            webview
                .add_NavigationCompleted(
                    &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                        let ok = args
                            .as_ref()
                            .map(|a| {
                                let mut b = BOOL::default();
                                a.IsSuccess(&mut b).map(|_| b.as_bool()).unwrap_or(false)
                            })
                            .unwrap_or(false);
                        s.emit(TabEvent::NavigationCompleted(id, ok));
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|e| format!("add_NavigationCompleted: {e}"))?;

            let s = sink.clone();
            webview
                .add_HistoryChanged(
                    &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                        s.emit(TabEvent::HistoryChanged(id));
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|e| format!("add_HistoryChanged: {e}"))?;

            // Новая вкладка по запросу сайта (target=_blank).
            let s = sink.clone();
            webview
                .add_NewWindowRequested(
                    &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                        if let Some(args) = args {
                            let mut p = windows::core::PWSTR::null();
                            if args.Uri(&mut p).is_ok() && !p.is_null() {
                                let u = string_from_pcwstr(&PCWSTR(p.0));
                                CoTaskMemFree(Some(p.0 as *const _));
                                args.SetHandled(true).ok();
                                s.emit(TabEvent::NewWindowRequested(u));
                            } else {
                                args.SetHandled(true).ok();
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|e| format!("add_NewWindowRequested: {e}"))?;

            // Внешние протоколы — с подтверждением пользователя.
            if let Ok(wv18) = webview.cast::<ICoreWebView2_18>() {
                let s = sink.clone();
                let _ = wv18.add_LaunchingExternalUriScheme(
                    &LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, args| {
                        if let Some(args) = args {
                            let mut p = windows::core::PWSTR::null();
                            if args.Uri(&mut p).is_ok() && !p.is_null() {
                                let u = string_from_pcwstr(&PCWSTR(p.0));
                                CoTaskMemFree(Some(p.0 as *const _));
                                if confirm_external {
                                    args.SetCancel(true).ok();
                                    s.emit(TabEvent::ExternalScheme(u));
                                }
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                );
            }

            // Разрешения: чтение буфера обмена — да, остальное — нет.
            webview
                .add_PermissionRequested(
                    &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                        if let Some(args) = args {
                            let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                            args.PermissionKind(&mut kind).ok();
                            if kind == COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ {
                                args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW).ok();
                            } else {
                                args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY).ok();
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|e| format!("add_PermissionRequested: {e}"))?;

            // alert/confirm/prompt — штатные диалоги WebView2.
            webview
                .add_ScriptDialogOpening(
                    &ScriptDialogOpeningEventHandler::create(Box::new(|_, _| Ok(()))),
                    &mut token,
                )
                .map_err(|e| format!("add_ScriptDialogOpening: {e}"))?;

            // Сбой процесса страницы.
            let s = sink.clone();
            webview
                .add_ProcessFailed(
                    &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                        if let Some(args) = args {
                            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                            args.ProcessFailedKind(&mut kind).ok();
                            let text = match kind {
                                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                                    "Процесс страницы аварийно завершён. Попробуйте обновить вкладку."
                                        .to_string()
                                }
                                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                                    "Процесс браузера завершён. Перезапустите Стриж.".to_string()
                                }
                                _ => format!("Сбой процесса WebView2: {kind:?}"),
                            };
                            s.emit(TabEvent::ProcessFailed(text));
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|e| format!("add_ProcessFailed: {e}"))?;

            // Загрузки: подтверждение + безопасное имя файла.
            if let Ok(wv4) = webview.cast::<ICoreWebView2_4>() {
                let s = sink.clone();
                let st = store.clone();
                let _ = wv4.add_DownloadStarting(
                    &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                        if let Some(args) = args {
                            let op = args.DownloadOperation().ok();
                            let url = op
                                .as_ref()
                                .and_then(|o| {
                                    let mut p = windows::core::PWSTR::null();
                                    o.Uri(&mut p).ok().map(|_| {
                                        let u = string_from_pcwstr(&PCWSTR(p.0));
                                        CoTaskMemFree(Some(p.0 as *const _));
                                        u
                                    })
                                })
                                .unwrap_or_default();
                            let mut p = windows::core::PWSTR::null();
                            let suggested = if args.ResultFilePath(&mut p).is_ok() && !p.is_null() {
                                let u = string_from_pcwstr(&PCWSTR(p.0));
                                CoTaskMemFree(Some(p.0 as *const _));
                                u
                            } else {
                                String::new()
                            };
                            // Подтверждение пользователя; при отказе — отмена.
                            match crate::ui::confirm_download(&url, &suggested) {
                                None => {
                                    args.SetCancel(true).ok();
                                }
                                Some(path) => {
                                    args.SetResultFilePath(&HSTRING::from(path.as_str())).ok();
                                    args.SetHandled(true).ok();
                                    let dl_id = st
                                        .borrow()
                                        .add_download(&url, &path, "started")
                                        .unwrap_or(0);
                                    s.emit(TabEvent::DownloadStarted {
                                        url,
                                        path: path.clone(),
                                    });
                                    if let Some(op) = op {
                                        let s2 = s.clone();
                                        let st2 = st.clone();
                                        let mut t2 = 0i64;
                                        let _ = op.add_StateChanged(
                                            &StateChangedEventHandler::create(Box::new(
                                                move |download, _| {
                                                    if let Some(download) = download {
                                                        let mut state =
                                                            COREWEBVIEW2_DOWNLOAD_STATE::default();
                                                        download.State(&mut state).ok();
                                                        if state
                                                            != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS
                                                        {
                                                            let mut p = windows::core::PWSTR::null();
                                                            let path = download
                                                                .ResultFilePath(&mut p)
                                                                .ok()
                                                                .map(|_| {
                                                                    let u = string_from_pcwstr(
                                                                        &PCWSTR(p.0),
                                                                    );
                                                                    CoTaskMemFree(Some(
                                                                        p.0 as *const _,
                                                                    ));
                                                                    u
                                                                })
                                                                .unwrap_or_default();
                                                            let completed = state
                                                                == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;
                                                            let _ = st2.borrow().update_download(
                                                                dl_id,
                                                                &path,
                                                                if completed {
                                                                    "completed"
                                                                } else {
                                                                    "interrupted"
                                                                },
                                                            );
                                                            s2.emit(TabEvent::DownloadFinished {
                                                                path,
                                                                completed,
                                                            });
                                                        }
                                                    }
                                                    Ok(())
                                                },
                                            )),
                                            &mut t2,
                                        );
                                    }
                                }
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                );
            }

            // Блокировка рекламы.
            let s = sink.clone();
            let ad = adblocker.clone();
            let env2 = env.clone();
            let wv_src = webview.clone();
            webview
                .add_WebResourceRequested(
                    &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                        if let Some(args) = args {
                            if let Ok(req) = args.Request() {
                                let mut p = windows::core::PWSTR::null();
                                let uri = if req.Uri(&mut p).is_ok() && !p.is_null() {
                                    let u = string_from_pcwstr(&PCWSTR(p.0));
                                    CoTaskMemFree(Some(p.0 as *const _));
                                    u
                                } else {
                                    String::new()
                                };
                                let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                                args.ResourceContext(&mut ctx).ok();
                                let mut sp = windows::core::PWSTR::null();
                                let source = if wv_src.Source(&mut sp).is_ok() && !sp.is_null() {
                                    let u = string_from_pcwstr(&PCWSTR(sp.0));
                                    CoTaskMemFree(Some(sp.0 as *const _));
                                    u
                                } else {
                                    String::new()
                                };
                                let rtype = request_type_from_context(ctx.0 as u32);
                                if ad.check(&uri, &source, rtype) == RequestDecision::Block {
                                    if let Ok(response) = env2.CreateWebResourceResponse(
                                        None::<&windows::Win32::System::Com::IStream>,
                                        404,
                                        &HSTRING::from("Blocked"),
                                        &HSTRING::from(""),
                                    ) {
                                        args.SetResponse(&response).ok();
                                        s.emit(TabEvent::BlockedRequest(id));
                                    }
                                }
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|e| format!("add_WebResourceRequested: {e}"))?;
        }
        Ok(())
    }

    pub fn navigate_tab(&mut self, id: TabId, url: &str) -> Result<(), String> {
        let idx = self
            .tabs
            .iter()
            .position(|t| t.id == id)
            .ok_or("вкладка не найдена")?;
        let tab = &self.tabs[idx];
        unsafe {
            tab.webview
                .Navigate(&HSTRING::from(url))
                .map_err(|e| format!("Navigate: {e}"))?;
        }
        Ok(())
    }

    fn tab(&self, id: TabId) -> Result<&Tab, String> {
        self.tabs.iter().find(|t| t.id == id).ok_or_else(|| "вкладка не найдена".into())
    }

    pub fn reload(&self, id: TabId) -> Result<(), String> {
        unsafe {
            self.tab(id)?.webview.Reload().map_err(|e| format!("Reload: {e}"))?;
        }
        Ok(())
    }

    pub fn stop(&self, id: TabId) -> Result<(), String> {
        unsafe {
            self.tab(id)?.webview.Stop().map_err(|e| format!("Stop: {e}"))?;
        }
        Ok(())
    }

    pub fn go_back(&self, id: TabId) -> Result<(), String> {
        let tab = self.tab(id)?;
        unsafe {
            let mut can = BOOL::default();
            tab.webview.CanGoBack(&mut can).ok();
            if can.as_bool() {
                tab.webview.GoBack().map_err(|e| format!("GoBack: {e}"))?;
            }
        }
        Ok(())
    }

    pub fn go_forward(&self, id: TabId) -> Result<(), String> {
        let tab = self.tab(id)?;
        unsafe {
            let mut can = BOOL::default();
            tab.webview.CanGoForward(&mut can).ok();
            if can.as_bool() {
                tab.webview.GoForward().map_err(|e| format!("GoForward: {e}"))?;
            }
        }
        Ok(())
    }

    pub fn can_go_back(&self, id: TabId) -> bool {
        self.tab(id)
            .map(|t| unsafe {
                let mut can = BOOL::default();
                t.webview.CanGoBack(&mut can).ok();
                can.as_bool()
            })
            .unwrap_or(false)
    }

    pub fn can_go_forward(&self, id: TabId) -> bool {
        self.tab(id)
            .map(|t| unsafe {
                let mut can = BOOL::default();
                t.webview.CanGoForward(&mut can).ok();
                can.as_bool()
            })
            .unwrap_or(false)
    }

    pub fn set_zoom(&self, id: TabId, zoom: f64) -> Result<(), String> {
        unsafe {
            self.tab(id)?
                .controller
                .SetZoomFactor(zoom)
                .map_err(|e| format!("SetZoomFactor: {e}"))?;
        }
        Ok(())
    }

    /// Поиск по странице (ICoreWebView2_28::Find).
    pub fn find_on_page(&self, id: TabId, term: &str, forward: bool) -> Result<(), String> {
        let tab = self.tab(id)?;
        unsafe {
            let wv28: ICoreWebView2_28 = tab
                .webview
                .cast()
                .map_err(|e| format!("Find API недоступен: {e}"))?;
            let find = wv28.Find().map_err(|e| format!("Find: {e}"))?;
            let env15: ICoreWebView2Environment15 = self
                .env
                .cast()
                .map_err(|e| format!("CreateFindOptions недоступен: {e}"))?;
            let options = env15
                .CreateFindOptions()
                .map_err(|e| format!("CreateFindOptions: {e}"))?;
            options
                .SetFindTerm(&HSTRING::from(term))
                .map_err(|e| format!("SetFindTerm: {e}"))?;
            options.SetSuppressDefaultFindDialog(true).ok();
            let (tx, rx) = std::sync::mpsc::channel();
            let handler = FindStartCompletedHandler::create(Box::new(move |hr| {
                let _ = tx.send(hr.is_ok());
                Ok(())
            }));
            find.Start(&options, &handler)
                .map_err(|e| format!("Find.Start: {e}"))?;
            let _ = webview2_com::wait_with_pump(rx);
            if forward {
                find.FindNext().ok();
            } else {
                find.FindPrevious().ok();
            }
        }
        Ok(())
    }

    pub fn stop_find(&self, id: TabId) -> Result<(), String> {
        let tab = self.tab(id)?;
        unsafe {
            let wv28: ICoreWebView2_28 = tab.webview.cast().map_err(|e| format!("{e}"))?;
            let find = wv28.Find().map_err(|e| format!("Find: {e}"))?;
            find.Stop().ok();
        }
        Ok(())
    }

    /// Приостановка неактивной вкладки (поддерживаемый API ICoreWebView2_3).
    pub fn suspend_tab(&mut self, id: TabId) -> Result<(), String> {
        let idx = self
            .tabs
            .iter()
            .position(|t| t.id == id)
            .ok_or("вкладка не найдена")?;
        let tab = &mut self.tabs[idx];
        if tab.suspended {
            return Ok(());
        }
        unsafe {
            tab.controller.SetIsVisible(false).ok();
            let wv3: ICoreWebView2_3 = tab
                .webview
                .cast()
                .map_err(|e| format!("TrySuspend недоступен: {e}"))?;
            let (tx, rx) = std::sync::mpsc::channel();
            let handler = TrySuspendCompletedHandler::create(Box::new(move |_hr, ok| {
                let _ = tx.send(ok);
                Ok(())
            }));
            wv3.TrySuspend(&handler)
                .map_err(|e| format!("TrySuspend: {e}"))?;
            let ok = webview2_com::wait_with_pump(rx).unwrap_or(false);
            if ok {
                tab.suspended = true;
            }
        }
        Ok(())
    }

    pub fn resume_tab(&mut self, id: TabId) -> Result<(), String> {
        let idx = self
            .tabs
            .iter()
            .position(|t| t.id == id)
            .ok_or("вкладка не найдена")?;
        let tab = &mut self.tabs[idx];
        if !tab.suspended {
            return Ok(());
        }
        unsafe {
            let wv3: ICoreWebView2_3 = tab.webview.cast().map_err(|e| format!("{e}"))?;
            wv3.Resume().map_err(|e| format!("Resume: {e}"))?;
            tab.suspended = false;
        }
        Ok(())
    }

    /// Целевой уровень памяти для фоновой вкладки (ICoreWebView2_19).
    pub fn set_memory_target_low(&self, id: TabId, low: bool) {
        if let Ok(tab) = self.tab(id) {
            if let Ok(wv19) = tab.webview.cast::<ICoreWebView2_19>() {
                let level = if low {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                } else {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                };
                unsafe {
                    wv19.SetMemoryUsageTargetLevel(level).ok();
                }
            }
        }
    }

    pub fn activate(&mut self, id: TabId) -> Result<(), String> {
        if !self.tabs.iter().any(|t| t.id == id) {
            return Err("вкладка не найдена".into());
        }
        self.active = id;
        let _ = self.resume_tab(id);
        for t in &self.tabs {
            let visible = t.id == id;
            unsafe {
                t.controller.SetIsVisible(visible).ok();
            }
        }
        self.layout_active();
        if let Ok(tab) = self.tab(id) {
            let host = crate::url_util::host_of(&tab.source).unwrap_or_default();
            let zoom = self
                .store
                .borrow()
                .site_zoom(&host)
                .ok()
                .flatten()
                .unwrap_or(1.0);
            unsafe {
                let _ = tab.controller.SetZoomFactor(zoom);
            }
        }
        Ok(())
    }

    fn layout_active(&self) {
        if let Ok(tab) = self.tab(self.active) {
            let r = rect_of(self.viewport);
            unsafe {
                let _ = tab.controller.SetBounds(r);
                let _ = tab.controller.SetIsVisible(true);
            }
        }
    }

    pub fn relayout(&self) {
        self.layout_active();
    }

    pub fn close_tab(&mut self, id: TabId) -> Result<(), String> {
        let idx = self
            .tabs
            .iter()
            .position(|t| t.id == id)
            .ok_or("вкладка не найдена")?;
        let tab = self.tabs.remove(idx);
        unsafe {
            let _ = tab.controller.Close();
        }
        drop(tab);
        if self.tabs.is_empty() {
            self.create_tab(None)?;
        } else if self.active == id {
            let new_active = self.tabs[idx.min(self.tabs.len() - 1)].id;
            self.activate(new_active)?;
        } else {
            self.layout_active();
        }
        Ok(())
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == self.active)
    }

    pub fn tab_index(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// Выполнить JS во вкладке.
    /// Вставить имя/пароль в форму на странице (JS: поля ввода + события).
    pub fn fill_password(&self, id: TabId, user: &str, pass: &str) -> Result<(), String> {
        let u = serde_json::to_string(user).map_err(|e| e.to_string())?;
        let p = serde_json::to_string(pass).map_err(|e| e.to_string())?;
        let script = format!(
            r#"(function(u, p) {{
  try {{
    var pe = document.querySelector('input[type="password"]:not([disabled]):not([readonly])');
    if (!pe) return 'no-password-field';
    var ue = null;
    var f = pe.form;
    if (f) {{
      ue = f.querySelector('input[type="email"],input[type="text"],input[name*="user" i],input[name*="login" i],input:not([type])');
    }}
    if (!ue) {{
      var all = document.querySelectorAll('input[type="text"],input[type="email"]');
      for (var i = 0; i < all.length; i++) {{
        if (all[i] !== pe && all[i].offsetParent !== null && all[i].value === '') {{ ue = all[i]; break; }}
      }}
    }}
    function st(el, v) {{
      el.value = v;
      el.dispatchEvent(new Event('input', {{ bubbles: true }}));
      el.dispatchEvent(new Event('change', {{ bubbles: true }}));
    }}
    if (ue && ue !== pe) st(ue, u);
    st(pe, p);
    return 'ok';
  }} catch (e) {{ return 'error: ' + e; }}
}})({u}, {p})"#
        );
        self.execute_script(id, &script)
    }

    pub fn execute_script(&self, id: TabId, script: &str) -> Result<(), String> {
        let tab = self.tab(id)?;
        unsafe {
            let handler = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
            tab.webview
                .ExecuteScript(&HSTRING::from(script), &handler)
                .map_err(|e| format!("ExecuteScript: {e}"))?;
        }
        Ok(())
    }

    /// Применить текущее решение тёмного режима к вкладке сразу.
    pub fn apply_dark_now(&self, id: TabId) -> Result<(), String> {
        let tab = self.tab(id)?;
        let host = crate::url_util::host_of(&tab.source).unwrap_or_default();
        let decision = darkmode::settings_decision(&self.settings, &host);
        self.execute_script(id, darkmode::apply_now_script(decision))
    }

    pub fn set_adblock_enabled(&self, enabled: bool) {
        self.adblocker.set_enabled(enabled);
    }

    pub fn browser_version(&self) -> String {
        unsafe {
            let mut p = windows::core::PWSTR::null();
            if self.env.BrowserVersionString(&mut p).is_ok() && !p.is_null() {
                let s = string_from_pcwstr(&PCWSTR(p.0));
                CoTaskMemFree(Some(p.0 as *const _));
                s
            } else {
                "неизвестна".into()
            }
        }
    }
}

/// Безопасное имя файла из подсказанного пути (без обхода каталогов).
pub fn sanitize_filename(suggested: &str) -> String {
    let name = Path::new(suggested)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 32 => '_',
            c => c,
        })
        .collect();
    cleaned = cleaned
        .trim_matches(|c: char| c == ' ' || c == '.')
        .to_string();
    if cleaned.is_empty() {
        cleaned = "download".into();
    }
    const RESERVED: &[&str] = &[
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let stem = cleaned.split('.').next().unwrap_or("").to_ascii_lowercase();
    if RESERVED.contains(&stem.as_str()) {
        cleaned = format!("_{cleaned}");
    }
    if cleaned.chars().count() > 200 {
        let ext = Path::new(&cleaned)
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let base: String = cleaned.chars().take(200 - ext.chars().count()).collect();
        cleaned = format!("{base}{ext}");
    }
    cleaned
}

/// Полный путь сохранения в папку загрузок с избежанием коллизий.
pub fn download_target(folder: &Path, suggested: &str) -> PathBuf {
    let name = sanitize_filename(suggested);
    let mut path = folder.join(&name);
    let mut n = 1;
    while path.exists() {
        let p = Path::new(&name);
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let ext = p
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        path = folder.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_path_traversal() {
        assert_eq!(sanitize_filename("../../evil.exe"), "evil.exe");
        assert_eq!(sanitize_filename("C:\\Windows\\system32\\cmd.exe"), "cmd.exe");
    }

    #[test]
    fn sanitize_rejects_reserved_and_empty() {
        assert_eq!(sanitize_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename(""), "download");
        assert_eq!(sanitize_filename("   "), "download");
    }

    #[test]
    fn sanitize_replaces_illegal_chars() {
        assert_eq!(sanitize_filename("a<b>c|d.txt"), "a_b_c_d.txt");
    }

    #[test]
    fn download_target_avoids_collision() {
        let dir = std::env::temp_dir().join("strizh-test-dl");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p1 = download_target(&dir, "file.txt");
        std::fs::write(&p1, b"x").unwrap();
        let p2 = download_target(&dir, "file.txt");
        assert_ne!(p1, p2);
        assert!(p2.to_string_lossy().contains("file (1).txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
