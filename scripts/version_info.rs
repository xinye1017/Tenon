// 供各程序的 `build.rs` 引入：把图标、Cargo.toml 中的版本与说明写入 Windows 资源。

fn embed_version_info(file_name: &str) {
    use std::{env, fs, path::PathBuf};

    println!("cargo:rerun-if-changed=../../scripts/version_info.rs");
    println!("cargo:rerun-if-changed=../../assets/brand/tenon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let variable = |name: &str| env::var(name).unwrap();
    let numbers = ["MAJOR", "MINOR", "PATCH"]
        .map(|part| variable(&format!("CARGO_PKG_VERSION_{part}")))
        .join(",");
    let version = variable("CARGO_PKG_VERSION");
    let description = variable("CARGO_PKG_DESCRIPTION");
    let icon = PathBuf::from(variable("CARGO_MANIFEST_DIR"))
        .join("../../assets/brand/tenon.ico")
        .display()
        .to_string()
        .replace('\\', "/");
    // 0804/04B0：简体中文，Unicode。
    let source = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 0x1
{{
    BLOCK "StringFileInfo"
    {{
        BLOCK "080404B0"
        {{
            VALUE "FileDescription", "{description}"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "{file_name}"
            VALUE "OriginalFilename", "{file_name}"
            VALUE "ProductName", "Tenon"
            VALUE "ProductVersion", "{version}"
        }}
    }}
    BLOCK "VarFileInfo"
    {{
        VALUE "Translation", 0x0804, 0x04B0
    }}
}}
"#
    );
    let file = PathBuf::from(variable("OUT_DIR")).join("version.rc");
    fs::write(&file, source).unwrap();
    embed_resource::compile(file, embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
