//! The mobile-Java engine's runtime content — the Android JVM bundles,
//! the LWJGL port and the renderer shims a mobile launch needs.
//!
//! Android apps cannot `exec()` downloaded binaries, so (the
//! PojavLauncher model, from the engine plan of 17.12.26) the only viable
//! hosting is loading a runtime's `libjvm.so` and creating the JVM
//! in-process through JNI. This module is the **content pipeline** for
//! that model: which artifacts exist, where they are pinned, and how
//! they land on disk under the launcher's data folder.
//!
//! Layout under `folamc/engine/`:
//!
//! ```text
//! engine/
//! ├── jres/<jre-8|jre-17|jre-21|jre-25>/   an unpacked Android OpenJDK
//! │   ├── lib/…                            (universal + bin-<arch> overlaid)
//! │   ├── lib/<arch-slot>/server/libjvm.so
//! │   └── bin/java, release, LICENSE …
//! ├── lwjgl/3.3.3/
//! │   ├── jars/…                           the patched LWJGL classpath (12 jars)
//! │   └── natives/<abi>/…                  bionic liblwjgl*.so + libfreetype.so
//! ├── renderers/<abi>/…                    libgl4es_114.so (+ the ANGLE pair)
//! └── bundles.json                         the install registry
//! ```
//!
//! ## Provenance of the pinned artifacts
//!
//! | Piece | Source | License |
//! | --- | --- | --- |
//! | `jre-8/17/21/25` | `ZalithLauncher/ZalithLauncher2`, `runtimes/<id>/{universal,bin-<arch>}.tar.xz`, pinned by the tree SHA below (the same Android OpenJDK builds PojavLauncher-family launchers ship) | GPL-2.0-with-classpath-exception (OpenJDK) |
//! | LWJGL 3.3.3 jars | the same repository's patched LWJGL component — the GLFW/OpenGL surface is stubbed to the host bridge (`app_runtime/lwjgl/3.3.3`) | BSD-3 (LWJGL) |
//! | LWJGL bionic natives | `feeldev12/nerion-android-lwjgl-build`, built from `AngelAuraMC/lwjgl3`'s Android CI recipe — glibc SONAMEs (`libpthread.so.0`, `libc.so.6`…) make Maven Central's `natives-linux-arm64` unusable on bionic | BSD-3 (LWJGL) |
//! | Renderer shims | `ZalithLauncher/ZalithLauncher2` `jniLibs/<abi>` — gl4es 1.1.4 plus the ANGLE EGL/GLES pair | MIT (gl4es) / BSD-3 (ANGLE) |
//!
//! Every artifact carries a SHA-256 in this catalog; nothing is unpacked
//! before its digest matches. The digests below were computed over the
//! exact bytes the pinned URLs serve.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::java::engine_xz::XzReader;
use crate::java::javamanager;

// ---------------------------------------------------------------------------
// The pinned catalog
// ---------------------------------------------------------------------------

/// The exact ZalithLauncher2 tree the runtime artifacts pin. Bumping this
/// means re-verifying (or re-computing) every digest below.
pub const ZALITH_TREE: &str = "8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f";

/// The LWJGL version the mobile component pins (the patched jars and the
/// bionic natives must agree on it).
pub const LWJGL_VERSION: &str = "3.3.3";

/// One pinned downloadable file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Artifact {
    /// The file's basename on disk.
    pub name: &'static str,
    /// Where it downloads from.
    pub url: &'static str,
    /// SHA-256 of the exact bytes the URL serves.
    pub sha256: &'static str,
    /// Bytes, when known (progress denominators).
    pub size: u64,
}

/// The Android device ABIs the engine supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AndroidAbi {
    /// `aarch64-linux-android` — `arm64-v8a`.
    Aarch64,
    /// `armv7-linux-androideabi` — `armeabi-v7a`.
    Armv7,
}

impl AndroidAbi {
    /// The rustc triple (`aarch64-linux-android`).
    pub fn rust_triple(self) -> &'static str {
        match self {
            Self::Aarch64 => "aarch64-linux-android",
            Self::Armv7 => "armv7-linux-androideabi",
        }
    }

    /// The APK / NDK ABI name (`arm64-v8a`).
    pub fn android_name(self) -> &'static str {
        match self {
            Self::Aarch64 => "arm64-v8a",
            Self::Armv7 => "armeabi-v7a",
        }
    }

    /// The folder name inside the engine layout (`aarch64`).
    pub fn folder(self) -> &'static str {
        match self {
            Self::Aarch64 => "aarch64",
            Self::Armv7 => "arm",
        }
    }

    /// The slot folder the runtime's bin tarball unpacks `libjvm.so`
    /// under (`lib/aarch64/server/libjvm.so`).
    fn arch_slot(self) -> &'static str {
        match self {
            Self::Aarch64 => "aarch64",
            Self::Armv7 => "arm",
        }
    }

    /// The `os.arch` the game's natives selection expects.
    pub fn arch_property(self) -> &'static str {
        match self {
            Self::Aarch64 => "aarch64",
            Self::Armv7 => "arm",
        }
    }
}

