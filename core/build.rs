fn main() {
    // The default theme is embedded in the binary
    println!("cargo:rerun-if-changed=themes");
}
