fn main() {
    println!("cargo:rerun-if-changed=assets/TokenPig.ico");
    println!("cargo:rerun-if-changed=tokenpig.rc");
    println!("cargo:rerun-if-changed=windows/tokenpig.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("tokenpig.rc", embed_resource::NONE)
            .manifest_required()
            .expect("compile the TokenPig Windows icon and manifest");
    }
}