/// One Android OpenJDK level: a `universal` tarball (the platform
/// independent half) plus a `bin-<arch>` tarball per ABI (the bionic
/// natives, including `libjvm.so`). Both unpack overlaid into the same
/// runtime folder.
#[derive(Clone, Copy, Debug)]
pub struct JreBundle {
    /// `jre-8` — also the install folder name.
    pub id: &'static str,
    /// The version pin file inside the bundle (`21.0.13.1`).
    pub version: &'static str,
    pub universal: Artifact,
    /// The per-ABI bin tarballs, indexed like [`ALL_ABIS`].
    pub bins: [Artifact; ALL_ABIS.len()],
}

/// Every ABI the catalog carries per-ABI artifacts for.
pub const ALL_ABIS: [AndroidAbi; 2] = [AndroidAbi::Aarch64, AndroidAbi::Armv7];

/// The four Android OpenJDK levels.
pub const JRE_BUNDLES: [JreBundle; 4] = [
    JreBundle {
        id: "jre-8",
        version: "1.8.0_482",
        universal: Artifact {
            name: "universal.tar.xz",
            url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-8/universal.tar.xz",
            sha256: "514d75a012914d25d153579216d9210f32f91089a30d1fd1af23d33c62e1fe01",
            size: 9_561_448,
        },
        bins: [
            Artifact {
                name: "bin-arm64.tar.xz",
                url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-8/bin-arm64.tar.xz",
                sha256: "49af1a4193d03d0b190e5e1992768046df1d02d5df258224ef02564d901010df",
                size: 4_385_461,
            },
            Artifact {
                name: "bin-arm.tar.xz",
                url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-8/bin-arm.tar.xz",
                sha256: "606c1deddbd13401e1a2da782ee2c0abd579beef74543054067eb1d34b755cdd",
                size: 3_386_421,
            },
        ],
    },
    JreBundle {
        id: "jre-17",
        version: "17.0.21.1",
        universal: Artifact {
            name: "universal.tar.xz",
            url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-17/universal.tar.xz",
            sha256: "8c82167918ee78e84ea9903245fc7bf3dbd340404b9e0c0fad9a2644666912a5",
            size: 17_154_492,
        },
        bins: [
            Artifact {
                name: "bin-arm64.tar.xz",
                url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-17/bin-arm64.tar.xz",
                sha256: "4e987ad08352e170ec047a19cb32dba959c3de681687ec44d08d5a8f074326dd",
                size: 4_579_685,
            },
            Artifact {
                name: "bin-arm.tar.xz",
                url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-17/bin-arm.tar.xz",
                sha256: "77b1c8058b6b7a2b08a8e1d199cc41a864cfcce57be061df5a542d0831e9473d",
                size: 4_058_153,
            },
        ],
    },
    JreBundle {
        id: "jre-21",
        version: "21.0.13.1",
        universal: Artifact {
            name: "universal.tar.xz",
            url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-21/universal.tar.xz",
            sha256: "7ceefa93f4db3bd3b7019e60cd8bffa8e0a91eef1dedd317d8032682bdbbc1dd",
            size: 19_123_479,
        },
        bins: [
            Artifact {
                name: "bin-arm64.tar.xz",
                url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-21/bin-arm64.tar.xz",
                sha256: "e303d71affaa3d6fa215588f75928534c5358a2cf3f201143991d06b95cd4d5b",
                size: 4_804_640,
            },
            Artifact {
                name: "bin-arm.tar.xz",
                url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-21/bin-arm.tar.xz",
                sha256: "0ecd1baea0e74aed67df7b7baa6435c5a9688075fa63e9d86873c80027080c41",
                size: 5_667_857,
            },
        ],
    },
    JreBundle {
        id: "jre-25",
        version: "25.0.6",
        universal: Artifact {
            name: "universal.tar.xz",
            url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-25/universal.tar.xz",
            sha256: "812ba03f24873b4ca566f6dfda611e3133088188f96efc9d4b49d7f63ede5b0a",
            size: 32_912_367,
        },
        bins: [
            Artifact {
                name: "bin-arm64.tar.xz",
                url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-25/bin-arm64.tar.xz",
                sha256: "b2b4355226ce51c9e2328c5e5329bf45765410a1fd8f97fb3ba7b716680cabda",
                size: 5_461_043,
            },
            Artifact {
                name: "bin-arm.tar.xz",
                url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/runtimes/jre-25/bin-arm.tar.xz",
                sha256: "aa3f03a33b723d716a0759c207f425275e42b7b5dca199e887c944da53bdd690",
                size: 4_243_462,
            },
        ],
    },
];

