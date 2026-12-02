fn main() {
    // The password hash is baked in at compile time; rebuild when it changes.
    println!("cargo:rerun-if-env-changed=REGSCAN_PASSWORD_HASH");
}
