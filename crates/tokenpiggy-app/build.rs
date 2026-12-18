fn main() {
    println!("cargo:rerun-if-changed=assets/TokenPiggy.ico");
    println!("cargo:rerun-if-changed=tokenpiggy.rc");
    println!("cargo:rerun-if-changed=windows/tokenpiggy.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("tokenpiggy.rc", embed_resource::NONE)
            .manifest_required()
            .expect("compile the TokenPiggy Windows icon and manifest");
    }
}
