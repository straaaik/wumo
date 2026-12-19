fn main() {
    println!("cargo:rerun-if-changed=thumbnail.def");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Экспорты вызываются загрузчиком COM, их не включаем в библиотеку импорта.
        let exports = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("thumbnail.def");
        println!("cargo:rustc-cdylib-link-arg=/DEF:{}", exports.display());
    }
}
