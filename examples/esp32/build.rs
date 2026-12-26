fn main() {
    // The linker script of esp-hal
    println!("cargo:rustc-link-arg=-Tlinkall.x");
}
