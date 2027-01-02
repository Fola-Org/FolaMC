//! The fresh Android bridge foundation (see the README beside this
//! crate for the conventions).
//!
//! The one thing the host app needs before anything else is the
//! handshake: pin the data folder it owns and ask the bridge what it
//! is. Everything the old mobile-java crate grew (its half-built
//! graphics bridge, its DayzMC name) stays gone; what comes next
//! builds on this floor.

use std::ffi::{c_char, CString};

/// The launcher's data folder — the one the host app pins at startup.
/// A second home is refused the same way the desktop refuses one:
/// one home per process.
#[no_mangle]
pub extern "C" fn folamc_mobile_set_data_dir(dir: *const c_char) -> bool {
    let Some(dir) = (unsafe { dir.as_ref() }) else {
        return false;
    };
    let Ok(dir) = unsafe { std::ffi::CStr::from_ptr(dir) }.to_str() else {
        return false;
    };
    // One home per process: the second pin is ignored (and logged) by
    // the core itself, the same as the desktop's override door.
    launcher_core::data::set_base_dir(std::path::PathBuf::from(dir));
    true
}

/// The bridge's own identity, for the host's startup log: "folamc
/// mobile bridge <version>". The host frees the string with
/// `folamc_mobile_free`.
#[no_mangle]
pub extern "C" fn folamc_mobile_version() -> *mut c_char {
    let version = format!("folamc mobile bridge {}", env!("CARGO_PKG_VERSION"));
    CString::new(version)
        .expect("the version string never carries a zero")
        .into_raw()
}

/// Free a string this bridge handed out.
#[no_mangle]
pub unsafe extern "C" fn folamc_mobile_free(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

/// strlen without linking libc's: the bridge keeps its dependency list
/// as small as its job.
unsafe fn libc_strlen(s: *const c_char) -> usize {
    let mut len = 0;
    while unsafe { *s.add(len) } != 0 {
        len += 1;
    }
    len
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_version_names_the_bridge() {
        let version = unsafe { std::ffi::CStr::from_ptr(super::folamc_mobile_version()) };
        let version = version.to_string_lossy();
        assert!(version.starts_with("folamc mobile bridge "), "{version}");
        assert!(!version.ends_with("UNKNOWN"));
        unsafe { super::folamc_mobile_free(std::ptr::null_mut()) };
    }

    #[test]
    fn a_null_home_is_refused() {
        assert!(!super::folamc_mobile_set_data_dir(std::ptr::null()));
    }
}
