# FolaMC mobile Java engine (`src/android/lib/mobile-java`)

Runs Minecraft: Java Edition's JVM on mobile — the "Java engine" half of the
launcher's Android story (the Rust engine half is the Horizon port under
[`Horizon/`](../../../../Horizon/README.md)).

- **Plan**: [`dplan/2026-12-17-mobile-java-engine.md`](../../../../dplan/2026-12-17-mobile-java-engine.md)
- **Prior art**: [`docs/prior-art.md`](docs/prior-art.md) (PojavLauncher,
  FCL, Boardwalk)
- **Phase status**: [`docs/phases.md`](docs/phases.md)

The crate (`folamc-mobile`) is intentionally dependency-free at P0: it
models the pipeline — runtime catalog, bundle provisioning layout, JVM spec,
JNI bridge traits, input bridge, renderer selection — so desktop CI and the
Android NDK build both compile it before the FFI layers land in P2+.

```bash
cargo check   # from this directory
cargo test    # catalog boundaries, memory formatting, …
```
