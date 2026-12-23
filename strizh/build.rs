fn main() {
    let _ = embed_resource::compile("assets/icon.rc", embed_resource::NONE);
    winresource::WindowsResource::new()
        .set("FileDescription", "Стриж — лёгкий браузер")
        .set("ProductName", "Стриж")
        .set("CompanyName", "Strizh")
        .set("FileVersion", "1.0.0.0")
        .set("ProductVersion", "1.0.0.0")
        .compile()
        .expect("не удалось встроить ресурсы Windows");
}
