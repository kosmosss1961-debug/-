fn main() {
    let _ = embed_resource::compile("assets/icon.rc", embed_resource::NONE);

    // Манифест: визуальные стили Common-Controls v6 (современный вид
    // вместо «Windows XP») и Per-Monitor DPI awareness.
    let manifest = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Strizh" version="1.6.0.0" processorArchitecture="*"/>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>"#;

    winresource::WindowsResource::new()
        .set("FileDescription", "Стриж — лёгкий браузер для Windows 11")
        .set("ProductName", "Стриж")
        .set("CompanyName", "Strizh")
        .set("LegalCopyright", "© 2026 Strizh. Открытый исходный код (MIT).")
        .set("OriginalFilename", "strizh.exe")
        .set("InternalName", "strizh")
        .set("FileVersion", "1.6.0.0")
        .set("ProductVersion", "1.6.0.0")
        .set_manifest(manifest)
        .compile()
        .expect("не удалось встроить ресурсы Windows");
}