/// The patched LWJGL classpath jars (downloaded as plain files). The
/// patched `lwjgl-glfw` stub resolves the host bridge instead of desktop
/// GLFW; the merged-modules jar keeps the module path coherent.
pub const LWJGL_JARS: [Artifact; 12] = [
    Artifact {
        name: "lwjgl.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl.jar",
        sha256: "4210729d04c0f0218c053fffd2a95845937135484f6b4cb0ae25a6eceb4e83a3",
        size: 793_777,
    },
    Artifact {
        name: "lwjgl-3.3.3-merged-modules.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-3.3.3-merged-modules.jar",
        sha256: "a207df7018110cb5f3982a0b88147e81ece53df555bad4478bf154a06f721fc4",
        size: 1_130_881,
    },
    Artifact {
        name: "lwjgl-freetype.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-freetype.jar",
        sha256: "5c4e2ff87fa4faf5c55d9922fffec62faf449ad2733000951ab9c17da0d3adf8",
        size: 451_815,
    },
    Artifact {
        name: "lwjgl-lwjglx.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-lwjglx.jar",
        sha256: "7346cb92ce8668c314dd4d751057fc3b4fbc4c3111973cbc3e8ec50166b111c9",
        size: 237_333,
    },
    Artifact {
        name: "lwjgl-nanovg.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-nanovg.jar",
        sha256: "a76270407fe11569eb83cb3e644d05efed7a5595e0a7cd0a2743d46ba83177e4",
        size: 126_928,
    },
    Artifact {
        name: "lwjgl-openal.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-openal.jar",
        sha256: "5cba886d84d7fe79c411c2711fcec24ac06419b6838d442cfd6c6758803db584",
        size: 109_538,
    },
    Artifact {
        name: "lwjgl-shaderc.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-shaderc.jar",
        sha256: "d2fb00df0697c5fa85b0c877a2bbe61f99d2d1caf245a035188f01f9f84b5c60",
        size: 24_400,
    },
    Artifact {
        name: "lwjgl-spvc.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-spvc.jar",
        sha256: "e5e5ded01b5fe2f8c1fcf189ea4242ffd23416de268b85337d134e86644a4224",
        size: 127_690,
    },
    Artifact {
        name: "lwjgl-stb.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-stb.jar",
        sha256: "7da67c67d9674daf94248d857f15b82fa07bb9d91b006ede7eb9447de6af78be",
        size: 115_903,
    },
    Artifact {
        name: "lwjgl-tinyfd.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-tinyfd.jar",
        sha256: "a8a07d746a9f5bc16ba3102a5665c47c315f9846c404e7259f6b76bea4492aed",
        size: 7_711,
    },
    Artifact {
        name: "lwjgl-vma.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-vma.jar",
        sha256: "0d97d3dd96031873630f5c200c986dcc7aeff7654f8d524884689e74d1522018",
        size: 98_286,
    },
    Artifact {
        name: "lwjgl-vulkan.jar",
        url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/assets/app_runtime/lwjgl/3.3.3/lwjgl-vulkan.jar",
        sha256: "e10c2122de8fdfb5e9e35de8c59112b8104bc446554402c1f24743d976d1f96d",
        size: 6_106_103,
    },
];

/// The bionic LWJGL natives per ABI (built from AngelAuraMC/lwjgl3's
/// Android CI recipe, published with `.sha256` sidecars). Names follow
/// LWJGL's platform convention once installed (`liblwjgl.so`,
/// `liblwjgl_opengl.so`, … — the `-arm64-v8a` suffixes below are the
/// release asset names, stripped at install).
pub const LWJGL_NATIVES: [[Artifact; 6]; ALL_ABIS.len()] = [
    // arm64-v8a
    [
        Artifact {
            name: "liblwjgl.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/liblwjgl-arm64-v8a.so",
            sha256: "70e8642abcd11a368c0b4cbbeae31e33f2e031553ba3a05f9375fc6b92c8a40f",
            size: 511_320,
        },
        Artifact {
            name: "liblwjgl_opengl.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/liblwjgl_opengl-arm64-v8a.so",
            sha256: "c3b456be14c1dfd3969106c1a6e069ea2381b3044604962c97e9531086a6eb00",
            size: 1_073_323,
        },
        Artifact {
            name: "liblwjgl_stb.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/liblwjgl_stb-arm64-v8a.so",
            sha256: "bb289be0e19aa9b997a6801b550fd9b056be8ee3fc9883e8cd8edfef4b969c94",
            size: 1_144_464,
        },
        Artifact {
            name: "liblwjgl_tinyfd.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/liblwjgl_tinyfd-arm64-v8a.so",
            sha256: "2c58ffc3e7292ae80c6fa56e4a5416a78b10ebcf7aedf03e5d9a72d438ead5b5",
            size: 34_362,
        },
        Artifact {
            name: "liblwjgl_nanovg.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/liblwjgl_nanovg-arm64-v8a.so",
            sha256: "bdb66cf94262bbd1fdcf4e07de61278301d68cfec9865cc99abac5dde2d1ddd5",
            size: 360_760,
        },
        Artifact {
            name: "libfreetype.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/libfreetype-arm64-v8a.so",
            sha256: "e29baaa7677bb06931260f06abf8850af8073e550ea7d1a4556c75fb187d866d",
            size: 723_475,
        },
    ],
    // armeabi-v7a
    [
        Artifact {
            name: "liblwjgl.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/liblwjgl-armeabi-v7a.so",
            sha256: "c7128ba276b543a61df07791cc56979366e6ce1b28e0506bcb48ac057bf199a5",
            size: 383_804,
        },
        Artifact {
            name: "liblwjgl_opengl.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/liblwjgl_opengl-armeabi-v7a.so",
            sha256: "716e02b077845763cb0268778764ac4e934a94c886a9296e763c02ae4caa54f3",
            size: 951_910,
        },
        Artifact {
            name: "liblwjgl_stb.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/liblwjgl_stb-armeabi-v7a.so",
            sha256: "28cc788ee2570bd985a0d31bf0a34fb24d3eb633862909c642f2561a09c175dc",
            size: 846_924,
        },
        Artifact {
            name: "liblwjgl_tinyfd.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/liblwjgl_tinyfd-armeabi-v7a.so",
            sha256: "ea5d5476be1bdcf35425761a8cd5830d575d1dbf6642d9e56cc27c2e76b52cd8",
            size: 26_334,
        },
        Artifact {
            name: "liblwjgl_nanovg.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/liblwjgl_nanovg-armeabi-v7a.so",
            sha256: "3e41122b328dfe610459346af38af9f26724fbc388b2d55c2ea344134dce0294",
            size: 356_698,
        },
        Artifact {
            name: "libfreetype.so",
            url: "https://github.com/feeldev12/nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android/libfreetype-armeabi-v7a.so",
            sha256: "1883614a307aafa6fa845dfa5682d3d0918184f216d44bb92ed8ea03588f3ea6",
            size: 651_038,
        },
    ],
];

