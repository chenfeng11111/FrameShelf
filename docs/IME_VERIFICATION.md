# 中文 IME 人工验证记录（P5-11）

> 验证日期：2026-12-20  
> 环境：Windows 开发机（x64，2560×1440 桌面，`Win32` 原生窗口，系统中文键盘布局 `00000804` / Microsoft 拼音）  
> 被测程序：`dist/FrameShelf/frameshelf.exe`（真实窗口），独立 `LOCALAPPDATA` 与夹具副本  
> 结论：**通过**。Rune 在真实中文输入法下的组合态、候选框定位与 Enter/Esc 分流均符合预期；验证中发现并修复了默认窗口宽度下工具栏搜索框被压缩的问题。

## 1. 验证方法

- 通过 Win32 鼠标/键盘事件操作真实窗口：先点击输入框聚焦，再用系统中文输入法键入拼音，截图确认组合态 preedit 与候选框位置；按 Space 提交候选，按 Enter / Esc 验证提交与取消路径。
- 提交结果通过界面截图、SQLite（`media` / `tags` / `tag_groups`）与 `settings.json` 交叉确认，不只依赖画面文字。
- 使用的输入数据：
  - 搜索：`nihao` → 候选「1 你好」；`zhong` → 候选「1 中」
  - 重命名：`ceshi` → 「1 测试」
  - 新标签：`fenlei` → 「1 分类」
  - 标签分组：`zhuanti` → 「1 专题」
  - 评分备注：`beizhu` → 「1 备注」
  - 新建文件夹：`mulu` → 「1 目录」

## 2. 覆盖结果

| 输入场景 | 组合态与候选框 | Enter / Esc 行为 | 提交结果 |
| --- | --- | --- | --- |
| 浏览区搜索框 `search-input` | 组合态拼音带下划线显示；候选条紧贴搜索框下方定位，不遮挡输入框 | 组合态按 Enter 由输入法提交原始字母 `nihao`，不会提前触发搜索提交；组合态按 Esc 只取消组合并保持输入框焦点（后续继续键入仍能弹出候选） | Space 提交「你好」后进入搜索筛选路径；ASCII/中文均正常 |
| 重命名输入框（F2，`browse-rename-input`） | 候选条位于重命名输入条正下方 | 组合态 Esc 只取消组合并恢复原名 `IMG_0001`，重命名条保持打开；再次 Esc 才取消重命名 | `ceshi` → Space → Enter 成功重命名为 `测试.jpg`，数据库记录路径同步更新为 `2月\2024\春游\测试.jpg`，磁盘文件存在 |
| 标签管理「新标签名称」（`tag-new-name`） | 候选条位于输入框下方（浮在标签列表上方） | 组合态提交后 Enter 创建标签 | `fenlei` → `分类` 写入 `tags`（id=6），输入框清空 |
| 标签分组输入弹窗（`dialog-text-prompt` / TextPromptDialog） | 候选条锚定在弹窗输入框下方 | 提交后 Enter 触发默认按钮创建分组 | `zhuanti` → `专题` 写入 `tag_groups`（id=4） |
| 评分备注多行输入（`dialog-rating-note-input`） | 候选条锚定在多行文本框光标处 | 正常候选提交后点击「保存」 | `beizhu` → `备注` 写入 `settings.json` 的 `ratingNote` |
| 新建文件夹输入弹窗（TextPromptDialog） | 候选条锚定在弹窗输入框下方 | 提交后 Enter 触发默认按钮 | `mulu` → 在资源库根目录创建 `目录` 文件夹 |

## 3. 发现的问题与处理

### 3.1 默认窗口宽度下搜索框被压缩

- 现象：在 1320×840 默认窗口（三栏中间栏约 650 px）下，`browse-toolbar` 的固定宽度子控件总宽超过可用宽度，Rune 横向 flex 把带 `w(210)` 的 `search-input` 压缩到约 16 px，搜索框在默认尺寸几乎不可见/不可用（最大化 2560×1440 时正常，上述搜索 IME 验证在最大化窗口完成）。
- 修复：`crates/frameshelf-ui/src/views/browse.rs` 将工具栏从固定 `.h(32.0)` 改为 `.min_h(32.0)` + `.flex_wrap()`，窄宽度时工具项换行而不是压缩搜索框；所有控件保持可用。
- 回归：在 `crates/frameshelf-app/tests/phase3_ui.rs` 的 `open_library_browse_folder_filter_search_sort_zoom_selection_and_thumbs` 增加断言：1280 px 宽度下 `search-input` 宽度 `>= 180` px；目标测试通过。
- IME 影响：本修复只改变工具栏布局，不改变 `text_input` 托管、组合态或 `on_input_change` / `on_submit` 路径。

### 3.2 Rune IME 能力结论

- 组合态 preedit、候选框定位（单行输入框、多行文本区、模态弹窗内输入）、Space 提交、组合态 Enter/Esc 分流与组合结束后 Enter/Esc 均满足旧版交互要求。
- 无需新增兜底编辑控件；保留 `TextEdit` 受控模型与组合态守卫的实现方式即可。

## 4. 相关自动化回归（已有）

- `phase3_ui`：`search-input` 焦点/键盘提交、文本输入、标签选择器、评分备注、重命名条等 headless 场景。
- `docs/spikes/rune-ui.md` §2.4：Rune headless IME `Preedit` / `Commit`、`focused_preedit`、`ime_area` 与组合态 Enter/Esc 守卫测试。
