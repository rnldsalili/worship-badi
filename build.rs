fn main() {
    // rust-i18n reads locales/ while compiling: without this, editing only a .yml wouldn't rebuild.
    println!("cargo:rerun-if-changed=locales");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resources();
        // The main thread's stack, as large as on macOS and Linux: a debug build overflows Windows' 1 MB as it starts.
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}

/// No manifest: GPUI links its own (per-monitor DPI awareness, common controls 6, asInvoker), and an .exe takes one.
fn windows_resources() {
    use embed_resource::CompilationResult;
    println!("cargo:rerun-if-changed=assets/icon/app.ico");
    let env = |key: &str| std::env::var(key).unwrap_or_default();
    let (major, minor, patch, version) =
        (env("CARGO_PKG_VERSION_MAJOR"), env("CARGO_PKG_VERSION_MINOR"), env("CARGO_PKG_VERSION_PATCH"), env("CARGO_PKG_VERSION"));
    // Numbers instead of winver.h names: llvm-rc (the cross-check from a Mac) runs without a preprocessor.
    // FILEOS 0x40004 = VOS_NT_WINDOWS32, FILETYPE 1 = VFT_APP, 0x409/1200 = US English, Unicode. Icon 1 is
    // the one Explorer shows and GPUI loads for its windows.
    let rc = format!(
        r#"1 ICON "app.ico"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Worship Badi"
      VALUE "FileDescription", "Worship Badi"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "worship-badi"
      VALUE "LegalCopyright", "GNU GPL, version 3"
      VALUE "OriginalFilename", "worship-badi.exe"
      VALUE "ProductName", "Worship Badi"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    // Beside the script, where both rc.exe and llvm-rc look: no paths to quote in it.
    let out = std::path::PathBuf::from(env("OUT_DIR"));
    std::fs::copy("assets/icon/app.ico", out.join("app.ico")).expect("can't copy assets/icon/app.ico");
    std::fs::write(out.join("worship-badi.rc"), rc).expect("can't write the resource script");
    match embed_resource::compile(out.join("worship-badi.rc"), embed_resource::NONE) {
        CompilationResult::Ok | CompilationResult::NotWindows => {}
        // A shipped .exe must have its icon; a debug cross-check without llvm-rc may go on without.
        failed if env("PROFILE") == "release" => panic!("can't embed the Windows icon and version info: {failed}"),
        skipped => println!("cargo:warning=no icon or version info in this Windows build: {skipped}"),
    }
}