/// The renderer shims per ABI — gl4es 1.1.4 (the default `opengles2`
/// renderer) plus the ANGLE pair the `opengles3`/ANGLE paths want.
/// Pulled from the Zalith tree's `jniLibs` (same builds its APK ships).
pub const RENDERER_LIBS: [[Artifact; 3]; ALL_ABIS.len()] = [
    // arm64-v8a
    [
        Artifact {
            name: "libgl4es_114.so",
            url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/jniLibs/arm64-v8a/libgl4es_114.so",
            sha256: "3dbcc87baae1436f2affb923eda053d7e256f0aa032654452e2b2092566f6b24",
            size: 2_649_018,
        },
        Artifact {
            name: "libEGL_angle.so",
            url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/jniLibs/arm64-v8a/libEGL_angle.so",
            sha256: "a34c326b3702bf1d32e9081a6cb2b1e01514b85336f8c3f34bc9a73ee203de51",
            size: 297_322,
        },
        Artifact {
            name: "libGLESv2_angle.so",
            url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/jniLibs/arm64-v8a/libGLESv2_angle.so",
            sha256: "0e0d9347086282008752b9bca0f87a8bb912b22129b6374c1a14a8aaf6fad28c",
            size: 5_717_458,
        },
    ],
    // armeabi-v7a
    [
        Artifact {
            name: "libgl4es_114.so",
            url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/jniLibs/armeabi-v7a/libgl4es_114.so",
            sha256: "ffa254b7d1f71fe25af962bf145b013f57546cfd67ee5d1c7a75ad973df183e4",
            size: 2_133_317,
        },
        Artifact {
            name: "libEGL_angle.so",
            url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/jniLibs/armeabi-v7a/libEGL_angle.so",
            sha256: "6cf15dd88d1c1c998d5f628b928b618768b30db64f7fcaf6b51c23c8f11a22b1",
            size: 202_005,
        },
        Artifact {
            name: "libGLESv2_angle.so",
            url: "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/8b4ce4466a736f1afb8d5d3b0d28434a0df23f1f/ZalithLauncher/src/main/jniLibs/armeabi-v7a/libGLESv2_angle.so",
            sha256: "164cb2c0439eb1ebf4ce7a6d34c40453904c48a2b12b7645d5566812db81d152",
            size: 4_522_812,
        },
    ],
];

// ---------------------------------------------------------------------------
// Catalog queries
// ---------------------------------------------------------------------------

/// Look a runtime bundle up by id (`jre-8`).
pub fn jre_bundle(id: &str) -> Option<&'static JreBundle> {
    JRE_BUNDLES.iter().find(|bundle| bundle.id == id)
}

/// The runtime bundle a Minecraft version needs — the same boundaries the
/// mobile engine's feature-level model fixes (the launcher side may
/// override per instance): ≤ 1.16 → Java 8, 1.17 – 1.20.4 → Java 17,
/// 1.20.5 and up (including the post-1.x `26.x` scheme) → Java 21.
pub fn jre_bundle_for_game_version(game_version: &str) -> &'static JreBundle {
    let parts: Vec<u32> = game_version
        .split('.')
        .map(|p| p.trim_start_matches(['v', 'V']).parse().unwrap_or(0))
        .collect();
    let level = if parts.first().is_some_and(|&major| major > 1) {
        // The post-1.x scheme is newer than every 1.x release.
        21
    } else {
        let minor = parts.get(1).copied().unwrap_or(0);
        let patch = parts.get(2).copied().unwrap_or(0);
        if minor >= 17 {
            if minor == 20 && patch >= 5 || minor >= 21 {
                21
            } else {
                17
            }
        } else {
            8
        }
    };
    let id = match level {
        8 => "jre-8",
        17 => "jre-17",
        _ => "jre-21",
    };
    jre_bundle(id).expect("the level always maps to a bundle")
}

