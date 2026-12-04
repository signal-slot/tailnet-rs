fn main() {
    // The `esp_idf_*` configuration flags of the IDF this is built against.
    embuild::espidf::sysenv::output();
    println!("cargo:rustc-check-cfg=cfg(esp_idf_mbedtls_certificate_bundle)");
}
