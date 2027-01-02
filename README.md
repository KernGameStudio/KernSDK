# KernSDK

[Kern](https://github.com/KernGameStudio/KernSDK) 是面向小米手环快应用的原生扩展开发套件（Apache-2.0）。使用 Rust 或 C 编写程序，经 WebAssembly 编译为 Cortex-M33 原生机器码（AOT），在手环上直接访问整块屏幕、2D/3D 图形、物理、触摸、加速度计与蓝牙耳机音频。

- **一份 `.rpk` 全机型通用**：打包出的快应用不区分机型，手环侧的 Kern 引擎内核负责按设备执行。
- **内置无手环预览**：自带跨平台预编译 `prebuilt/render.wasm`，纯 Rust 开发者无需安装 LLVM/Clang 即可在电脑端出图与交互测试（像素与真机一致，包含 `"Powered by Kern"` 开屏动画）。
- **真机热重载与性能剖析**：配套 `kern dev / log / inspect / call / install` CLI 与 AstroBox 手机调试助手源码。

## 支持设备与固件

| 设备 | 固件 | 屏幕 |
| --- | --- | --- |
| 小米手环 9 Pro | `3.1.190` | 336 × 480 |
| 小米手环 10 / NFC | `3.1.33` | 212 × 520 |
| 小米手环 10 Pro | `3.101.043` | 336 × 480 |
| 小米手环 11 / NFC | `4.100.179` `4.100.211` | 212 × 520 |

## 环境准备

- **Node.js 22.12+** 与 **pnpm**（或 npm）
- **Rust** + `wasm32-unknown-unknown` 目标：`rustup target add wasm32-unknown-unknown`
  - 若使用 C 开发应用，另需带 `wasm32` 后端的 Clang 与 `wasm-ld`（macOS 可通过 `brew install llvm lld` 安装）
- **WAMR 2.4.6 的 `wamrc`**（仅 `kern build` / `kern dev` 生成真机 `.aot` 时需要；纯 `kern preview` 不需要）：
  - 可通过环境变量 `WAMRC=/path/to/wamrc` 指定已有 `wamrc 2.4.6`；
  - 或运行 `pnpm run setup:wamr` 按平台自动准备（Windows x64 / Intel macOS 自动下载官方预编译包；Apple Silicon macOS 会使用 LLVM 18 从官方固定版本源码编译原生 arm64 `wamrc`，需先 `brew install llvm@18 cmake`）。

## 5 分钟快速开始

```sh
pnpm install --ignore-scripts
pnpm kern new mygame          # 加 --c 使用 C 模板
cd mygame
pnpm kern preview             # 在 336×480 与 212×520 两种屏幕上出图，无需手环
pnpm kern build               # 编译 .thumb.aot 并打包 dist/mygame.rpk
```

> **签名提示**：当前工作目录下存在 `sign/private.pem` 和 `sign/certificate.pem` 时，`kern build` 自动打出正式发布包；否则使用调试证书签名（仅限开发测试，切勿将 `sign/` 提交进仓库）。

## CLI 命令一览

| 命令 | 作用 |
| --- | --- |
| `kern new <目录> [--c]` | 创建 Rust 或 C 最小项目脚手架 |
| `kern preview [app.json]` | 编译 WASM 并在电脑端按双分辨率渲染预览图（支持 `--script`、`--every`） |
| `kern build [app.json]` | 源码 → WASM → Cortex-M33 AOT（含符号与 f64 校验）→ `.rpk` |
| `kern link [地址] <配对码>` | 与手机 AstroBox「Kern 调试助手」配对（只需一次） |
| `kern dev [app.json]` | 编译、增量热重载到真机并监听保存自动更新 |
| `kern log` | 查看程序与调试内核实时日志 |
| `kern inspect [--nodes]` | 查看内存、运行程序、每帧耗时与节点树 |
| `kern call <名字> [内容]` | 调用运行中程序的 `kern_invoke` |
| `kern install <应用.rpk>` | 经 AstroBox 推送安装 `.rpk` |
| `kern devices` | 列出已连接的手环 |

以上调试命令均支持 `--json`（每行一个 JSON 对象），方便 IDE 或脚本集成。

## 目录结构

| 目录 | 内容 |
| --- | --- |
| `sdk/include/` | ABI 2 C 头文件（`kern_abi2.h`、`kern.h`、`kern_draw.h`、`kern_scene.h`、`kern_tree.h`、`kern_compute.h`） |
| `sdk/rust/` | `kern` Rust crate（2D/3D 图形、2D 物理、倾斜与动效、音频与蓝牙耳机、界面树、场景框架） |
| `sdk/js/` | 快应用桥接 `kern.js`、`touch.js` 与浏览器/IDE 预览宿主 `preview.mjs` |
| `sdk/scene/` | 场景框架编译器与 JSON Schema |
| `tools/` | `kern` CLI、RPK/AOT 打包器、桌面预览器、场景编译工具、真机调试与 AstroBox 调试助手源码 |
| `prebuilt/render.wasm` | 预编译跨平台桌面预览光栅器（由闭源 Kern 引擎定期同步，确保像素与真机一致） |
| `examples/demo/` | **Kern 测试**完整官方范例（跑分、3D 场景、2D 物理、传感器、界面树、双视图） |
| `docs/` | [开发指南](docs/engine.md) · [双指触控](docs/two-finger-touch.md) · [场景框架](docs/framework.md) · [场景框架 0.2](docs/framework-0.2.md) · [真机调试](docs/debug.md) · [线协议规范](docs/protocol.md) |

## 常用脚本

```sh
pnpm test                # 运行 Rust SDK、预览器、调试插件与 CLI 端到端冒烟测试
pnpm run build:demo      # 编译并打包官方全能力范例 dist/Demo-Kern.rpk
pnpm run build:plugin    # 编译打包手机调试助手 dist/Kern-Debug-Assistant.abp（需 wasm32-wasip2）
```
## Kern开发者交流QQ群:1103789912

# Kern 商业化运营公告

各位开发者，大家好！

为支持引擎的持续开发和维护，Kern 开发团队要求在 AstroBox 或 SixOne 发布的付费 Kern 快应用接入赞助白名单。Kern 负责审核和维护名单，两个平台按包名核验。免费快应用无需申报或缴费。

## 一、资源审核规范

- 基于 Kern 开发的付费快应用应当获取 Kern 赞助授权后上架，可在插件市场搜索「Kern创作者中心」发起申请工单，免费作品不受影响。
- 禁止上架以逆向方式抄袭、复制、剽窃 Kern 引擎为快应用提供原生能力的 Canopus 模块。

## 二、接入 Kern 赞助名单流程

在相应平台打开插件「Kern创作者中心」，进入「作品」并点击「新申报作品」。填写安装包 `manifest.json` 中的 `package`，至少勾选一个上架平台，可同时勾选两个。

- **选择 AstroBox**：须填写爱发电创作者 `user_id` 和作品 `plan_id`，可粘贴购买链接自动提取。
- **选择 SixOne**：须填写大于 0 元的上架价格。
- 已有爱发电登记的作品，可用原包名单独补报 SixOne。

提交后请在「工单」查看审核进度。白名单中对应包名的状态为 `active` 后，方可向平台提审、上架或更新。

## 三、每月申报细则

每位创作者按各渠道实际收入的 4% 缴费，每个渠道每月独立封顶 500 元。两个渠道分别计算，同一渠道内的所有已核准付费作品合并计费。每月申报北京时间上一个自然月的收入。

**AstroBox 渠道**

自动查询爱发电订单，按销售额扣除 6% 手续费后的收入计费。达到该渠道上限即停查。关闭插件页面后仍可后台查询，返回时查看进度。中断后可稍后续查。进度只保存在内存中，退出登录或结束 AstroBox 进程后清除。

**SixOne 渠道**

按作品手动填写上月订单量和实际到账金额，无需再扣除手续费。

例如，若上月 AstroBox 实际收入为 15,000 元，SixOne 实际到账 2,000 元，两个渠道分别应缴 500 元和 80 元，共 580 元。

## 四、缴费与核查

在「缴费」按渠道分别提交。核对金额后，用支付宝扫描插件内的经营码付款，填写作者名及交易订单号。零收入可报零，无需付款。如需补款，请在原工单继续办理。

提交前须勾选确认申报的实际收入正确，并同意后续回查不符时下架相关作品。提前封顶时只确认截至封顶时已统计的收入。授权撤销后，平台将下架作品并停止新购，已购用户的原有权益保留。

OrPudding & 蜃晞芒

## 许可

本仓库全部代码、示例与文档按 [Apache-2.0](LICENSE) 开源；使用本 SDK 开发的应用可自由选择任意许可证。第三方声明见 [THIRD_PARTY.md](THIRD_PARTY.md)。