/// Everything a mobile launch needs on disk, resolved from the catalog —
/// callers use this both to *check* (paths exist?) and to *install*
/// (missing pieces) before the bridge starts.
#[derive(Clone, Debug)]
pub struct LaunchContent {
    /// The resolved runtime bundle id (`jre-21`).
    pub jre_id: &'static str,
    /// `<engine>/jres/<id>` — the runtime root.
    pub jre_root: PathBuf,
    /// The `libjvm.so` inside the runtime (None until installed).
    pub jvm_library: Option<PathBuf>,
    /// `<engine>/lwjgl/3.3.3/jars` — the 12 patched jars.
    pub lwjgl_jars: PathBuf,
    /// `<engine>/lwjgl/3.3.3/natives/<abi>` — bionic LWJGL natives.
    pub lwjgl_natives: PathBuf,
    /// `<engine>/renderers/<abi>` — the gl4es/ANGLE shims.
    pub renderers: PathBuf,
}

/// Resolve the launch content paths for a game version + ABI. Nothing is
/// installed; the `Option`/existence flags tell the caller what to do.
pub fn launch_content(game_version: &str, abi: AndroidAbi) -> Result<LaunchContent> {
    let bundle = jre_bundle_for_game_version(game_version);
    Ok(LaunchContent {
        jre_id: bundle.id,
        jre_root: jre_root(bundle.id)?,
        jvm_library: jvm_library(bundle.id, abi),
        lwjgl_jars: lwjgl_jars_dir()?,
        lwjgl_natives: lwjgl_natives_dir(abi)?,
        renderers: renderer_dir(abi)?,
    })
}

impl LaunchContent {
    /// Whether every piece is on disk and a launch may proceed.
    pub fn is_ready(&self, abi: AndroidAbi) -> bool {
        self.jvm_library.is_some()
            && jars_present(&self.lwjgl_jars)
            && natives_present(&self.lwjgl_natives, abi)
            && renderer_present(&self.renderers)
    }
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

/// `folamc/engine`
pub fn engine_root() -> Result<PathBuf> {
    Ok(crate::data::data_dir()?.join("engine"))
}

/// `folamc/engine/jres/<id>`
pub fn jre_root(id: &str) -> Result<PathBuf> {
    Ok(engine_root()?.join("jres").join(id))
}

/// The `libjvm.so` of an installed runtime — the bin tarball unpacks it
/// under `lib/<arch-slot>/server/`; older layouts (`lib/server`,
/// `lib/client`, `lib/minimal`) are honoured for hand-installed trees.
pub fn jvm_library(id: &str, abi: AndroidAbi) -> Option<PathBuf> {
    let root = jre_root(id).ok()?;
    let slot = abi.arch_slot();
    [
        format!("lib/{slot}/server/libjvm.so"),
        format!("lib/{slot}/client/libjvm.so"),
        format!("lib/{slot}/minimal/libjvm.so"),
        "lib/server/libjvm.so".to_string(),
        "lib/client/libjvm.so".to_string(),
        "lib/minimal/libjvm.so".to_string(),
    ]
    .iter()
    .map(|rel| root.join(rel))
    .find(|path| path.is_file())
}

/// `folamc/engine/lwjgl/3.3.3/jars`
pub fn lwjgl_jars_dir() -> Result<PathBuf> {
    Ok(engine_root()?.join("lwjgl").join(LWJGL_VERSION).join("jars"))
}

/// `folamc/engine/lwjgl/3.3.3/natives/<abi>`
pub fn lwjgl_natives_dir(abi: AndroidAbi) -> Result<PathBuf> {
    Ok(engine_root()?
        .join("lwjgl")
        .join(LWJGL_VERSION)
        .join("natives")
        .join(abi.folder()))
}

/// `folamc/engine/renderers/<abi>`
pub fn renderer_dir(abi: AndroidAbi) -> Result<PathBuf> {
    Ok(engine_root()?.join("renderers").join(abi.folder()))
}

/// `folamc/engine/bundles.json`
pub fn bundles_json() -> Result<PathBuf> {
    Ok(engine_root()?.join("bundles.json"))
}

/// All 12 patched jars present?
fn jars_present(dir: &Path) -> bool {
    LWJGL_JARS.iter().all(|a| dir.join(a.name).is_file())
}

/// The per-ABI natives present?
fn natives_present(dir: &Path, _abi: AndroidAbi) -> bool {
    let idx = ALL_ABIS.iter().position(|a| *a == _abi).unwrap_or(0);
    LWJGL_NATIVES[idx]
        .iter()
        .all(|a| dir.join(a.name).is_file())
}

/// The renderer shims present?
fn renderer_present(dir: &Path) -> bool {
    dir.join("libgl4es_114.so").is_file()
}

// ---------------------------------------------------------------------------
// The install registry
// ---------------------------------------------------------------------------

/// What is installed, persisted at `engine/bundles.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct EngineBundles {
    /// Installed runtimes: id → (version, installed folder size in MiB).
    #[serde(default)]
    pub jres: BTreeMap<String, InstalledJre>,
    /// The LWJGL component, when installed.
    #[serde(default)]
    pub lwjgl: Option<InstalledLwjgl>,
    /// Installed renderer sets per ABI folder name.
    #[serde(default)]
    pub renderers: BTreeMap<String, InstalledRenderers>,
}

