# 开发环境检测报告

检测日期：2026-12-11  
检测目录：`D:\Project\FrameShelf`

> 注：本文记录 WPF 归档阶段的环境与构建验证；原 C# / WPF 源码（含 `legacy/wpf/FrameShelf.sln`）现保存在 `archive/wpf` 存档分支，`main` 为 Rust 实现。

## 1. 环境状态

| 项目 | 状态 | 版本 / 说明 |
| --- | --- | --- |
| Windows | ✅ | Windows 10.0.26300，x64 |
| .NET SDK | ✅ | 10.0.103（`C:\Program Files\dotnet\sdk\10.0.103`） |
| .NET 运行时 | ✅ | Microsoft.NETCore.App 10.0.9 |
| Windows Desktop 运行时 | ✅ | Microsoft.WindowsDesktop.App 10.0.9（WPF 必需） |
| WPF 模板 | ✅ | `dotnet new wpf` 可用 |
| Git | ✅ | 2.52.0.windows.1 |
| Git 用户身份 | ✅ | `chenfeng` / 邮箱已配置 |
| NuGet 访问 | ✅ | 可正常查询与还原 nuget.org |
| winget | ✅ | 1.30.320 |
| VC++ 2015–2022 x64 运行库 | ✅ | 14.51.36247.00（libVLC / 原生库依赖） |
| MediaInfo CLI | ✅ | 26.10（MediaArea.MediaInfo） |

## 2. 已执行的安装与配置

### 2.1 MediaInfo CLI（开发期验证用）

```powershell
winget install --id MediaArea.MediaInfo -e --accept-source-agreements --accept-package-agreements
```

验证：

```text
MediaInfo Command line,
MediaInfoLib - v26.10
```

> 应用运行时仍使用 `MediaInfo.Wrapper.Core` / `MediaInfo.Core.Native` 随包分发的原生库，不依赖系统 CLI。

### 2.2 Git 用户身份

```powershell
git config --global user.name "chenfeng"
git config --global user.email "chenfeng124124@qq.com"
```

验证：

```text
user.name=chenfeng
user.email=chenfeng124124@qq.com
```

## 3. 无需额外安装

| 组件 | 说明 |
| --- | --- |
| VLC | 不需要单独安装。`VideoLAN.LibVLC.Windows` NuGet 包会复制 libVLC 到输出目录。 |
| MediaInfo 运行库 | 不需要单独安装。`MediaInfo.Core.Native` NuGet 包提供原生库。 |
| Visual Studio | 不是必需。`dotnet build` / `dotnet run` 即可开发；VS 或 Rider 只是可选的 IDE。 |
| Windows SDK | WPF 所需引用程序集随 .NET SDK / Windows Desktop 运行时提供。 |

## 4. 构建验证

已执行：

```powershell
dotnet build legacy/wpf/FrameShelf.sln -c Debug
```

结果：

```text
已成功生成。
0 个警告
0 个错误
```

## 5. 环境检查命令

```powershell
dotnet --info
dotnet new list wpf
git --version
MediaInfo --Version
```
