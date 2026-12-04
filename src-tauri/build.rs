fn main() {
    // 图标更新后必须重跑构建脚本，否则 Windows 资源会复用旧图标
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
