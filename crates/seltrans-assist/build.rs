fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=icon.rc");
        println!("cargo:rerun-if-changed=../../src-tauri/icons/icon.ico");
        embed_resource::compile_for(
            "icon.rc",
            ["seltrans-assist", "seltrans-login"],
            embed_resource::NONE,
        )
        .manifest_required()
        .expect("failed to embed the Windows application icon");
    }
}
