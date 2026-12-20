# Microsoft Visual C++ Runtime（x64，随包运行库）

FrameShelf 的 `frameshelf.exe` 由 MSVC 工具链构建并动态链接 C++ 运行库，导入
`MSVCP140.dll` 与 `VCRUNTIME140.dll`，其中 `msvcp140.dll` 还依赖
`VCRUNTIME140_1.dll`。为保证便携目录 `dist/FrameShelf/` 在干净 Windows 10 2004+ /
Windows 11 x64 上无需预装 VC++ Redistributable 即可直接运行，`scripts/build.ps1`
会从本机 Visual Studio 的 VC Redist 目录复制以下**未修改**的 x64 运行库到便携目录根：

- `msvcp140.dll`
- `vcruntime140.dll`
- `vcruntime140_1.dll`

当前构建随附版本：`14.44.35211.0`（Visual Studio 2022，VC Redist `14.44.35112`）。

- 来源：`<Visual Studio 安装目录>\VC\Redist\MSVC\<版本>\x64\Microsoft.VC143.CRT\`
- 官方可再发行组件：<https://aka.ms/vs/17/release/vc_redist.x64.exe>
- 可再分发代码清单：<https://aka.ms/vs/17/redist.txt>
- 许可：Microsoft Visual C++ Redistributable 许可条款（随 Visual Studio 安装的
  Microsoft Software License Terms）；按可再分发代码清单随 FrameShelf 一并分发，
  未作修改。

Windows 10 2004+ / Windows 11 的 Universal CRT（`api-ms-win-crt-*.dll`）属于操作系统
组件，不随包分发。