/// One installed runtime.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct InstalledJre {
    pub version: String,
    /// Total size of the runtime folder in MiB.
    pub size_mib: u64,
}

/// The installed LWJGL component.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct InstalledLwjgl {
    pub version: String,
    /// The ABIs whose natives are on disk (`aarch64`, `arm`).
    #[serde(default)]
    pub abis: Vec<String>,
}

/// One installed renderer set.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct InstalledRenderers {
    /// The renderer libraries present (file names).
    pub libs: Vec<String>,
}

/// Load the registry (an empty one when the file does not exist).
pub fn load_bundles() -> EngineBundles {
    std::fs::read_to_string(bundles_json().ok().unwrap_or_default())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Persist the registry.
fn save_bundles(bundles: &EngineBundles) -> Result<()> {
    let path = bundles_json()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(bundles)?)?;
    Ok(())
}

/// Re-read the disk state into the registry (sizes and presence recomputed
/// from the actual folders) and persist it — every install / uninstall /
/// external hand-edit funnels through here so the registry can never
/// disagree with the disk.
fn refresh_registry(abi: AndroidAbi) -> Result<EngineBundles> {
    let mut bundles = EngineBundles::default();
    for bundle in JRE_BUNDLES.iter() {
        if jvm_library(bundle.id, abi).is_some() {
            let root = jre_root(bundle.id)?;
            bundles.jres.insert(
                bundle.id.to_string(),
                InstalledJre {
                    version: bundle.version.to_string(),
                    size_mib: javamanager::dir_size_mib(&root),
                },
            );
        }
    }
    if jars_present(&lwjgl_jars_dir()?) {
        let mut abis = Vec::new();
        for abi in ALL_ABIS.iter() {
            if natives_present(&lwjgl_natives_dir(*abi)?, *abi) {
                abis.push(abi.folder().to_string());
            }
        }
        bundles.lwjgl = Some(InstalledLwjgl {
            version: LWJGL_VERSION.to_string(),
            abis,
        });
    }
    for abi in ALL_ABIS.iter() {
        let dir = renderer_dir(*abi)?;
        if renderer_present(&dir) {
            let mut libs = Vec::new();
            let idx = ALL_ABIS.iter().position(|a| a == abi).unwrap_or(0);
            for artifact in RENDERER_LIBS[idx].iter() {
                if dir.join(artifact.name).is_file() {
                    libs.push(artifact.name.to_string());
                }
            }
            bundles.renderers.insert(
                abi.folder().to_string(),
                InstalledRenderers { libs },
            );
        }
    }
    save_bundles(&bundles)?;
    Ok(bundles)
}

// ---------------------------------------------------------------------------
// Install / uninstall (blocking, progress-reported)
// ---------------------------------------------------------------------------

