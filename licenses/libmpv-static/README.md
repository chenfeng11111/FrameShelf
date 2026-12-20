# libmpv 静态依赖许可证清单

本目录收录 `libmpv-2.dll` 静态链接依赖（以及 mpv / FFmpeg 自身）的许可证原文，
对应 `third_party/libmpv-dependencies.md` 中列出的 87 项组件。机器可读清单与每个
文件的来源、引用版本、SHA-256 见 `manifest.json`。

- 抓取日期：2026-12-20
- 已固定的 mpv / FFmpeg 条目来自对应 commit 的源码归档（与 `licenses/mpv/`、`licenses/ffmpeg/` 一致）。
- 提供方未固定版本（默认分支）的依赖按上游默认分支当日 HEAD 抓取；无法保证与 `libmpv-2.dll` 构建时逐字节对应，限制见 `third_party/libmpv-dependencies.md`。
- x265 的两个构建变体复用同一份 x265 许可证文本；`opus-dnn` 为 Opus 模型数据，随附上游许可证/说明。

| 依赖 | 许可证 | 版本/固定情况 | 源码地址 | 许可证文件 |
| --- | --- | --- | --- | --- |
| `amf-headers` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/GPUOpen-LibrariesAndSDKs/AMF.git | amf-headers/ (LICENSE.txt) |
| `angle-headers` | BSD-3-Clause | `main` | https://github.com/google/angle.git | angle-headers/ (LICENSE) |
| `aom` | BSD-2-Clause | `main` | https://aomedia.googlesource.com/aom | aom/ (LICENSE) |
| `avisynth-headers` | GPL-2.0-or-later | 未固定（默认分支，构建时 HEAD） | https://github.com/AviSynth/AviSynthPlus.git | avisynth-headers/ (LICENSE.GPL<br>NOTICE.txt) |
| `brotli` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/google/brotli.git | brotli/ (LICENSE) |
| `bzip2` | bzip2-1.0.6 | 未固定（默认分支，构建时 HEAD） | https://gitlab.com/bzip2/bzip2.git | bzip2/ (COPYING) |
| `c-ares` | MIT | `main` | https://github.com/c-ares/c-ares.git | c-ares/ (LICENSE.md) |
| `curl` | curl | 未固定（默认分支，构建时 HEAD） | https://github.com/curl/curl.git | curl/ (COPYING) |
| `dav1d` | BSD-2-Clause | 未固定（默认分支，构建时 HEAD） | https://code.videolan.org/videolan/dav1d.git | dav1d/ (COPYING) |
| `davs2` | GPL-2.0-or-later | 未固定（默认分支，构建时 HEAD） | https://github.com/saindriches/davs2.git | davs2/ (COPYING) |
| `fast_float` | MIT OR Apache-2.0 | `main` | https://github.com/fastfloat/fast_float.git | fast_float/ (LICENSE-MIT<br>LICENSE-APACHE) |
| `ffmpeg` | GPL-3.0-or-later | commit `a08586ab61540afbf523538f6896af8969a22483` | https://github.com/FFmpeg/FFmpeg.git | ffmpeg/ (COPYING.GPLv2<br>COPYING.GPLv3<br>COPYING.LGPLv2.1<br>COPYING.LGPLv3<br>LICENSE.md) |
| `fontconfig` | MIT | `main` | https://gitlab.freedesktop.org/fontconfig/fontconfig.git | fontconfig/ (COPYING) |
| `freetype2` | FTL OR GPL-2.0-or-later | 未固定（默认分支，构建时 HEAD） | https://github.com/freetype/freetype.git | freetype2/ (LICENSE.TXT) |
| `fribidi` | LGPL-2.1-or-later | 未固定（默认分支，构建时 HEAD） | https://github.com/fribidi/fribidi.git | fribidi/ (COPYING) |
| `glad` | MIT | `glad2` | https://github.com/Dav1dde/glad.git | glad/ (LICENSE) |
| `glslang` | Apache-2.0 AND BSD-3-Clause AND MIT (per LICENSE.txt) | `main` | https://github.com/KhronosGroup/glslang.git | glslang/ (LICENSE.txt) |
| `graphengine` | WTFPL | 未固定（默认分支，构建时 HEAD） | https://github.com/sekrit-twc/graphengine.git | graphengine/ (COPYING) |
| `harfbuzz` | MIT | `main` | https://github.com/harfbuzz/harfbuzz.git | harfbuzz/ (COPYING) |
| `highway` | Apache-2.0 OR BSD-3-Clause | 未固定（默认分支，构建时 HEAD） | https://github.com/google/highway.git | highway/ (LICENSE) |
| `lame` | LGPL-2.0-or-later | 未固定（默认分支，构建时 HEAD） | https://gitlab.com/shinchiro/lame.git | lame/ (COPYING<br>LICENSE<br>copyright) |
| `lcms2` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/mm2/Little-CMS.git | lcms2/ (LICENSE) |
| `libarchive` | BSD-2-Clause | 未固定（默认分支，构建时 HEAD） | https://github.com/libarchive/libarchive.git | libarchive/ (COPYING) |
| `libaribcaption` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/xqq/libaribcaption.git | libaribcaption/ (LICENSE) |
| `libass` | ISC | 未固定（默认分支，构建时 HEAD） | https://github.com/libass/libass.git | libass/ (COPYING) |
| `libbluray` | LGPL-2.1-or-later | 未固定（默认分支，构建时 HEAD） | https://code.videolan.org/videolan/libbluray.git | libbluray/ (COPYING) |
| `libbs2b` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/alexmarsev/libbs2b.git | libbs2b/ (COPYING) |
| `libdvdnav` | GPL-2.0-or-later | 未固定（默认分支，构建时 HEAD） | https://code.videolan.org/videolan/libdvdnav.git | libdvdnav/ (COPYING) |
| `libdvdread` | GPL-2.0-or-later | 未固定（默认分支，构建时 HEAD） | https://code.videolan.org/videolan/libdvdread.git | libdvdread/ (COPYING) |
| `libiconv` | LGPL-2.1-or-later | 归档校验 `SHA256=9A06844846D664D7122161700C10A64480D7C7BCEAD3091925A785B38C91EDAB` | https://ftp.gnu.org/pub/gnu/libiconv/libiconv-1.19.1.tar.gz | libiconv/ (COPYING.LIB) |
| `libjpeg` | BSD-3-Clause AND IJG AND Zlib | `main` | https://github.com/libjpeg-turbo/libjpeg-turbo.git | libjpeg/ (LICENSE.md) |
| `libjxl` | BSD-3-Clause | `main` | https://github.com/libjxl/libjxl.git | libjxl/ (LICENSE) |
| `libmodplug` | Public Domain | 未固定（默认分支，构建时 HEAD） | https://github.com/Konstanty/libmodplug.git | libmodplug/ (COPYING) |
| `libmysofa` | BSD-3-Clause | `main` | https://github.com/hoene/libmysofa.git | libmysofa/ (LICENSE) |
| `libopenmpt` | BSD-3-Clause | 归档校验 `SHA256=976D259288C40CD285771F77D09EFF3D02514511D5677ECFCFB53BE5013317E2` | https://lib.openmpt.org/files/libopenmpt/src/libopenmpt-0.8.10+release.autotools.tar.gz | libopenmpt/ (LICENSE) |
| `libplacebo` | LGPL-2.1-or-later | 未固定（默认分支，构建时 HEAD） | https://github.com/haasn/libplacebo.git | libplacebo/ (LICENSE) |
| `libpng` | libpng-2.0 | 未固定（默认分支，构建时 HEAD） | https://github.com/glennrp/libpng.git | libpng/ (LICENSE.md) |
| `libpsl` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/rockdaboot/libpsl.git | libpsl/ (LICENSE<br>COPYING) |
| `libsamplerate` | BSD-2-Clause | 未固定（默认分支，构建时 HEAD） | https://github.com/libsndfile/libsamplerate.git | libsamplerate/ (COPYING) |
| `libsdl2` | Zlib | `SDL2` | https://github.com/libsdl-org/SDL.git | libsdl2/ (LICENSE.txt) |
| `libsixel` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/saitoha/libsixel.git | libsixel/ (LICENSE) |
| `libsoxr` | LGPL-2.1-or-later | 未固定（默认分支，构建时 HEAD） | https://gitlab.com/shinchiro/soxr.git | libsoxr/ (LICENCE<br>COPYING.LGPL) |
| `libsrt` | MPL-2.0 | 未固定（默认分支，构建时 HEAD） | https://github.com/Haivision/srt.git | libsrt/ (LICENSE) |
| `libssh` | LGPL-2.1-or-later | 未固定（默认分支，构建时 HEAD） | https://gitlab.com/libssh/libssh-mirror.git | libssh/ (COPYING) |
| `libudfread` | LGPL-2.1-or-later | 未固定（默认分支，构建时 HEAD） | https://code.videolan.org/videolan/libudfread.git | libudfread/ (COPYING) |
| `libunibreak` | Zlib | 未固定（默认分支，构建时 HEAD） | https://github.com/adah1972/libunibreak.git | libunibreak/ (LICENCE) |
| `libva` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/intel/libva.git | libva/ (COPYING) |
| `libvpl` | MIT | `main` | https://github.com/intel/libvpl.git | libvpl/ (LICENSE) |
| `libvpx` | BSD-3-Clause | `main` | https://chromium.googlesource.com/webm/libvpx.git | libvpx/ (LICENSE) |
| `libwebp` | BSD-3-Clause | `main` | https://chromium.googlesource.com/webm/libwebp.git | libwebp/ (COPYING) |
| `libxml2` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/GNOME/libxml2.git | libxml2/ (Copyright) |
| `libzimg` | WTFPL | 未固定（默认分支，构建时 HEAD） | https://github.com/sekrit-twc/zimg.git | libzimg/ (COPYING) |
| `libzvbi` | GPL-2.0-or-later | `main` | https://github.com/zapping-vbi/zvbi.git | libzvbi/ (COPYING.md) |
| `luajit` | MIT | `v2.1-agentzh` | https://github.com/openresty/luajit2.git | luajit/ (COPYRIGHT) |
| `lzo` | GPL-2.0-or-later | 归档校验 `SHA1=4924676a9bae5db58ef129dc1cebce3baa3c4b5d` | https://www.oberhumer.com/opensource/lzo/download/lzo-2.10.tar.gz | lzo/ (COPYING) |
| `mpv` | GPL-2.0-or-later | commit `afd386480c27e8556e9fdef503a9ca82ab754d4f` | https://github.com/mpv-player/mpv.git | mpv/ (Copyright<br>LICENSE.GPL<br>LICENSE.LGPL) |
| `mujs` | ISC | 未固定（默认分支，构建时 HEAD） | https://codeberg.org/ccxvii/mujs.git | mujs/ (COPYING) |
| `nghttp2` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/nghttp2/nghttp2.git | nghttp2/ (COPYING) |
| `nghttp3` | MIT | `main` | https://github.com/ngtcp2/nghttp3.git | nghttp3/ (COPYING) |
| `ngtcp2` | MIT | `main` | https://github.com/ngtcp2/ngtcp2.git | ngtcp2/ (COPYING) |
| `nvcodec-headers` | MIT | 未固定（默认分支，构建时 HEAD） | https://github.com/FFmpeg/nv-codec-headers.git | nvcodec-headers/ (LICENSE) |
| `ogg` | BSD-3-Clause | 未固定（默认分支，构建时 HEAD） | https://github.com/xiph/ogg.git | ogg/ (COPYING) |
| `openal-soft` | LGPL-2.0-or-later | 未固定（默认分支，构建时 HEAD） | https://github.com/kcat/openal-soft.git | openal-soft/ (COPYING) |
| `openssl` | Apache-2.0 | 未固定（默认分支，构建时 HEAD） | https://github.com/openssl/openssl.git | openssl/ (LICENSE.txt) |
| `opus` | BSD-3-Clause | `main` | https://github.com/xiph/opus.git | opus/ (COPYING) |
| `opus-dnn` | BSD-3-Clause (Opus model data) | 归档校验 `SHA256=8a07d57c4fce6fb30f23b3e0d264004e04f1d7b421f5392ef61543d021a439af` | https://media.xiph.org/opus/models/opus_data-8a07d57c4fce6fb30f23b3e0d264004e04f1d7b421f5392ef61543d021a439af.tar.gz | opus-dnn/ (COPYING<br>NOTICE.txt) |
| `rubberband` | GPL-2.0-or-later | `default` | https://github.com/breakfastquay/rubberband.git | rubberband/ (COPYING) |
| `shaderc` | Apache-2.0 | `main` | https://github.com/google/shaderc.git | shaderc/ (LICENSE) |
| `speex` | BSD-3-Clause | `main` | https://github.com/xiph/speex.git | speex/ (COPYING) |
| `spirv-cross` | Apache-2.0 | `main` | https://github.com/KhronosGroup/SPIRV-Cross.git | spirv-cross/ (LICENSE) |
| `spirv-headers` | MIT | `main` | https://github.com/KhronosGroup/SPIRV-Headers.git | spirv-headers/ (LICENSE) |
| `spirv-tools` | Apache-2.0 | `main` | https://github.com/KhronosGroup/SPIRV-Tools.git | spirv-tools/ (LICENSE) |
| `subrandr` | MPL-2.0 | `master` | https://github.com/afishhh/subrandr.git | subrandr/ (LICENSE) |
| `svtav1` | BSD-3-Clause | `main` | https://github.com/AOMediaCodec/SVT-AV1.git | svtav1/ (LICENSE.md) |
| `uavs3d` | BSD-3-Clause | 未固定（默认分支，构建时 HEAD） | https://github.com/uavs3/uavs3d.git | uavs3d/ (COPYING) |
| `uchardet` | MPL-1.1 | 未固定（默认分支，构建时 HEAD） | https://gitlab.freedesktop.org/uchardet/uchardet.git | uchardet/ (COPYING) |
| `vapoursynth` | LGPL-2.1-or-later | `master` | https://github.com/vapoursynth/vapoursynth.git | vapoursynth/ (COPYING.LESSER) |
| `vorbis` | BSD-3-Clause | 未固定（默认分支，构建时 HEAD） | https://github.com/xiph/vorbis.git | vorbis/ (COPYING) |
| `vulkan` | Apache-2.0 | `main` | https://github.com/KhronosGroup/Vulkan-Loader.git | vulkan/ (LICENSE.txt) |
| `x264` | GPL-2.0-or-later | 未固定（默认分支，构建时 HEAD） | https://code.videolan.org/videolan/x264.git | x264/ (COPYING) |
| `x265` | GPL-2.0-or-later | 未固定（默认分支，构建时 HEAD） | https://github.com/Multicorewareinc/x265.git | x265/ (COPYING) |
| `x265-10bit-lib` | GPL-2.0-or-later | — | （同上一项的源码，构建变体） | x265-10bit-lib/ (COPYING) |
| `x265-8+10bit` | GPL-2.0-or-later | — | （同上一项的源码，构建变体） | x265-8+10bit/ (COPYING) |
| `xxhash` | BSD-2-Clause | `dev` | https://github.com/Cyan4973/xxHash.git | xxhash/ (LICENSE) |
| `xz` | 0BSD AND LGPL-2.1-or-later AND GPL-2.0-or-later (per-file; see COPYING) | 未固定（默认分支，构建时 HEAD） | https://github.com/tukaani-project/xz.git | xz/ (COPYING<br>COPYING.GPLv2) |
| `zlib` | Zlib | `develop` | https://github.com/zlib-ng/zlib-ng.git | zlib/ (LICENSE.md) |
| `zstd` | BSD-3-Clause OR GPL-2.0-only | `dev` | https://github.com/meta/zstd.git | zstd/ (LICENSE<br>COPYING) |

> 说明：许可证标识按上游随附许可证原文核对；表中不展开源码归档中的第三方子组件。
> 维护者已确认（2026-12-20）按 GPLv3 组合作品条款分发 `libmpv-2.dll`，并接受不逐项固定/归档未固定静态依赖源码的现状；见 `third_party/README.md` 与根目录 `THIRD_PARTY_NOTICES.md`。
