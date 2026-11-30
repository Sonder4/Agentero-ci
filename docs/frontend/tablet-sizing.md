# 平板尺寸规则

平板（Android，短边 ≥ 600 dp）不用单独的界面，复用桌面的 Tauri + React 工作区。本页说明平板上额外生效的尺寸规则：字号、触控区、栏高和左侧栏宽度。下面写的都是已经实现的行为，数值以代码为准。

数值集中在两处：

- `src/tablet-ui.css`：CSS token 和套在基础组件上的规则。
- `src/lib/ui/tablet-sizing.ts`：代码要用的数值（文件树行高、编辑器默认字号）和尺寸检查函数。

左侧栏宽度单独在 `src/lib/shell/layout-persist.ts`。

由两份测试固定：`test/tablet-sizing.test.ts`（字号、控件尺寸、触控区）和 `test/tablet-rail-rotation.test.ts`（左侧栏转屏、分屏）。改数值时要同时改测试。

## 单位与缩放

- 所有数值都是 CSS px。在 Android WebView 里 1 CSS px 就是 1 dp（`tablet-sizing.ts` 文件头注释）。
- 平板外观设置显示 100% 时，界面文字及普通 rem 尺寸是原尺寸的 85%，1rem 为 13.6 dp。纯图标按钮及其图标用原尺寸的 95%。设置中的界面缩放继续乘到这两个比例上。
- 文件树虚拟列表的行高要用 px 计算，所以乘了 `uiScale`：`Math.round(TABLET_TREE_ROW_PX × uiScale)`（`src/components/sidebar/file-tree/hooks/use-tree-reveal.ts`）。

## 生效范围

- 判断平板：`isTabletWorkspace()`（`src/lib/core/tauri.ts`）。条件是 UA 含 `Android`、URL 没有 `mobilePreview=1`、屏幕短边 ≥ `TABLET_MIN_SHORT_EDGE_DP`（600）。
- 启动时 `src/main.tsx` 调 `applyTabletUi(isTabletWorkspace())`，在 `<html>` 上加 `data-tablet-ui` 属性（`tablet-sizing.ts` 的 `applyTabletUi`）。加在根元素上，所以弹出的菜单、对话框和 toast 也会用平板尺寸。
- `tablet-ui.css` 的每条规则都限定在 `:root[data-tablet-ui]` 下，桌面和手机都不会匹配。`tablet-sizing.test.ts` 会检查：去掉注释后，没有一条规则缺少这个前缀。
- 规则套在基础组件的 `data-slot` 上（按钮、工具栏按钮、输入框、下拉、菜单项、对话框、徽章、标签条、toast、文件树行等），不改业务组件。测试会检查这些选择器都在。
- 层叠：组件规则没有放进 layer，所以不用 `!important` 也能盖过 Tailwind 工具类。需要让位给工具类的规则（例如 `position`）放在 `@layer base`（`tablet-ui.css` 文件头注释）。

## 参考设备

Xiaomi Pad 7 Pro，360 dpi（DPR 2.25），横屏 1422 × 949，竖屏 949 × 1422（`test/tablet-sizing.test.ts` 的 `VIEWPORTS`）。尺寸检查在这两个视口下跑。测试还要求横屏时，去掉顶栏、标签条、工具栏和状态栏以后，正文高度至少 700，并且超过 949 的 75%。

## 字号

按默认缩放计算，各档按原字号的 85% 显示。caption 为 10.2 dp，也是平板尺寸审计的字号下限。

| 档位 | 原字号（dp） | 现字号（dp） |
|---|---:|---:|
| display | 28 | 23.8 |
| title | 22 | 18.7 |
| section | 18 | 15.3 |
| card | 16 | 13.6 |
| body / control | 15 | 12.75 |
| nav | 14 | 11.9 |
| compact | 13 | 11.05 |
| caption | 12 | 10.2 |

- 「字号下限」一节把桌面上小于 12 的 Tailwind 字号类（`text-[0.5rem]` 到 `text-[0.7rem]` 等）都抬到 caption。
- 需要指定角色的文字用 `data-tablet-text="display|title|section|body|caption"`（「字号角色」一节）。
- Dockview 标签条的字号用 nav，标签组 chip 用 caption（`:root[data-tablet-ui]` token 块里的 `--dv-*` 变量）。
- Markdown 正文：如果用户没改过桌面默认字号 14，平板上使用 16 dp 正文默认值；用户在设置里选过别的值就按用户的（`tabletEditorFontSize`、`TABLET_EDITOR_DEFAULT_PX`，在 `src/components/workspace/workspace-host.tsx` 里用到）。

## 触控区

数值在 `tablet-sizing.ts` 的 `TABLET_SIZING`，对应的 CSS token 在 `tablet-ui.css`，测试会检查两边一致：

- 最小触控区 44 × 44（`minHitPx`，`--tablet-hit`）。
- 纯图标按钮的视觉宽高为 34.2 dp，标准图标为 19 dp。触控区横向为 44 dp，纵向为 48 dp。相邻图标按钮的视觉间距为 13.8 dp，使可触控区之间仍留 4 dp。
- 文字按钮的宽度跟随文字长度，两侧使用按字号计算的等量留白，标签水平和垂直居中。默认、大号、小号按钮的视觉高度分别为 37.4、44.2、30.6 dp。通用文字按钮通过透明触控区补足 44 dp。文件名列表和表单保留原有阅读方向的对齐方式。