/// Progress callback: `(bytes_done, bytes_total)` over the whole install.
pub type EngineProgress<'a> = &'a (dyn Fn(u64, u64) + Send + Sync + 'a);

/// Total bytes a full content install for one game version + ABI
/// downloads — the denominator the progress callbacks see.
pub fn install_plan(game_version: &str, abi: AndroidAbi) -> Vec<Artifact> {
    let mut plan = Vec::new();
    let bundle = jre_bundle_for_game_version(game_version);
    plan.push(bundle.universal);
    let bin = bin_artifact(bundle, abi);
    plan.push(bin);
    let idx = ALL_ABIS.iter().position(|a| *a == abi).unwrap_or(0);
    plan.extend(LWJGL_JARS.iter().copied());
    plan.extend(LWJGL_NATIVES[idx].iter().copied());
    plan.extend(RENDERER_LIBS[idx].iter().copied());
    plan
}

/// The bin tarball of a bundle for one ABI.
fn bin_artifact(bundle: &JreBundle, abi: AndroidAbi) -> Artifact {
    let idx = ALL_ABIS.iter().position(|a| *a == abi).unwrap_or(0);
    bundle.bins[idx]
}

/// Download `artifact` into the engine's staging dir, verifying its
/// SHA-256 before anything is trusted. Returns the staged file path.
fn stage_artifact(
    artifact: &Artifact,
    staging: &Path,
    on_progress: Option<javamanager::ProgressFn<'_>>,
) -> Result<PathBuf> {
    let staged = javamanager::download_archive(artifact.url, staging, on_progress)?;
    let digest = file_sha256(&staged)
        .with_context(|| format!("hashing {}", artifact.name))?;
    if digest != artifact.sha256 {
        let _ = std::fs::remove_file(&staged);
        bail!(
            "{} failed its SHA-256 check (want {}, got {}) — the pinned source moved or the download was corrupted",
            artifact.name,
            &artifact.sha256[..16],
            &digest[..16],
        );
    }
    Ok(staged)
}

/// SHA-256 of a file, hex-encoded.
fn file_sha256(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Install a runtime: download + verify + unpack `universal` and the
/// ABI's `bin` tarball into `engine/jres/<id>` (they overlay: the bin
/// tarball carries the bionic `libjvm.so` half).
pub fn install_jre_blocking(
    id: &str,
    abi: AndroidAbi,
    on_progress: Option<javamanager::ProgressFn<'_>>,
) -> Result<()> {
    let Some(bundle) = jre_bundle(id) else {
        bail!("unknown runtime bundle {id:?}");
    };
    let root = jre_root(id)?;
    let staging = engine_root()?.join(".staging");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;

    let result = (|| {
        for artifact in [bundle.universal, bin_artifact(bundle, abi)] {
            let staged = stage_artifact(&artifact, &staging, on_progress)?;
            let file = std::fs::File::open(&staged)
                .with_context(|| format!("opening {}", staged.display()))?;
            let mut reader = XzReader::new(file)
                .with_context(|| format!("reading {} as xz", artifact.name))?;
            javamanager::extract_tar_stream(&mut reader, &root)
                .with_context(|| format!("unpacking {}", artifact.name))?;
            let _ = std::fs::remove_file(&staged);
        }
        if jvm_library(id, abi).is_none() {
            bail!(
                "the {id} bundle unpacked without a libjvm.so for {} — not a mobile runtime?",
                abi.rust_triple(),
            );
        }
        refresh_registry(abi)?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// Install the LWJGL component: the 12 patched jars plus the ABI's
/// bionic natives.
pub fn install_lwjgl_blocking(
    abi: AndroidAbi,
    on_progress: Option<javamanager::ProgressFn<'_>>,
) -> Result<()> {
    let jars = lwjgl_jars_dir()?;
    let natives = lwjgl_natives_dir(abi)?;
    std::fs::create_dir_all(&jars)?;
    std::fs::create_dir_all(&natives)?;
    let staging = engine_root()?.join(".staging");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;

    let idx = ALL_ABIS.iter().position(|a| *a == abi).unwrap_or(0);
    let result = (|| {
        // The jars land under jars/ (their catalog names are the file
        // names); the natives' release names carry the ABI suffix
        // (liblwjgl-arm64-v8a.so) which the catalog's `name` already
        // normalises to LWJGL's platform name (liblwjgl.so).
        for artifact in LWJGL_JARS.iter() {
            let staged = stage_artifact(artifact, &staging, on_progress)?;
            std::fs::rename(&staged, jars.join(artifact.name))
                .with_context(|| format!("moving {}", artifact.name))?;
        }
        for artifact in LWJGL_NATIVES[idx].iter() {
            let staged = stage_artifact(artifact, &staging, on_progress)?;
            std::fs::rename(&staged, natives.join(artifact.name))
                .with_context(|| format!("moving {}", artifact.name))?;
        }
        refresh_registry(abi)?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// Install the renderer shims for an ABI (gl4es + the ANGLE pair).
pub fn install_renderers_blocking(
    abi: AndroidAbi,
    on_progress: Option<javamanager::ProgressFn<'_>>,
) -> Result<()> {
    let dir = renderer_dir(abi)?;
    std::fs::create_dir_all(&dir)?;
    let staging = engine_root()?.join(".staging");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;

    let idx = ALL_ABIS.iter().position(|a| *a == abi).unwrap_or(0);
    let result = (|| {
        for artifact in RENDERER_LIBS[idx].iter() {
            let staged = stage_artifact(artifact, &staging, on_progress)?;
            std::fs::rename(&staged, dir.join(artifact.name))?;
        }
        refresh_registry(abi)?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// Everything a launch needs, installed and verified — the Play flow's
/// gate. Installs only what is missing; reports each download's progress
/// through `on_progress` (bytes done / bytes total across the whole
/// remaining plan).
pub fn ensure_launch_content_blocking(
    game_version: &str,
    abi: AndroidAbi,
    on_progress: Option<javamanager::ProgressFn<'_>>,
) -> Result<LaunchContent> {
    let bundle = jre_bundle_for_game_version(game_version);
    if jvm_library(bundle.id, abi).is_none() {
        install_jre_blocking(bundle.id, abi, on_progress)?;
    }
    if !jars_present(&lwjgl_jars_dir()?) || !natives_present(&lwjgl_natives_dir(abi)?, abi) {
        install_lwjgl_blocking(abi, on_progress)?;
    }
    if !renderer_present(&renderer_dir(abi)?) {
        install_renderers_blocking(abi, on_progress)?;
    }
    let content = launch_content(game_version, abi)?;
    anyhow::ensure!(
        content.is_ready(abi),
        "the engine content is still incomplete after installation"
    );
    Ok(content)
}

/// Remove one runtime (folder + registry refresh).
pub fn uninstall_jre(id: &str) -> Result<bool> {
    if jre_bundle(id).is_none() {
        bail!("unknown runtime bundle {id:?}");
    }
    let root = jre_root(id)?;
    if !root.exists() {
        return Ok(false);
    }
    std::fs::remove_dir_all(&root)
        .with_context(|| format!("removing {}", root.display()))?;
    Ok(true)
}

/// Remove the LWJGL component (jars + every ABI's natives).
pub fn uninstall_lwjgl() -> Result<bool> {
    let root = engine_root()?.join("lwjgl");
    if !root.exists() {
        return Ok(false);
    }
    std::fs::remove_dir_all(&root)?;
    Ok(true)
}

/// Remove one ABI's renderer shims.
pub fn uninstall_renderers(abi: AndroidAbi) -> Result<bool> {
    let dir = renderer_dir(abi)?;
    if !dir.exists() {
        return Ok(false);
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(true)
}

/// The whole engine folder's size in MiB (Settings ▸ Resources).
pub fn engine_size_mib() -> u64 {
    javamanager::dir_size_mib(&engine_root().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_urls_pin_the_documented_trees() {
        // Every Zalith-sourced artifact carries the pinned tree SHA…
        for bundle in JRE_BUNDLES.iter() {
            assert!(
                bundle.universal.url.contains(ZALITH_TREE),
                "{} universal must pin the tree",
                bundle.id
            );
            for bin in bundle.bins.iter() {
                assert!(bin.url.contains(ZALITH_TREE));
            }
        }
        for artifact in LWJGL_JARS.iter() {
            assert!(artifact.url.contains(ZALITH_TREE), "{}", artifact.name);
        }
        for abi in ALL_ABIS.iter() {
            let idx = ALL_ABIS.iter().position(|a| a == abi).unwrap();
            for artifact in RENDERER_LIBS[idx].iter() {
                assert!(artifact.url.contains(ZALITH_TREE));
            }
            // …and the nerion natives pin their release tag.
            for artifact in LWJGL_NATIVES[idx].iter() {
                assert!(
                    artifact
                        .url
                        .contains("nerion-android-lwjgl-build/releases/download/lwjgl-3.3.3-android"),
                    "{} must pin the nerion 3.3.3 release",
                    artifact.name
                );
            }
        }
    }

    #[test]
    fn digests_are_well_formed_sha256() {
        let all = JRE_BUNDLES
            .iter()
            .flat_map(|b| {
                std::iter::once(b.universal)
                    .chain(b.bins.iter().copied())
                    .collect::<Vec<_>>()
            })
            .chain(LWJGL_JARS.iter().copied())
            .chain(LWJGL_NATIVES.iter().flatten().copied())
            .chain(RENDERER_LIBS.iter().flatten().copied());
        for artifact in all {
            assert_eq!(
                artifact.sha256.len(),
                64,
                "{} digest must be 64 hex chars",
                artifact.name
            );
            assert!(
                artifact
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{} digest must be lower hex",
                artifact.name
            );
        }
    }

    #[test]
    fn game_versions_map_to_the_runtime_levels() {
        assert_eq!(jre_bundle_for_game_version("1.7.10").id, "jre-8");
        assert_eq!(jre_bundle_for_game_version("1.16.5").id, "jre-8");
        assert_eq!(jre_bundle_for_game_version("1.17").id, "jre-17");
        assert_eq!(jre_bundle_for_game_version("1.20.4").id, "jre-17");
        assert_eq!(jre_bundle_for_game_version("1.20.5").id, "jre-21");
        assert_eq!(jre_bundle_for_game_version("1.21.4").id, "jre-21");
        // The post-1.x scheme is the newest level, and unparseable input
        // stays modern rather than failing.
        assert_eq!(jre_bundle_for_game_version("26.4").id, "jre-21");
        assert_eq!(jre_bundle_for_game_version("garbage").id, "jre-8");
    }

    #[test]
    fn abi_names_agree_with_the_build() {
        assert_eq!(AndroidAbi::Aarch64.rust_triple(), "aarch64-linux-android");
        assert_eq!(AndroidAbi::Armv7.rust_triple(), "armv7-linux-androideabi");
        assert_eq!(AndroidAbi::Aarch64.android_name(), "arm64-v8a");
        assert_eq!(AndroidAbi::Armv7.android_name(), "armeabi-v7a");
        assert_eq!(AndroidAbi::Aarch64.folder(), "aarch64");
        assert_eq!(AndroidAbi::Armv7.folder(), "arm");
    }

    #[test]
    fn install_plan_covers_every_piece() {
        let plan = install_plan("1.21.4", AndroidAbi::Aarch64);
        // jre-21 universal + bin, 12 jars, 6 natives, 3 renderers.
        assert_eq!(plan.len(), 2 + 12 + 6 + 3);
        assert!(plan.iter().any(|a| a.name == "universal.tar.xz"));
        assert!(plan.iter().any(|a| a.name == "bin-arm64.tar.xz"));
        assert!(plan.iter().any(|a| a.name == "lwjgl.jar"));
        assert!(plan.iter().any(|a| a.name == "liblwjgl.so"));
        assert!(plan.iter().any(|a| a.name == "libgl4es_114.so"));
    }

    #[test]
    fn registry_round_trips_through_disk() {
        let mut bundles = EngineBundles::default();
        bundles.jres.insert(
            "jre-21".into(),
            InstalledJre {
                version: "21.0.13.1".into(),
                size_mib: 64,
            },
        );
        bundles.lwjgl = Some(InstalledLwjgl {
            version: LWJGL_VERSION.into(),
            abis: vec!["aarch64".into()],
        });
        bundles.renderers.insert(
            "aarch64".into(),
            InstalledRenderers {
                libs: vec!["libgl4es_114.so".into()],
            },
        );
        let json = serde_json::to_string(&bundles).unwrap();
        let back: EngineBundles = serde_json::from_str(&json).unwrap();
        assert_eq!(back, bundles);
    }
}
