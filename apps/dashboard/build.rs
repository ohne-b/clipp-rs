fn main() {
    println!("cargo:rerun-if-changed=../../assets/clipp.rc");
    println!("cargo:rerun-if-changed=../../assets/clipp.ico");
    embed_resource::compile("../../assets/clipp.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("embed dashboard icon");
    slint_build::compile_with_config(
        "ui/app.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent-dark".into()),
    )
    .expect("compile dashboard interface");
}