尺寸检查函数 `auditTabletSizing`（`tablet-sizing.ts`）按上面的规则检查渲染出来的界面：字号小于 10.2 dp、触控区不够大、相邻触控区间距小于 4。以下情况不算间距问题：同一种行角色（标签、菜单项、选项、树节点、单选）的行、带 `data-path` 的文件树行、互相嵌套的元素。带 `data-tablet-audit-skip`、可编辑正文、`aria-hidden` 的元素不检查。开发版在平板上会挂一个 `agenteroTabletAudit()`（`installTabletAuditHook`，`main.tsx` 里只在 `import.meta.env.DEV` 且是平板时安装）。在 WebView 控制台（chrome://inspect）里运行，就能按真实布局列出问题。

## 控件和栏的尺寸

`tablet-ui.css` 的 `:root[data-tablet-ui]` token 块：

| 用途 | 尺寸（dp） |
|---|---:|
| 顶栏 / 工具栏最小高度 / 编辑器状态栏 | 36 / 44 / 30.6 |
| 文件树行高，与 TABLET_TREE_ROW_PX 一致 | 44 |
| 合并顶栏与文档标签条 | 44 |
| 分段控件（文字 / 纯图标） | 34 / 38 |
| 输入框 | 44 |
| 可交互徽章（最小视觉高度） | 27.2 |
| 圆角（大 / 中 / 小） | 10.2 / 8.5 / 6.8 |

打开文档标签后，平板的论文阅读、写作与设置入口和文档标签共用一排。左栏收起或切换成抽屉时，导航移到标签条前端。没有打开 Vault 时，设置仍可从顶栏进入。

平板重新连接到原来的电脑 Vault 时，会刷新文件树和论文库，并重新读取已打开的文本和论文笔记。遇到电脑上的版本和未保存的平板草稿冲突时，沿用桌面端的提示，保留编辑中的草稿。

文件树和 PDF 都允许手指滑动滚动。静止按住 400 ms 且移动未超过 8 CSS px 时，文件树打开菜单，PDF 选中按住处的词。平板菜单省略「在文件管理器中显示」。广场内嵌代理在 Android WebView 使用 Wry 的 HTTP(S) 本地域名。

## 左侧栏宽度

常量和计算函数在 `src/lib/shell/layout-persist.ts`，接到面板上的逻辑在 `src/hooks/use-shell-layout.ts`（`TABLET_RAILS = isTabletWorkspace()`）。

- 默认宽度：窗口宽度的 14%（`TABLET_SIDEBAR_DEFAULT_RATIO`），横竖屏都按这个比例，对齐 macOS 的 desktop-reference。默认值也要经过下面的上下限（`defaultLeftRailPx` → `clampRailPx`）。例如 1280 宽时是 179，800 宽时是 112。
- 拖动上限：窗口宽度的 18%（`TABLET_SIDEBAR_MAX_RATIO`），并且不超过 240（`TABLET_SIDEBAR_MAX_PX`），取两者中较小的（`railMaxPx`）。
- 最窄 104（`TABLET_SIDEBAR_MIN_PX`）。竖屏允许比桌面最小值（160）更窄，这样 14% 的比例能保持。
- 分屏或小窗：窗口可能比判定为平板的屏幕窄得多，算出来的上限可能小于 104。这时面板的 `maxSize` 按 104 算（`leftRailMaxPx`，由 `useLeftRailMaxSize` 在视口变化时重新计算），`clampRailPx` 也返回 104。上限低于下限时，面板没法布局。
- 桌面不受影响：默认 200，最窄 160，上限 30%（`DESKTOP_SIDEBAR_*`）。

### 转屏

- 用户拖出来的宽度存成「占窗口宽度的比例」，按布局模式分别记（`commitShellRailWidths`）。只有用户拖动或双击复位时才保存（`src/App.tsx` 的 `commitUserRailPx`；沉浸阅读时不保存；小于 80 px 的宽度当作拖关，不保存，见 `RAIL_RECORD_MIN_PX`）。
- 转屏时，窗口 resize 事件经 150 ms 防抖以后（`RAIL_BOOT_RESIZE_DEBOUNCE_MS`），`use-shell-layout.ts` 里只在平板上注册的 effect 会重设左侧栏宽度：
  - 用户拖过：保存的比例乘以新的窗口宽度，再限制在新视口的上下限里（`railWidthsForSlot` → `railPxFromRatio`，再 `clampRailPx`）。
  - 没拖过：回到新视口下的默认宽度（`defaultLeftRailPx`）。
  - 左侧栏收起或在沉浸阅读时不处理。
- 这次重设是程序调整，不会存成用户宽度。所以竖屏时被上限压窄的宽度，回到横屏后会恢复成用户原来拖的宽度。
- `test/tablet-rail-rotation.test.ts` 固定了这几种情况：没拖过时 1280 → 800 → 1280 是 179 → 112 → 179，并且没有保存；横屏拖到 220，竖屏被压窄，回到横屏还是 220，保存的值不变；500 宽的分屏上限是 104；全宽时上限是 18%。
