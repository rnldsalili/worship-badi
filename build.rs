// rust-i18n reads locales/ while compiling: without this, editing only a .yml wouldn't rebuild.
fn main() {
    println!("cargo:rerun-if-changed=locales");
}
