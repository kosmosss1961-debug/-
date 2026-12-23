fn main() {
    let _ = embed_resource::compile("assets/icon.rc", embed_resource::NONE);
    winresource::WindowsResource::new()
        .set("FileDescription", "Стриж — лёгкий браузер для Windows 11")
        .set("ProductName", "Стриж")
        .set("CompanyName", "Strizh")
        .set("LegalCopyright", "© 2026 Strizh. Открытый исходный код (MIT).")
        .set("OriginalFilename", "strizh.exe")
        .set("InternalName", "strizh")
        .set("FileVersion", "1.3.0.0")
        .set("ProductVersion", "1.3.0.0")
        .compile()
        .expect("не удалось встроить ресурсы Windows");
}
