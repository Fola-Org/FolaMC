//! The host contract, checked against the real component.
//!
//! `lwjgl_contract.txt` is generated from the pinned LWJGL jar by
//! `scripts/android/lwjgl_contract.py` (a class-file reader, no JDK). It
//! lists every `native` the component declares, with its signature, and
//! every function pointer field it reads. These tests fail when the
//! bridge does not implement one of them exactly — the mistake that
//! would otherwise only show up on a device as `UnsatisfiedLinkError`.

use std::collections::BTreeSet;

use folamc_glbridge::jni_bridge::{glfw_functions, native_tables};

const CONTRACT: &str = include_str!("lwjgl_contract.txt");

/// `(class, name, signature)` of every native the component declares.
fn declared_natives() -> BTreeSet<(String, String, String)> {
    CONTRACT
        .lines()
        .filter_map(|line| line.strip_prefix("native "))
        .filter_map(|entry| {
            let mut parts = entry.splitn(3, ' ');
            Some((parts.next()?.to_string(), parts.next()?.to_string(), parts.next()?.to_string()))
        })
        .collect()
}

/// The window function fields the component reads.
fn declared_functions() -> BTreeSet<String> {
    CONTRACT.lines().filter_map(|line| line.strip_prefix("function ").map(str::to_string)).collect()
}

fn text(c: &std::ffi::CStr) -> String {
    String::from_utf8_lossy(c.to_bytes()).into_owned()
}

/// `(class, name, signature)` of every native the bridge implements.
fn implemented_natives() -> BTreeSet<(String, String, String)> {
    native_tables()
        .into_iter()
        .flat_map(|(class, methods)| {
            methods
                .into_iter()
                .map(move |(name, signature, _)| (text(class), text(name), text(signature)))
        })
        .collect()
}

#[test]
fn the_bridge_implements_exactly_the_natives_the_component_declares() {
    let declared = declared_natives();
    let implemented = implemented_natives();
    assert_eq!(declared.len(), 22, "the pinned component declares 22 natives");
    for missing in declared.difference(&implemented) {
        panic!("{}.{}{signature} is declared by the component but not implemented by the bridge", missing.0, missing.1, signature = missing.2);
    }
    for extra in implemented.difference(&declared) {
        panic!("{}.{}{signature} is implemented by the bridge but not declared by the component", extra.0, extra.1, signature = extra.2);
    }
}

#[test]
fn every_window_function_the_component_reads_is_registered() {
    let declared = declared_functions();
    assert_eq!(declared.len(), 11, "the component reads eleven window functions");
    let registered: BTreeSet<&str> = glfw_functions().iter().map(|(name, _)| *name).collect();
    for name in &declared {
        assert!(registered.contains(name.as_str()), "GLFW$Functions.{name} has no host function");
    }
    assert_eq!(registered.len(), declared.len(), "the bridge registers exactly the functions the component reads");
}

#[test]
fn the_contract_is_the_pinned_component() {
    assert!(
        CONTRACT.contains("lwjgl-3.3.3-merged-modules.jar a207df7018110cb5f3982a0b88147e81ece53df555bad4478bf154a06f721fc4"),
        "the contract file was not generated from the pinned jar"
    );
    for class in ["org/lwjgl/glfw/GLFW", "org/lwjgl/glfw/CallbackBridge", "org/lwjgl/opengl/PojavRendererInit"] {
        assert!(declared_natives().iter().any(|(c, _, _)| c == class), "{class} is missing from the contract");
    }
}
