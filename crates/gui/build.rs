fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out_dir = std::env::var("OUT_DIR").unwrap();
        let res_obj = format!("{}/app_res.o", out_dir);
        let status = std::process::Command::new("x86_64-w64-mingw32-windres")
            .args(["app.rc", "-O", "coff", "-o", &res_obj])
            .status()
            .or_else(|_| {
                std::process::Command::new("windres")
                    .args(["app.rc", "-O", "coff", "-o", &res_obj])
                    .status()
            })
            .expect("windres not found");
        assert!(status.success(), "windres failed");
        println!("cargo:rustc-link-arg={}", res_obj);
        println!("cargo:rerun-if-changed=app.rc");
        println!("cargo:rerun-if-changed=assets/app.ico");
    }
}
