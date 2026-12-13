fn main() {
    println!("cargo::rerun-if-changed=assets/picbook.rc");
    println!("cargo::rerun-if-changed=assets/picbook.ico");
    embed_resource::compile("assets/picbook.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap_or_else(|e| panic!("{e}"));
}
