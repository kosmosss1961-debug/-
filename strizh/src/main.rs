//! Стриж — компактный браузер на WebView2 для Windows (Win32, без Electron).

mod adblocker;
mod darkmode;
mod filters;
mod hotkeys;
mod mem;
mod passwords;
mod settings;
mod store;
mod ui;
mod url_util;
mod webview;

fn main() {
    let incognito = std::env::args().any(|a| a == "--incognito");
    if let Err(e) = ui::run(incognito) {
        eprintln!("Стриж: {e}");
        std::process::exit(1);
    }
}
