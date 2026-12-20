# libmpv 预编译包的静态依赖清单

> 生成来源：`shinchiro/mpv-winbuild-cmake` tag `20261210`（commit `75033c1e5b207aee88d0c44a5839331ba64dfb5d`）的 `packages/*.cmake`，由 `mpv` 的 `DEPENDS` 递归展开，并补入 x86_64 构建下 FFmpeg 的条件依赖（`uavs3d`、`davs2`、`x265-8+10bit`）。
> 用途：`libmpv-2.dll` 静态链接了下列第三方库，发布时需要按 GPL 条款提供它们的对应源码（或书面要约）。
> **限制**：未写 `GIT_TAG` 的依赖在构建时取上游默认分支当时的 HEAD，提供方没有公布各依赖的 commit，因此本清单只能给出源码仓库地址，无法给出与二进制逐字节对应的依赖源码版本。

统计：共 87 项（含 mpv 与 FFmpeg）；其中 Git 依赖未固定版本 46 项、已固定标签/提交 33 项、源码归档 4 项。

| 依赖 | 源码地址 | 固定版本 | 直接依赖方 |
| --- | --- | --- | --- |
| amf-headers | https://github.com/GPUOpen-LibrariesAndSDKs/AMF.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| angle-headers | https://github.com/google/angle.git | `main` | mpv |
| aom | https://aomedia.googlesource.com/aom | `main` | ffmpeg |
| avisynth-headers | https://github.com/AviSynth/AviSynthPlus.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| brotli | https://github.com/google/brotli.git | 未固定（默认分支，构建时 HEAD） | curl, freetype2, libjxl, openssl |
| bzip2 | https://gitlab.com/bzip2/bzip2.git | 未固定（默认分支，构建时 HEAD） | ffmpeg, libarchive |
| c-ares | https://github.com/c-ares/c-ares.git | `main` | curl |
| curl | https://github.com/curl/curl.git | 未固定（默认分支，构建时 HEAD） | mpv |
| dav1d | https://code.videolan.org/videolan/dav1d.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| davs2 | https://github.com/saindriches/davs2.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| fast_float | https://github.com/fastfloat/fast_float.git | `main` | libplacebo |
| ffmpeg | https://github.com/FFmpeg/FFmpeg.git | commit `a08586ab61540afbf523538f6896af8969a22483` | mpv |
| fontconfig | https://gitlab.freedesktop.org/fontconfig/fontconfig.git | `main` | ffmpeg, libaribcaption, libass, subrandr |
| freetype2 | https://github.com/freetype/freetype.git | 未固定（默认分支，构建时 HEAD） | fontconfig, harfbuzz, libaribcaption, libass, libbluray, subrandr |
| fribidi | https://github.com/fribidi/fribidi.git | 未固定（默认分支，构建时 HEAD） | libass, mpv |
| glad | https://github.com/Dav1dde/glad.git | `glad2` | libplacebo |
| glslang | https://github.com/KhronosGroup/glslang.git | `main` | shaderc |
| graphengine | https://github.com/sekrit-twc/graphengine.git | 未固定（默认分支，构建时 HEAD） | libzimg |
| harfbuzz | https://github.com/harfbuzz/harfbuzz.git | `main` | ffmpeg, libass, subrandr |
| highway | https://github.com/google/highway.git | 未固定（默认分支，构建时 HEAD） | libjxl |
| lame | https://gitlab.com/shinchiro/lame.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| lcms2 | https://github.com/mm2/Little-CMS.git | 未固定（默认分支，构建时 HEAD） | ffmpeg, libjxl, libplacebo, mpv |
| libarchive | https://github.com/libarchive/libarchive.git | 未固定（默认分支，构建时 HEAD） | mpv |
| libaribcaption | https://github.com/xqq/libaribcaption.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| libass | https://github.com/libass/libass.git | 未固定（默认分支，构建时 HEAD） | ffmpeg, mpv |
| libbluray | https://code.videolan.org/videolan/libbluray.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| libbs2b | https://github.com/alexmarsev/libbs2b.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| libdvdnav | https://code.videolan.org/videolan/libdvdnav.git | 未固定（默认分支，构建时 HEAD） | ffmpeg, mpv |
| libdvdread | https://code.videolan.org/videolan/libdvdread.git | 未固定（默认分支，构建时 HEAD） | ffmpeg, mpv |
| libiconv | https://ftp.gnu.org/pub/gnu/libiconv/libiconv-1.19.1.tar.gz | 归档校验 `SHA256=9A06844846D664D7122161700C10A64480D7C7BCEAD3091925A785B38C91EDAB` | fontconfig, libass, libsdl2, libxml2, libzvbi, luajit, mpv |
| libjpeg | https://github.com/libjpeg-turbo/libjpeg-turbo.git | `main` | lcms2, libjxl, libwebp, mpv |
| libjxl | https://github.com/libjxl/libjxl.git | `main` | ffmpeg |
| libmodplug | https://github.com/Konstanty/libmodplug.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| libmysofa | https://github.com/hoene/libmysofa.git | `main` | ffmpeg |
| libopenmpt | https://lib.openmpt.org/files/libopenmpt/src/libopenmpt-0.8.10+release.autotools.tar.gz | 归档校验 `SHA256=976D259288C40CD285771F77D09EFF3D02514511D5677ECFCFB53BE5013317E2` | ffmpeg |
| libplacebo | https://github.com/haasn/libplacebo.git | 未固定（默认分支，构建时 HEAD） | ffmpeg, mpv |
| libpng | https://github.com/glennrp/libpng.git | 未固定（默认分支，构建时 HEAD） | ffmpeg, freetype2, harfbuzz, libjxl, libwebp, libzvbi, mpv |
| libpsl | https://github.com/rockdaboot/libpsl.git | 未固定（默认分支，构建时 HEAD） | curl |
| libsamplerate | https://github.com/libsndfile/libsamplerate.git | 未固定（默认分支，构建时 HEAD） | rubberband |
| libsdl2 | https://github.com/libsdl-org/SDL.git | `SDL2` | libopenmpt, mpv, openal-soft |
| libsixel | https://github.com/saitoha/libsixel.git | 未固定（默认分支，构建时 HEAD） | mpv |
| libsoxr | https://gitlab.com/shinchiro/soxr.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| libsrt | https://github.com/Haivision/srt.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| libssh | https://gitlab.com/libssh/libssh-mirror.git | 未固定（默认分支，构建时 HEAD） | curl, ffmpeg |
| libudfread | https://code.videolan.org/videolan/libudfread.git | 未固定（默认分支，构建时 HEAD） | libbluray |
| libunibreak | https://github.com/adah1972/libunibreak.git | 未固定（默认分支，构建时 HEAD） | libass |
| libva | https://github.com/intel/libva.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| libvpl | https://github.com/intel/libvpl.git | `main` | ffmpeg |
| libvpx | https://chromium.googlesource.com/webm/libvpx.git | `main` | ffmpeg |
| libwebp | https://chromium.googlesource.com/webm/libwebp.git | `main` | ffmpeg |
| libxml2 | https://github.com/GNOME/libxml2.git | 未固定（默认分支，构建时 HEAD） | ffmpeg, fontconfig, libarchive, libbluray |
| libzimg | https://github.com/sekrit-twc/zimg.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| libzvbi | https://github.com/zapping-vbi/zvbi.git | `main` | ffmpeg |
| luajit | https://github.com/openresty/luajit2.git | `v2.1-agentzh` | mpv |
| lzo | https://www.oberhumer.com/opensource/lzo/download/lzo-2.10.tar.gz | 归档校验 `SHA1=4924676a9bae5db58ef129dc1cebce3baa3c4b5d` | libarchive |
| mpv | https://github.com/mpv-player/mpv.git | commit `afd386480c27e8556e9fdef503a9ca82ab754d4f` | — |
| mujs | https://codeberg.org/ccxvii/mujs.git | 未固定（默认分支，构建时 HEAD） | mpv |
| nghttp2 | https://github.com/nghttp2/nghttp2.git | 未固定（默认分支，构建时 HEAD） | curl |
| nghttp3 | https://github.com/ngtcp2/nghttp3.git | `main` | curl |
| ngtcp2 | https://github.com/ngtcp2/ngtcp2.git | `main` | curl |
| nvcodec-headers | https://github.com/FFmpeg/nv-codec-headers.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| ogg | https://github.com/xiph/ogg.git | 未固定（默认分支，构建时 HEAD） | libopenmpt, speex, vorbis |
| openal-soft | https://github.com/kcat/openal-soft.git | 未固定（默认分支，构建时 HEAD） | ffmpeg, mpv |
| openssl | https://github.com/openssl/openssl.git | 未固定（默认分支，构建时 HEAD） | curl, ffmpeg, libarchive, libsrt, libssh, ngtcp2 |
| opus | https://github.com/xiph/opus.git | `main` | ffmpeg |
| opus-dnn | https://media.xiph.org/opus/models/opus_data-8a07d57c4fce6fb30f23b3e0d264004e04f1d7b421f5392ef61543d021a439af.tar.gz | 归档校验 `SHA256=8a07d57c4fce6fb30f23b3e0d264004e04f1d7b421f5392ef61543d021a439af` | opus |
| rubberband | https://github.com/breakfastquay/rubberband.git | `default` | ffmpeg, mpv |
| shaderc | https://github.com/google/shaderc.git | `main` | libplacebo, mpv |
| speex | https://github.com/xiph/speex.git | `main` | ffmpeg |
| spirv-cross | https://github.com/KhronosGroup/SPIRV-Cross.git | `main` | libplacebo, mpv |
| spirv-headers | https://github.com/KhronosGroup/SPIRV-Headers.git | `main` | shaderc |
| spirv-tools | https://github.com/KhronosGroup/SPIRV-Tools.git | `main` | shaderc |
| subrandr | https://github.com/afishhh/subrandr.git | `master` | mpv |
| svtav1 | https://github.com/AOMediaCodec/SVT-AV1.git | `main` | ffmpeg |
| uavs3d | https://github.com/uavs3/uavs3d.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| uchardet | https://gitlab.freedesktop.org/uchardet/uchardet.git | 未固定（默认分支，构建时 HEAD） | mpv |
| vapoursynth | https://github.com/vapoursynth/vapoursynth.git | `master` | ffmpeg, mpv |
| vorbis | https://github.com/xiph/vorbis.git | 未固定（默认分支，构建时 HEAD） | ffmpeg, libopenmpt |
| vulkan | https://github.com/KhronosGroup/Vulkan-Loader.git | `main` | libplacebo, libsdl2, mpv |
| x264 | https://code.videolan.org/videolan/x264.git | 未固定（默认分支，构建时 HEAD） | ffmpeg |
| x265 | https://github.com/Multicorewareinc/x265.git | 未固定（默认分支，构建时 HEAD） | x265-10bit-lib, x265-8+10bit |
| x265-10bit-lib | （同上一项的源码，构建变体） | — | x265-8+10bit |
| x265-8+10bit | （同上一项的源码，构建变体） | — | ffmpeg |
| xxhash | https://github.com/Cyan4973/xxHash.git | `dev` | dav1d, libplacebo |
| xz | https://github.com/tukaani-project/xz.git | 未固定（默认分支，构建时 HEAD） | libarchive |
| zlib | https://github.com/zlib-ng/zlib-ng.git | `develop` | curl, fontconfig, freetype2, lcms2, libarchive, libjxl, libopenmpt, libssh, libwebp, libxml2, openssl |
| zstd | https://github.com/meta/zstd.git | `dev` | curl, libarchive, openssl |

说明：

- `mpv` 与 `ffmpeg` 的 commit 来自预编译包自身报告的版本（`v0.42.0-269-gafd386480` / `N-129782-ga08586ab6`），已在 `third_party/versions.lock` 固定。
- `mpv.cmake` / `ffmpeg.cmake` 中的编译选项同样记录在 `third_party/versions.lock`。
- 构建脚本里属于其他产物（`mpv.exe` 播放器、文档、打包工具）的依赖没有列入。
- 各依赖的许可证已按上游随附原文逐项核对，许可证文本与机器可读清单见 `licenses/libmpv-static/`（87 项组件，抓取日期 2026-12-20）。未固定版本的依赖按其上游默认分支当日 HEAD 抓取，无法保证与构建时逐字节一致；维护者已确认（2026-12-20）接受该现状，不逐项固定/归档静态依赖源码，源码以上游仓库构建日期前后的版本为准（见 `THIRD_PARTY_NOTICES.md`）。
