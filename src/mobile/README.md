# FolaMC mobile — the fresh Android foundation

The old Android launcher (the `dayzmc-mobile-java` JNI bridge and the
framework-only APK that shipped under `src/android/`) is gone: its
graphics bridge never finished — the game stopped at window creation —
and its name still carried the launcher's pre-FolaMC one. What replaces
it lives here, small on purpose.

## What this is (and is not)

This crate is the **bridge the next Android launcher builds on** —
nothing more yet. It compiles as a standalone library today, exports a
version handshake the host app can call on startup, and pins the
conventions the real bridge will follow. It is deliberately NOT in the
launcher's cargo workspace (see the root `Cargo.toml`): the desktop
launcher never builds it, and the host app builds it with an Android
target triple of its own.

## The conventions

- **The launcher's data folder is injected, never guessed.** The host
  app creates its private storage and passes it in on startup; the
  desktop's `FOLAMC_HOME` rule has no place on Android. On the core
  side this is `launcher_core::data::set_base_dir` — the one door.
- **The bridge is thin.** UI belongs to the host app (Compose, native
  Android); the bridge exposes launcher-core's flows (instances,
  preparing, launching, accounts) as a small set of functions with plain
  JSON in and plain JSON out, so the host never links Rust types.
- **One home per process.** `set_base_dir` is a once-only pin — the host
  calls it once at startup and the bridge refuses a second home (the
  same rule the desktop runs under).

## Building it into a host app

```
cargo build -p folamc-mobile --target aarch64-linux-android --release
```

produces `libfolamc_mobile.so` for the host app's `jniLibs/`. The NDK
provides the linker; no SDK bootstrap happens here — that mistake is
the old build's, not this one's.

## What comes next

The host app, then the graphics story (the part the old build never
finished), then the Play Store packaging. None of that is this crate's
business until it is.
