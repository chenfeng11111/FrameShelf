# 补丁目录（mpv / FFmpeg）

本目录存放 FrameShelf 自建 libmpv/FFmpeg 构建时应用的补丁。`scripts/build-libmpv.ps1`
在配置编译之前，会按文件名排序依次把补丁应用到对应源码树：

```
third_party/patches/
├─ README.md                 # 本说明（不参与打补丁）
├─ mpv/
│  └─ 0001-*.patch           # 在 mpv 源码根目录以 patch -p1 应用
└─ ffmpeg/
   └─ 0001-*.patch           # 在 FFmpeg 源码根目录以 patch -p1 应用
```

## 登记规则

1. 文件名使用 `NNNN-简短描述.patch`（`NNNN` 为四位序号，按字典序应用），
   所属组件由子目录名（`mpv` / `ffmpeg`）决定；`.diff` 后缀也会被识别。
2. 补丁必须是 `-p1` 格式（`git format-patch` 或 `git diff` 生成，路径形如 `a/... b/...`），
   并且只修改对应组件源码树内的文件。
3. 每个补丁都要在 `third_party/versions.lock` 对应组件的 `patches` 数组中登记：
   文件名、用途摘要、补丁文件本身的 SHA-256。
4. 新增/修改补丁后必须重新运行 `scripts/build-libmpv.ps1` 验证可应用、可编译，
   并用 `scripts/package-sources.ps1` 重新归档到 `dist/sources/patches/`。
5. 当前构建**未应用任何补丁**（本目录仅有本说明）；`mpv/`、`ffmpeg/` 子目录在首次
   需要补丁时创建即可。

## 当前已登记补丁

无。
