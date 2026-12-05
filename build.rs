fn main() {
    // On an ESP-IDF build, the `esp_idf_*` configuration flags of the IDF
    // this is built against.
    #[cfg(feature = "esp")]
    embuild::espidf::sysenv::output();
    println!("cargo:rustc-check-cfg=cfg(esp_idf_mbedtls_certificate_bundle)");
}
