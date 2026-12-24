//! Разбор горячих клавиш вида «Ctrl+T», «Ctrl+Shift+W», «Alt+Left»
//! и построение таблицы ускорителей Win32.

use windows::Win32::UI::WindowsAndMessaging::{
    ACCEL, ACCEL_VIRT_FLAGS, CreateAcceleratorTableW, DestroyAcceleratorTable, FALT, FCONTROL,
    FSHIFT, FVIRTKEY, HACCEL,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub vk: u16,
}

/// Разбирает строку вида `Ctrl+T`. Возвращает None при ошибке.
pub fn parse(spec: &str) -> Option<ParsedHotkey> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut vk: Option<u16> = None;
    for part in spec.split('+').map(|p| p.trim()).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "controlkey" => ctrl = true,
            "alt" | "menu" => alt = true,
            "shift" => shift = true,
            other => {
                if vk.is_some() {
                    return None; // две клавиши подряд
                }
                vk = Some(key_code(other)?);
            }
        }
    }
    vk.map(|vk| ParsedHotkey { ctrl, alt, shift, vk })
}

fn key_code(name: &str) -> Option<u16> {
    if name.len() == 1 {
        let c = name.chars().next()?.to_ascii_uppercase();
        if c.is_ascii_alphanumeric() {
            return Some(c as u16);
        }
        return None;
    }
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "f1" => Some(0x70),
        "f2" => Some(0x71),
        "f3" => Some(0x72),
        "f4" => Some(0x73),
        "f5" => Some(0x74),
        "f6" => Some(0x75),
        "f7" => Some(0x76),
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "f10" => Some(0x79),
        "f11" => Some(0x7A),
        "f12" => Some(0x7B),
        "plus" | "oemplus" | "equal" => Some(0xBB),   // VK_OEM_PLUS
        "minus" | "oemminus" | "dash" => Some(0xBD),  // VK_OEM_MINUS
        "tab" => Some(0x09),
        "esc" | "escape" => Some(0x1B),
        "space" => Some(0x20),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "up" => Some(0x26),
        "down" => Some(0x28),
        "left" => Some(0x25),
        "right" => Some(0x27),
        "pageup" => Some(0x21),
        "pagedown" => Some(0x22),
        "insert" => Some(0x2D),
        "delete" | "del" => Some(0x2E),
        "backspace" => Some(0x08),
        _ => None,
    }
}

/// Преобразует разобранные хоткеи в таблицу ускорителей Win32.
/// Некорректные строки пропускаются; `None` — если не осталось
/// ни одной валидной комбинации.
pub fn build_accel_table(
    hotkeys: &[(u16, &str)], // (command id, spec)
) -> Option<HACCEL> {
    let mut accels = Vec::with_capacity(hotkeys.len());
    for (cmd, spec) in hotkeys {
        let Some(parsed) = parse(spec) else {
            continue;
        };
        let mut f = FVIRTKEY;
        if parsed.ctrl {
            f |= FCONTROL;
        }
        if parsed.alt {
            f |= FALT;
        }
        if parsed.shift {
            f |= FSHIFT;
        }
        accels.push(ACCEL {
            fVirt: ACCEL_VIRT_FLAGS(f.0),
            key: parsed.vk,
            cmd: *cmd,
        });
    }
    unsafe { CreateAcceleratorTableW(&accels).ok() }
}

pub unsafe fn free_accel_table(table: HACCEL) {
    let _ = DestroyAcceleratorTable(table);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simple_ctrl_key() {
        let p = parse("Ctrl+T").unwrap();
        assert!(p.ctrl && !p.alt && !p.shift);
        assert_eq!(p.vk, 'T' as u16);
    }

    #[test]
    fn parses_ctrl_shift() {
        let p = parse("Ctrl+Shift+W").unwrap();
        assert!(p.ctrl && p.shift && !p.alt);
        assert_eq!(p.vk, 'W' as u16);
    }

    #[test]
    fn parses_alt_arrow() {
        let p = parse("Alt+Left").unwrap();
        assert!(p.alt && !p.ctrl);
        assert_eq!(p.vk, 0x25);
    }

    #[test]
    fn parses_function_keys_and_oem() {
        assert_eq!(parse("F5").unwrap().vk, 0x74);
        assert_eq!(parse("F11").unwrap().vk, 0x7A);
        assert_eq!(parse("F12").unwrap().vk, 0x7B);
        assert_eq!(parse("Ctrl+Plus").unwrap().vk, 0xBB);
        assert_eq!(parse("Ctrl+Minus").unwrap().vk, 0xBD);
        assert_eq!(parse("Ctrl+0").unwrap().vk, '0' as u16);
    }

    #[test]
    fn parses_digit_hotkeys() {
        assert_eq!(parse("Ctrl+1").unwrap().vk, '1' as u16);
        assert_eq!(parse("Ctrl+8").unwrap().vk, '8' as u16);
        assert_eq!(parse("Ctrl+Shift+N").unwrap().vk, 'N' as u16);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse("").is_none());
        assert!(parse("Ctrl+").is_none());
        assert!(parse("Ctrl+X+Y").is_none());
        assert!(parse("Ctrl+Qq").is_none());
        assert!(parse("Hyper+T").is_none());
    }

    #[test]
    fn builds_table_from_defaults() {
        let specs: Vec<(u16, &str)> = vec![
            (1, "Ctrl+T"),
            (2, "Ctrl+W"),
            (3, "Ctrl+R"),
            (4, "Ctrl+L"),
            (5, "Ctrl+F"),
            (6, "Ctrl+Plus"),
            (7, "Ctrl+Minus"),
            (8, "Ctrl+0"),
        ];
        unsafe {
            let table = build_accel_table(&specs).expect("таблица ускорителей");
            free_accel_table(table);
        }
    }
}
