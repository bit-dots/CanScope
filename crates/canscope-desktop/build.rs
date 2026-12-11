fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    println!("cargo:rerun-if-changed=windows.rc");
    println!("cargo:rerun-if-changed=../../assets/icons/windows-round/app.ico");
    embed_resource::compile("windows.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("failed to embed the Windows application icon");
}
