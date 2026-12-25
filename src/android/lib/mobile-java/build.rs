//! The version identity's baking step for the Android library — this
//! crate compiles `src/version.rs` (via #[path]), which reads
//! FOLAMC_VERSION / FOLAMC_VERID at COMPILE time through `option_env!`,
//! so the workflow's Version String + VersionID inputs land in the
//! shipped .so with no runtime environment needed.
//!
//! Cargo does not fingerprint `option_env!` on its own: with a warm
//! target cache a re-dispatch with a new identity would reuse the old
//! .rlib and ship a STALE version. Re-emitting the variables as
//! `cargo:rustc-env` makes any change a build-script OUTPUT change —
//! cargo recompiles the crate and the new identity bakes in.

fn main() {
    println!("cargo:rerun-if-env-changed=FOLAMC_VERSION");
    println!("cargo:rerun-if-env-changed=FOLAMC_VERID");
    if let Ok(value) = std::env::var("FOLAMC_VERSION") {
        println!("cargo:rustc-env=FOLAMC_VERSION={value}");
    }
    if let Ok(value) = std::env::var("FOLAMC_VERID") {
        println!("cargo:rustc-env=FOLAMC_VERID={value}");
    }
}
