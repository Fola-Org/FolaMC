//! The version identity's baking step for the screens crate — this crate
//! compiles `src/version.rs` (via #[path]), which reads FOLAMC_VERSION /
//! FOLAMC_VERID at COMPILE time through `option_env!`, so the workflow's
//! Version String + VersionID inputs land in the shipped binary with no
//! runtime environment needed.
//!
//! Cargo does not fingerprint `option_env!` on its own: with a warm
//! target cache (rust-cache in CI) a re-dispatch with a new identity
//! would reuse the old .rlib and ship a STALE version. Re-emitting the
//! variables as `cargo:rustc-env` makes any change a build-script OUTPUT
//! change — cargo recompiles the crate and the new identity bakes in.

fn main() {
    println!("cargo:rerun-if-env-changed=FOLAMC_VERSION");
    println!("cargo:rerun-if-env-changed=FOLAMC_VERID");
    if let Ok(value) = std::env::var("FOLAMC_VERSION") {
        println!("cargo:rustc-env=FOLAMC_VERSION={value}");
    }
    if let Ok(value) = std::env::var("FOLAMC_VERID") {
        println!("cargo:rustc-env=FOLAMC_VERID={value}");
    }

    // One more variable read through `option_env!` (lib.rs's
    // `env_switch_on`), under the same rule: unset, or set to anything but
    // exactly "1", means off. The value is always one of "1" or "0" — never
    // left out — so turning the variable on or off changes this script's
    // output and a warm cache rebuilds the crate instead of shipping the
    // other build.
    println!("cargo:rerun-if-env-changed=BUILD_OFFLINE");
    let on = matches!(std::env::var("BUILD_OFFLINE"), Ok(value) if value == "1");
    println!("cargo:rustc-env=BUILD_OFFLINE={}", u8::from(on));
}
