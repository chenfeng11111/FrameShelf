# Rust 第三方依赖许可证清单

本目录由 `scripts/update-rust-licenses.ps1` 根据 `Cargo.lock` 生成，收录 FrameShelf 在
`x86_64-pc-windows-msvc` 目标上实际构建的全部第三方 Rust crate（含 Rune 工作区 crate 与
其传递依赖）。每个子目录保存对应 crate 源码包中随附的许可证原文；Rune 工作区 crate 共享
根仓库 MIT 许可证，字体资产另附 SIL OFL 1.1 文本，完整第三方声明见
`licenses/rune/THIRD_PARTY_NOTICES.md`。`skia-safe` / `skia-bindings` 的 wrapper 为 MIT，
取自上游 rust-skia（`licenses/skia/LICENSE-rust-skia`）；Skia 自身 BSD-3-Clause 见
`licenses/skia/LICENSE`。

共 **167** 个 crate。机器可读清单：manifest.json。

| crate | 版本 | 许可证（Cargo.toml） | 源码仓库 | 许可证文件 |
| --- | --- | --- | --- | --- |
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 | adler2-2.0.1/LICENSE-0BSD<br>adler2-2.0.1/LICENSE-APACHE<br>adler2-2.0.1/LICENSE-MIT |
| `aho-corasick` | 1.1.5 | Unlicense OR MIT | https://github.com/BurntSushi/aho-corasick | aho-corasick-1.1.5/COPYING<br>aho-corasick-1.1.5/LICENSE-MIT<br>aho-corasick-1.1.5/UNLICENSE |
| `autocfg` | 1.5.2 | Apache-2.0 OR MIT | https://github.com/cuviper/autocfg | autocfg-1.5.2/LICENSE-APACHE<br>autocfg-1.5.2/LICENSE-MIT |
| `base64ct` | 1.8.3 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats | base64ct-1.8.3/LICENSE-APACHE<br>base64ct-1.8.3/LICENSE-MIT |
| `bindgen` | 0.73.2 | BSD-3-Clause | https://github.com/rust-lang/rust-bindgen | bindgen-0.73.2/LICENSE |
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags | bitflags-2.13.2/LICENSE-APACHE<br>bitflags-2.13.2/LICENSE-MIT |
| `block-buffer` | 0.10.4 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | block-buffer-0.10.4/LICENSE-APACHE<br>block-buffer-0.10.4/LICENSE-MIT |
| `bumpalo` | 3.20.4 | MIT OR Apache-2.0 | https://github.com/fitzgen/bumpalo | bumpalo-3.20.4/LICENSE-APACHE<br>bumpalo-3.20.4/LICENSE-MIT |
| `bytemuck` | 1.25.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck | bytemuck-1.25.2/LICENSE-APACHE<br>bytemuck-1.25.2/LICENSE-MIT<br>bytemuck-1.25.2/LICENSE-ZLIB |
| `byteorder-lite` | 0.1.0 | Unlicense OR MIT | https://github.com/image-rs/byteorder-lite | byteorder-lite-0.1.0/LICENSE-MIT<br>byteorder-lite-0.1.0/UNLICENSE |
| `cc` | 1.15.0 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs | cc-1.15.0/LICENSE-APACHE<br>cc-1.15.0/LICENSE-MIT |
| `cexpr` | 0.6.0 | Apache-2.0/MIT | https://github.com/jethrogb/rust-cexpr | cexpr-0.6.0/LICENSE-APACHE<br>cexpr-0.6.0/LICENSE-MIT |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if | cfg-if-1.0.5/LICENSE-APACHE<br>cfg-if-1.0.5/LICENSE-MIT |
| `clang-sys` | 1.9.1 | Apache-2.0 | https://github.com/KyleMayes/clang-sys | clang-sys-1.9.1/LICENSE.txt |
| `const-oid` | 0.9.6 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats/tree/master/const-oid | const-oid-0.9.6/LICENSE-APACHE<br>const-oid-0.9.6/LICENSE-MIT |
| `cpufeatures` | 0.2.17 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | cpufeatures-0.2.17/LICENSE-APACHE<br>cpufeatures-0.2.17/LICENSE-MIT |
| `crc32fast` | 1.5.6 | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast | crc32fast-1.5.6/LICENSE-APACHE<br>crc32fast-1.5.6/LICENSE-MIT |
| `crypto-common` | 0.1.7 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | crypto-common-0.1.7/LICENSE-APACHE<br>crypto-common-0.1.7/LICENSE-MIT |
| `curve25519-dalek` | 4.1.3 | BSD-3-Clause | https://github.com/dalek-cryptography/curve25519-dalek/tree/main/curve25519-dalek | curve25519-dalek-4.1.3/LICENSE |
| `curve25519-dalek-derive` | 0.1.1 | MIT/Apache-2.0 | https://github.com/dalek-cryptography/curve25519-dalek | curve25519-dalek-derive-0.1.1/LICENSE-APACHE<br>curve25519-dalek-derive-0.1.1/LICENSE-MIT |
| `der` | 0.7.10 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats/tree/master/der | der-0.7.10/LICENSE-APACHE<br>der-0.7.10/LICENSE-MIT |
| `digest` | 0.10.7 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | digest-0.10.7/LICENSE-APACHE<br>digest-0.10.7/LICENSE-MIT |
| `ed25519` | 2.2.3 | Apache-2.0 OR MIT | https://github.com/RustCrypto/signatures/tree/master/ed25519 | ed25519-2.2.3/LICENSE-APACHE<br>ed25519-2.2.3/LICENSE-MIT |
| `ed25519-dalek` | 2.2.0 | BSD-3-Clause | https://github.com/dalek-cryptography/curve25519-dalek/tree/main/ed25519-dalek | ed25519-dalek-2.2.0/LICENSE |
| `equivalent` | 1.0.3 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent | equivalent-1.0.3/LICENSE-APACHE<br>equivalent-1.0.3/LICENSE-MIT |
| `fallible-iterator` | 0.3.0 | MIT/Apache-2.0 | https://github.com/sfackler/rust-fallible-iterator | fallible-iterator-0.3.0/LICENSE-APACHE<br>fallible-iterator-0.3.0/LICENSE-MIT |
| `fallible-streaming-iterator` | 0.1.9 | MIT/Apache-2.0 | https://github.com/sfackler/fallible-streaming-iterator | fallible-streaming-iterator-0.1.9/LICENSE-APACHE<br>fallible-streaming-iterator-0.1.9/LICENSE-MIT |
| `fastrand` | 2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/fastrand | fastrand-2.5.0/LICENSE-APACHE<br>fastrand-2.5.0/LICENSE-MIT |
| `filetime` | 0.2.30 | MIT/Apache-2.0 | https://github.com/alexcrichton/filetime | filetime-0.2.30/LICENSE-APACHE<br>filetime-0.2.30/LICENSE-MIT |
| `find-msvc-tools` | 0.1.18 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs | find-msvc-tools-0.1.18/LICENSE-APACHE<br>find-msvc-tools-0.1.18/LICENSE-MIT |
| `flate2` | 1.1.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs | flate2-1.1.11/LICENSE-APACHE<br>flate2-1.1.11/LICENSE-MIT |
| `foldhash` | 0.2.0 | Zlib | https://github.com/orlp/foldhash | foldhash-0.2.0/LICENSE |
| `generic-array` | 0.14.7 | MIT | https://github.com/fizyk20/generic-array.git | generic-array-0.14.7/LICENSE |
| `getrandom` | 0.2.17 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom | getrandom-0.2.17/LICENSE-APACHE<br>getrandom-0.2.17/LICENSE-MIT |
| `getrandom` | 0.4.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom | getrandom-0.4.4/LICENSE-APACHE<br>getrandom-0.4.4/LICENSE-MIT |
| `glob` | 0.3.4 | MIT OR Apache-2.0 | https://github.com/rust-lang/glob | glob-0.3.4/LICENSE-APACHE<br>glob-0.3.4/LICENSE-MIT |
| `hashbrown` | 0.17.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown | hashbrown-0.17.2/LICENSE-APACHE<br>hashbrown-0.17.2/LICENSE-MIT |
| `hashlink` | 0.12.3 | MIT OR Apache-2.0 | https://github.com/djc/hashlink | hashlink-0.12.3/LICENSE-APACHE<br>hashlink-0.12.3/LICENSE-MIT |
| `heck` | 0.5.0 | MIT OR Apache-2.0 | https://github.com/withoutboats/heck | heck-0.5.0/LICENSE-APACHE<br>heck-0.5.0/LICENSE-MIT |
| `image` | 0.25.10 | MIT OR Apache-2.0 | https://github.com/image-rs/image | image-0.25.10/LICENSE-APACHE<br>image-0.25.10/LICENSE-MIT |
| `indexmap` | 2.15.0 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap | indexmap-2.15.0/LICENSE-APACHE<br>indexmap-2.15.0/LICENSE-MIT |
| `itoa` | 1.0.19 | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa | itoa-1.0.19/LICENSE-APACHE<br>itoa-1.0.19/LICENSE-MIT |
| `libc` | 0.2.191 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc | libc-0.2.191/LICENSE-APACHE<br>libc-0.2.191/LICENSE-MIT |
| `libloading` | 0.8.9 | ISC | https://github.com/nagisa/rust_libloading/ | libloading-0.8.9/LICENSE |
| `libloading` | 0.9.1 | ISC | https://github.com/nagisa/rust_libloading/ | libloading-0.9.1/LICENSE |
| `libsqlite3-sys` | 0.41.0 | MIT | https://github.com/rusqlite/rusqlite | libsqlite3-sys-0.41.0/LICENSE |
| `log` | 0.4.35 | MIT OR Apache-2.0 | https://github.com/rust-lang/log | log-0.4.35/LICENSE-APACHE<br>log-0.4.35/LICENSE-MIT |
| `memchr` | 2.8.4 | Unlicense OR MIT | https://github.com/BurntSushi/memchr | memchr-2.8.4/COPYING<br>memchr-2.8.4/LICENSE-MIT<br>memchr-2.8.4/UNLICENSE |
| `minimal-lexical` | 0.2.1 | MIT/Apache-2.0 | https://github.com/Alexhuszagh/minimal-lexical | minimal-lexical-0.2.1/LICENSE.md<br>minimal-lexical-0.2.1/LICENSE-APACHE<br>minimal-lexical-0.2.1/LICENSE-MIT |
| `miniz_oxide` | 0.9.1 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide | miniz_oxide-0.9.1/LICENSE<br>miniz_oxide-0.9.1/LICENSE-APACHE.md<br>miniz_oxide-0.9.1/LICENSE-MIT.md<br>miniz_oxide-0.9.1/LICENSE-ZLIB.md |
| `moxcms` | 0.8.2 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/moxcms.git | moxcms-0.8.2/LICENSE.md<br>moxcms-0.8.2/LICENSE-APACHE.md |
| `nom` | 7.1.3 | MIT | https://github.com/Geal/nom | nom-7.1.3/LICENSE |
| `num-traits` | 0.2.19 | MIT OR Apache-2.0 | https://github.com/rust-num/num-traits | num-traits-0.2.19/LICENSE-APACHE<br>num-traits-0.2.19/LICENSE-MIT |
| `once_cell` | 1.21.4 | MIT OR Apache-2.0 | https://github.com/matklad/once_cell | once_cell-1.21.4/LICENSE-APACHE<br>once_cell-1.21.4/LICENSE-MIT |
| `pkcs8` | 0.10.2 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats/tree/master/pkcs8 | pkcs8-0.10.2/LICENSE-APACHE<br>pkcs8-0.10.2/LICENSE-MIT |
| `pkg-config` | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/pkg-config-rs | pkg-config-0.3.34/LICENSE-APACHE<br>pkg-config-0.3.34/LICENSE-MIT |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 | proc-macro2-1.0.107/LICENSE-APACHE<br>proc-macro2-1.0.107/LICENSE-MIT |
| `procwatch` | 0.1.0 | MIT | — | procwatch-0.1.0/LICENSE |
| `pxfm` | 0.2.2 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/pxfm | pxfm-0.2.2/LICENSE.md<br>pxfm-0.2.2/LICENSE-APACHE.md |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote | quote-1.0.47/LICENSE-APACHE<br>quote-1.0.47/LICENSE-MIT |
| `rand_core` | 0.6.4 | MIT OR Apache-2.0 | https://github.com/rust-random/rand | rand_core-0.6.4/COPYRIGHT<br>rand_core-0.6.4/LICENSE-APACHE<br>rand_core-0.6.4/LICENSE-MIT |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/raw-window-handle | raw-window-handle-0.6.2/LICENSE-APACHE.md<br>raw-window-handle-0.6.2/LICENSE-MIT.md<br>raw-window-handle-0.6.2/LICENSE-ZLIB.md |
| `regex` | 1.13.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex | regex-1.13.2/LICENSE-APACHE<br>regex-1.13.2/LICENSE-MIT |
| `regex-automata` | 0.4.19 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex | regex-automata-0.4.19/LICENSE-APACHE<br>regex-automata-0.4.19/LICENSE-MIT |
| `regex-syntax` | 0.8.12 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex | regex-syntax-0.8.12/LICENSE-APACHE<br>regex-syntax-0.8.12/LICENSE-MIT |
| `rune` | 0.0.1 | MIT | — | rune-0.0.1/LICENSE |
| `rune-a11y` | 0.0.1 | MIT | — | rune-a11y-0.0.1/LICENSE |
| `rune-alloc` | 0.1.0 | MIT | — | rune-alloc-0.1.0/LICENSE |
| `rune-codecs` | 0.1.0 | MIT | — | rune-codecs-0.1.0/LICENSE |
| `rune-core` | 0.0.1 | MIT | — | rune-core-0.0.1/LICENSE |
| `rune-cpu-boot` | 0.0.1 | MIT | — | rune-cpu-boot-0.0.1/LICENSE |
| `rune-deflate` | 0.1.0 | MIT | — | rune-deflate-0.1.0/LICENSE |
| `rune-devtools` | 0.0.1 | MIT | — | rune-devtools-0.0.1/LICENSE |
| `rune-edit` | 0.0.1 | MIT | — | rune-edit-0.0.1/LICENSE |
| `rune-el` | 0.0.1 | MIT | — | rune-el-0.0.1/LICENSE |
| `rune-font` | 0.1.0 | MIT | — | rune-font-0.1.0/LICENSE |
| `rune-gpu` | 0.0.1 | MIT | — | rune-gpu-0.0.1/LICENSE |
| `rune-host` | 0.0.1 | MIT | — | rune-host-0.0.1/LICENSE |
| `rune-image` | 0.0.1 | MIT | — | rune-image-0.0.1/LICENSE |
| `rune-jpeg` | 0.1.0 | MIT | — | rune-jpeg-0.1.0/LICENSE |
| `rune-json` | 0.1.0 | MIT | — | rune-json-0.1.0/LICENSE |
| `rune-justify` | 0.1.0 | MIT | — | rune-justify-0.1.0/LICENSE |
| `rune-layout` | 0.0.1 | MIT | — | rune-layout-0.0.1/LICENSE |
| `rune-media-av` | 0.0.1 | MIT | — | rune-media-av-0.0.1/LICENSE |
| `rune-media-surface` | 0.0.1 | MIT | — | rune-media-surface-0.0.1/LICENSE |
| `rune-motion` | 0.1.0 | MIT | — | rune-motion-0.1.0/LICENSE |
| `rune-paint` | 0.0.1 | MIT | — | rune-paint-0.0.1/LICENSE |
| `rune-present` | 0.0.1 | MIT | — | rune-present-0.0.1/LICENSE |
| `rune-preview` | 0.0.1 | MIT | — | rune-preview-0.0.1/LICENSE |
| `rune-render-core` | 0.0.1 | MIT | — | rune-render-core-0.0.1/LICENSE |
| `rune-render-fx` | 0.0.1 | MIT | — | rune-render-fx-0.0.1/LICENSE |
| `rune-runtime` | 0.0.1 | MIT | — | rune-runtime-0.0.1/LICENSE |
| `rune-runtime-a11y` | 0.0.1 | MIT | — | rune-runtime-a11y-0.0.1/LICENSE |
| `rune-runtime-paint` | 0.0.1 | MIT | — | rune-runtime-paint-0.0.1/LICENSE |
| `rune-shape` | 0.0.1 | MIT | — | rune-shape-0.0.1/LICENSE |
| `rune-shell` | 0.0.1 | MIT | — | rune-shell-0.0.1/LICENSE |
| `rune-spell` | 0.0.1 | MIT | — | rune-spell-0.0.1/LICENSE |
| `rune-staging` | 0.0.1 | MIT | — | rune-staging-0.0.1/LICENSE |
| `rune-svg` | 0.0.1 | MIT AND BSD-3-Clause | — | rune-svg-0.0.1/LICENSE<br>rune-svg-0.0.1/LICENSE-BSD-3-CLAUSE |
| `rune-text` | 0.0.1 | MIT | — | rune-text-0.0.1/LICENSE |
| `rune-text-fonts` | 0.0.1 | MIT AND OFL-1.1 | — | rune-text-fonts-0.0.1/fonts/IBMPlexMono-LICENSE.txt<br>rune-text-fonts-0.0.1/fonts/Inter-LICENSE.txt<br>rune-text-fonts-0.0.1/LICENSE |
| `rune-text-raster` | 0.0.1 | MIT | — | rune-text-raster-0.0.1/LICENSE |
| `rune-text-types` | 0.0.1 | MIT | — | rune-text-types-0.0.1/LICENSE |
| `rune-transfer` | 0.0.1 | MIT | — | rune-transfer-0.0.1/LICENSE |
| `rune-unicode` | 0.1.0 | MIT | — | rune-unicode-0.1.0/LICENSE |
| `rune-vector` | 0.0.1 | MIT | — | rune-vector-0.0.1/LICENSE |
| `rune-webp` | 0.1.0 | MIT | — | rune-webp-0.1.0/LICENSE |
| `rune-wgsl` | 0.0.1 | MIT | — | rune-wgsl-0.0.1/LICENSE |
| `rune-wgsl-gpu` | 0.0.1 | MIT | — | rune-wgsl-gpu-0.0.1/LICENSE |
| `rune-win32` | 0.1.0 | MIT | — | rune-win32-0.1.0/LICENSE<br>rune-win32-0.1.0/LICENSE-MIT |
| `rune-win-com` | 0.0.1 | MIT | — | rune-win-com-0.0.1/LICENSE |
| `rune-window` | 0.0.1 | MIT | — | rune-window-0.0.1/LICENSE |
| `rusqlite` | 0.44.0 | MIT | https://github.com/rusqlite/rusqlite | rusqlite-0.44.0/LICENSE |
| `rustc_version` | 0.4.1 | MIT OR Apache-2.0 | https://github.com/djc/rustc-version-rs | rustc_version-0.4.1/LICENSE-APACHE<br>rustc_version-0.4.1/LICENSE-MIT |
| `rustc-hash` | 2.1.5 | Apache-2.0 OR MIT | https://github.com/rust-lang/rustc-hash | rustc-hash-2.1.5/LICENSE-APACHE<br>rustc-hash-2.1.5/LICENSE-MIT |
| `semver` | 1.0.28 | MIT OR Apache-2.0 | https://github.com/dtolnay/semver | semver-1.0.28/LICENSE-APACHE<br>semver-1.0.28/LICENSE-MIT |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | serde-1.0.230/LICENSE-APACHE<br>serde-1.0.230/LICENSE-MIT |
| `serde_core` | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | serde_core-1.0.230/LICENSE-APACHE<br>serde_core-1.0.230/LICENSE-MIT |
| `serde_derive` | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | serde_derive-1.0.230/LICENSE-APACHE<br>serde_derive-1.0.230/LICENSE-MIT |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | https://github.com/serde-rs/json | serde_json-1.0.157/LICENSE-APACHE<br>serde_json-1.0.157/LICENSE-MIT |
| `serde_spanned` | 1.1.3 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml | serde_spanned-1.1.3/LICENSE-APACHE<br>serde_spanned-1.1.3/LICENSE-MIT |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes | sha2-0.10.9/LICENSE-APACHE<br>sha2-0.10.9/LICENSE-MIT |
| `shlex` | 2.0.1 | MIT OR Apache-2.0 | https://github.com/comex/rust-shlex | shlex-2.0.1/LICENSE-APACHE<br>shlex-2.0.1/LICENSE-MIT |
| `signature` | 2.2.0 | Apache-2.0 OR MIT | https://github.com/RustCrypto/traits/tree/master/signature | signature-2.2.0/LICENSE-APACHE<br>signature-2.2.0/LICENSE-MIT |
| `simd-adler32` | 0.3.10 | MIT | https://github.com/mcountryman/simd-adler32 | simd-adler32-0.3.10/LICENSE.md |
| `skia-bindings` | 0.159.0 | MIT | https://github.com/rust-skia/rust-skia | skia-bindings-0.159.0/LICENSE-rust-skia |
| `skia-safe` | 0.159.0 | MIT | https://github.com/rust-skia/rust-skia | skia-safe-0.159.0/LICENSE-rust-skia |
| `smallvec` | 1.16.6 | MIT OR Apache-2.0 | https://github.com/smallvec/smallvec | smallvec-1.16.6/LICENSE-APACHE<br>smallvec-1.16.6/LICENSE-MIT |
| `spki` | 0.7.3 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats/tree/master/spki | spki-0.7.3/LICENSE-APACHE<br>spki-0.7.3/LICENSE-MIT |
| `subtle` | 2.6.1 | BSD-3-Clause | https://github.com/dalek-cryptography/subtle | subtle-2.6.1/LICENSE |
| `syn` | 2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn | syn-2.0.119/LICENSE-APACHE<br>syn-2.0.119/LICENSE-MIT |
| `syn` | 3.0.10 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn | syn-3.0.10/LICENSE-APACHE<br>syn-3.0.10/LICENSE-MIT |
| `tar` | 0.4.47 | MIT OR Apache-2.0 | https://github.com/composefs/tar-rs | tar-0.4.47/LICENSE-APACHE<br>tar-0.4.47/LICENSE-MIT |
| `tempfile` | 3.27.0 | MIT OR Apache-2.0 | https://github.com/Stebalien/tempfile | tempfile-3.27.0/LICENSE-APACHE<br>tempfile-3.27.0/LICENSE-MIT |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror | thiserror-2.0.21/LICENSE-APACHE<br>thiserror-2.0.21/LICENSE-MIT |
| `thiserror-impl` | 2.0.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror | thiserror-impl-2.0.21/LICENSE-APACHE<br>thiserror-impl-2.0.21/LICENSE-MIT |
| `toml` | 1.2.3+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml | toml-1.2.3+spec-1.1.0/LICENSE-APACHE<br>toml-1.2.3+spec-1.1.0/LICENSE-MIT |
| `toml_datetime` | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml | toml_datetime-1.1.3+spec-1.1.0/LICENSE-APACHE<br>toml_datetime-1.1.3+spec-1.1.0/LICENSE-MIT |
| `toml_parser` | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml | toml_parser-1.1.7+spec-1.1.0/LICENSE-APACHE<br>toml_parser-1.1.7+spec-1.1.0/LICENSE-MIT |
| `toml_writer` | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml | toml_writer-1.2.0+spec-1.1.0/LICENSE-APACHE<br>toml_writer-1.2.0+spec-1.1.0/LICENSE-MIT |
| `typenum` | 1.20.1 | MIT OR Apache-2.0 | https://github.com/paholg/typenum | typenum-1.20.1/LICENSE<br>typenum-1.20.1/LICENSE-APACHE<br>typenum-1.20.1/LICENSE-MIT |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident | unicode-ident-1.0.27/LICENSE-APACHE<br>unicode-ident-1.0.27/LICENSE-MIT<br>unicode-ident-1.0.27/LICENSE-UNICODE |
| `vcpkg` | 0.2.15 | MIT/Apache-2.0 | https://github.com/mcgoo/vcpkg-rs | vcpkg-0.2.15/LICENSE-APACHE<br>vcpkg-0.2.15/LICENSE-MIT |
| `version_check` | 0.9.5 | MIT/Apache-2.0 | https://github.com/SergioBenitez/version_check | version_check-0.9.5/LICENSE-APACHE<br>version_check-0.9.5/LICENSE-MIT |
| `windows` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-0.101.0/license-apache-2.0<br>windows-0.101.0/license-mit |
| `windows-collections` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-collections-0.101.0/license-apache-2.0<br>windows-collections-0.101.0/license-mit |
| `windows-core` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-core-0.101.0/license-apache-2.0<br>windows-core-0.101.0/license-mit |
| `windows-future` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-future-0.101.0/license-apache-2.0<br>windows-future-0.101.0/license-mit |
| `windows-implement` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-implement-0.101.0/license-apache-2.0<br>windows-implement-0.101.0/license-mit |
| `windows-interface` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-interface-0.101.0/license-apache-2.0<br>windows-interface-0.101.0/license-mit |
| `windows-link` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-link-0.101.0/license-apache-2.0<br>windows-link-0.101.0/license-mit |
| `windows-link` | 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-link-0.2.1/license-apache-2.0<br>windows-link-0.2.1/license-mit |
| `windows-numerics` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-numerics-0.101.0/license-apache-2.0<br>windows-numerics-0.101.0/license-mit |
| `windows-reference` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-reference-0.101.0/license-apache-2.0<br>windows-reference-0.101.0/license-mit |
| `windows-result` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-result-0.101.0/license-apache-2.0<br>windows-result-0.101.0/license-mit |
| `windows-strings` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-strings-0.101.0/license-apache-2.0<br>windows-strings-0.101.0/license-mit |
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-sys-0.61.2/license-apache-2.0<br>windows-sys-0.61.2/license-mit |
| `windows-threading` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-threading-0.101.0/license-apache-2.0<br>windows-threading-0.101.0/license-mit |
| `windows-time` | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | windows-time-0.101.0/license-apache-2.0<br>windows-time-0.101.0/license-mit |
| `winnow` | 1.0.5 | MIT | https://github.com/winnow-rs/winnow | winnow-1.0.5/LICENSE-MIT |
| `zeroize` | 1.9.2 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | zeroize-1.9.2/LICENSE-APACHE<br>zeroize-1.9.2/LICENSE-MIT |
| `zip` | 2.6.1 | MIT | https://github.com/zip-rs/zip2.git | zip-2.6.1/LICENSE |
| `zlib-rs` | 0.6.10 | Zlib | https://github.com/trifectatechfoundation/zlib-rs | zlib-rs-0.6.10/LICENSE |
| `zmij` | 1.0.23 | MIT | https://github.com/dtolnay/zmij | zmij-1.0.23/LICENSE-MIT |
| `zopfli` | 0.8.4 | Apache-2.0 | https://github.com/zopfli-rs/zopfli | zopfli-0.8.4/COPYING |
| `zune-core` | 0.5.5 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image | zune-core-0.5.5/LICENSE-APACHE<br>zune-core-0.5.5/LICENSE-MIT<br>zune-core-0.5.5/LICENSE-ZLIB |
| `zune-jpeg` | 0.5.17 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg | zune-jpeg-0.5.17/LICENSE-APACHE<br>zune-jpeg-0.5.17/LICENSE-MIT<br>zune-jpeg-0.5.17/LICENSE-ZLIB |

