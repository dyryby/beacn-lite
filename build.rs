use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=assets/beacn-lite.ico");
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let icon = Path::new(&manifest_dir).join("assets").join("beacn-lite.ico");
    let icon = icon.to_string_lossy().replace('\\', "/");
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
    let rc_path = Path::new(&out_dir).join("beacn-lite.rc");
    // Absolute path so rc.exe and windres both find the icon, whatever their cwd is.
    std::fs::write(&rc_path, format!("1 ICON \"{icon}\"\n")).expect("write icon resource script");
    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_optional()
        .expect("compile the Windows exe icon");
}
