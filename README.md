# rustWT

用 Rust 重写 [WT-Offline](https://github.com/10086-chinesemove/WT-Offline) 的底层数据格式层，
并提供可直接使用的命令行工具 `wtools`。

简体中文 · [English](README.en.md)

[![CI](https://github.com/YKLovePython/WT-Offline-Rust/actions/workflows/ci.yml/badge.svg)](https://github.com/YKLovePython/WT-Offline-Rust/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/YKLovePython/WT-Offline-Rust)](https://github.com/YKLovePython/WT-Offline-Rust/releases)

> 目标不是"让战雷本体变快"——客户端仍是闭源的 Dagor 引擎。Rust 重写带来的是：
> 本地服务器/启动器启动更快、内存更省、打补丁和解析数据更快、跨平台可构建。

## 现在能用什么

| 组件 | 对应上游 | 状态 |
|---|---|---|
| `wt-blk` | `packages/blk` | ✅ 二进制 BLK 读写、共享名表、文本输出、GUID |
| `wt-vromfs` | `packages/vromfs` | ✅ 容器、zstd + XOR、镜像文件表、读写 |
| `wt-jsonc` | `packages/jsonc` | ✅ 带注释 JSON |
| `wt-exepatch` | `packages/exepatch` | ✅ PE32+ 解析、特征码/字符串引用定位、补丁计划与写入 |
| `wt-patcher` | `packages/patcher` | ✅ 地址重写、GUI 脚本、功能开关、科技树、贴花占位、商店礼包、硬链接副本、native 站点解析与 `wto_ws.cfg` |
| `wtools` | 新的 CLI | ✅ 列包、解包、改包、BLK 转文本、JSONC、GUID、离线副本、本地服务器、打补丁、启动与诊断 |
| `wt-server` | `apps/server` | ✅ 单端口 HTTP/TLS、账号与登录注册、char 档案与研发/乘员/经济规则、matching 队列与战斗结算、IRC 聊天；联队/交易/网页商店不支持 |
| `wt-launcher` | `apps/launcher` | 🚧 最小 CLI 启动器已可用（`wtools launch` / `diagnose`）；Tauri GUI 未开始 |
| `wto-net` | `native/wto-net` | ✅ `wto_ws.dll`（上游 C Hook，`build.ps1` 构建）与 Rust 侧 native 站点解析、`wto_ws.cfg` |

**可玩闭环已打通**：建离线副本 → 登录/注册 → 机库档案 → 研发/购买/乘员/经济 → 匹配队列 →
推送本地战斗 → 结算并写回存档。仓库不包含任何补丁定义、游戏文件或硬编码地址；需要用
`--patches` 指向与你当前游戏版本匹配的补丁集（含 `exe/`、`gui/`、`native/`），并用
`wto_ws.dll` 做网络重定向与 LocalMP。详细支持范围见 [docs/SUPPORT.md](docs/SUPPORT.md)。
高版本游戏若补丁集尚未覆盖，`patch-apply` 会因关键补丁缺失拒绝生成，而不会写出半可用副本。

## 安装

### 下载预编译版

到 GitHub Releases 下载对应平台：

- `wtools-windows-x86_64.zip`
- `wtools-linux-x86_64.tar.gz`
- `wtools-macos-arm64.tar.gz`

解压后把 `wtools`（Windows 是 `wtools.exe`）放进 `PATH` 即可。

### 从源码安装

```bash
git clone <this-repo>
cd rustWT
cargo install --path crates/wtools
```

要求 Rust 1.85+。Windows 还需要链接器：Visual Studio Build Tools（MSVC）或 MinGW-w64。

## 用法

所有命令都只处理你本机已有的文件，不会联网，也不包含任何游戏文件。

```bash
# 看一个数据包里有哪些文件
wtools vromfs-list "char.vromfs.bin"

# 全部解包（会拒绝 ../、绝对路径和反斜杠，防止路径穿越）
wtools vromfs-extract "char.vromfs.bin" -o char/

# 把一个二进制 BLK 转成可读文本；共享名表用包里的 nm
wtools blk-text char/config/network.blk --shared char/nm

# 把带共享名表/压缩的 BLK 规范化为自包含二进制（打补丁、验证读写用）
wtools blk-reencode char/config/network.blk --shared char/nm -o network.blk

# 替换包里的一个文件，输出新包（也可 -o 指回原文件）
wtools vromfs-put "char.vromfs.bin" config/network.blk patched-network.blk \
  -o "char.patched.vromfs.bin"

# 带注释 JSON 转标准 JSON
wtools jsonc tuning/default.jsonc

# 计算离线礼包的确定性 GUID
wtools guid wto_pack_mig_15
```

### 离线副本与补丁

```powershell
# 只读预览：游戏版本、会被改写的服务器地址、补丁是否能应用
wtools patch-check "C:\Program Files (x86)\Steam\steamapps\common\War Thunder"

# 建离线副本并重写 char.vromfs.bin / aces.vromfs.bin 里的服务器地址。
# 默认用硬链接，不再复制 95 GB；重新生成的包和（可选的）aces.exe 会断开链接单独写。
wtools patch-apply "C:\Program Files (x86)\Steam\steamapps\common\War Thunder" `
  "D:\WT-Offline" --port 47115

# 有自己的补丁集时（目录下应有 exe/ 和 gui/），同时给 aces.exe 和 GUI 脚本打补丁
wtools patch-apply "...\War Thunder" "D:\WT-Offline" --patches .\patches

# 本地服务器还会卖多车礼包时，把礼包 id 注册进商店（可重复）
wtools patch-apply "...\War Thunder" "D:\WT-Offline" --patches .\patches `
  --multi-vehicle-pack wto_pack_bundle

# 只建硬链接副本，不修改任何包；跨盘或想完全独立时加 --copy
wtools game-copy "...\War Thunder" "D:\WT-Copy"
```

`patch-apply` 除了改地址，还会：

- 打开 `config/game_settings.blk` 里三个离线功能开关（跳过基础教学、直接使用 GJN 支付）；
- 去掉 `config/shop.blk` 里“研究后可见”“促销时可见”两个隐藏标记，让科技树显示全部载具；
- 默认放入占位贴花/涂装索引（1598 个贴花指向客户端自带的 `star` / `panther` 贴图），
  玩家自己复制了 `cache/` 时可加 `--no-placeholder-decals`；
- 把礼包车辆的 `wto_pack_<载具>` 和 Premium 档位的 GUID 写进 `config/gui.blk` 的
  `bundles/guid`，商店才能打开对应页面；
- 补丁集有 `native/` 时，在**原版** `aces.exe` 上解析 LocalMP 站点（与 exe 补丁同一套特征码/
  字符串引用/函数内搜索），把 `win64/wto_ws.dll` 和 `win64/wto_ws.cfg` 写进副本。`wto_ws.dll`
  默认取 `wtools` 旁边的文件，也可用 `--hook-dll` 指定；从源码构建可用
  `powershell -File native\wto-net\build.ps1`。仓库不含 `patches/native` 定义或任何地址。

输入必须是原版游戏目录。已经打过补丁的副本会被识别并拒绝（包里已经有
`dldata/downloadable_decals.blk`），避免在离线副本上再叠一层补丁。

写入 Steam 库目录前需要 `--steam-library-confirmed`；这是为了保护原版在线客户端。默认
跳过 `.game_logs`、`cache`、`replays`、`screenshots`、`usermissions` 等玩家数据目录。

### 最小启动器

```powershell
# 首次：用原版目录和补丁集建副本，启动本地服务器并启动离线客户端
wtools launch D:\WT-Offline --stock "...\War Thunder" --patches .\patches `
  --data D:\WT-Data --port 47115

# 之后直接启动（副本已存在）；游戏更新后加 --rebuild 重新打补丁
wtools launch D:\WT-Offline --data D:\WT-Data --port 47115

# 诊断：副本文件、hook 配置与 exe 版本、端口、账号
wtools diagnose --copy D:\WT-Offline --stock "...\War Thunder" `
  --data D:\WT-Data --port 47115
```

`launch` 启动游戏时使用离线默认参数 `-forcestart -nobeac -crashpad-disable-upload --nosteam`，
`--` 后面的额外参数会追加给 `aces.exe`。本地服务器与游戏同生命周期，游戏退出后关闭。
`wtools --help` 查看全部命令。

### 本地服务器（第一阶段）

```powershell
# 启动服务器；端口要和 patch-apply 写入的一致
wtools serve --game "C:\Program Files (x86)\Steam\steamapps\common\War Thunder" `
  --data D:\WT-Data --port 47115

# 也可以在命令行直接建账号（不加 --password 时从标准输入读取）
wtools account-add --data D:\WT-Data player Player
```

启动后浏览器打开 `http://127.0.0.1:47115/register` 注册账号。账号保存在
`D:\WT-Data\accounts.json`，TLS 证书在首次启动时生成到 `D:\WT-Data\tls\`（只出示给游戏，
不装进系统证书库）。`--verbose` 会打印每个请求。

服务器能回答健康检查、注册、登录（yuplay2 的 session token + JWT），并从 `--game` 指定的
游戏包读取新玩家模板、预备载具、任务数据，以及载具目录、科技树、解锁、军衔需求、乘员技能、
载具改装、研发效率、战斗经济、出生分数、奖章、支援飞机、道具和装饰等静态数据。登录后档案
按账号保存到 `saves/<userId>/profile.blk` 和 `saves/<userId>/cloud-settings/`。

已实现初始元数据、档案读写、客户端设置、EULA、首次选择、云设置同步、研发与购买载具/乘员
槽位、乘员训练/技能/专精、改装与武器购买/启用/预设、备用载具、解锁与装饰购买、经典道具
购买与激活/使用/过期、玩家名片与展示、`cln_get_price_ex` 价目表；matching 协议的登录、
游戏模式、`wtmm_static.calc_ranks`、`match.enqueue`/`leave_queue`/`check_reconnect`、
`wto_battle.fact`，以及加密推送 `mrpc.generic_notify`（`wto_battle.launch`）；IRC 聊天服务器
（多会话广播、私聊、频道、话题、WHO/WHOIS 等）；以及 `cln_wto_finish_battle` 战斗结算：
奖励（加成卡/高级账号/护身符/合同）、研发点投入与跨分支重定向、改装研发、乘员经验、载具
损伤与修理、费用补偿、奖章日志、结算表与战报写入档案，重复结算幂等。档案刷新还会补发支援
飞机改装/武器、裁剪 80 条日志、清理过期道具并按时间恢复修理。

尚未迁移的 char 动作（机库杂项、奖杯/库存、商城权益等）仍返回空 BLK；联队、交易所和网页
商店明确不在可玩闭环范围内（见 [docs/SUPPORT.md](docs/SUPPORT.md)）。服务端战斗逻辑按上游
实现，完整客户端联调依赖与当前游戏版本匹配的补丁集和已构建的 `wto_ws.dll`。

## 构建与测试

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p wtools
```

Windows 上如果没装 Visual Studio，可以用轻量的 MinGW/GNU 方案：

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
# 另需安装 MinGW-w64（例如 WinLibs）并加入 PATH
cargo +stable-x86_64-pc-windows-gnu test
```

CI 会在 Ubuntu / Windows / macOS 上跑格式检查、Clippy、测试和 release 构建；
打 `v*` tag 会自动生成三平台二进制并上传到 Release。

### 用真实游戏数据验证

仓库不含游戏文件。想在本机验证解析器，把游戏目录告诉测试：

```powershell
$env:WT_GAME_DIR = "C:\Program Files (x86)\Steam\steamapps\common\War Thunder"
# 可选：自己的补丁集（含 exe/ 或 gui/），用来验证补丁能否套用到当前游戏版本
$env:WT_PATCH_DIR = "D:\wto-patches"
cargo test --workspace
```

设了变量时，`crates/wtools/tests/real_data.rs` 会解包 `char.vromfs.bin`、用 `nm`
读 `config/network.blk`、把它重编码成自包含 BLK 再读回，并把整个包改包后逐字节比对；
`crates/wt-patcher/tests/real_data.rs` 还会重写真实的 `char` / `aces` 包并确认第二次
重写不再改动地址。再设 `WT_PATCH_DIR` 时，还会把 GUI 补丁套到真实的 `gui.vromfs.bin`
上，确认只有被补丁定位的脚本发生变化。没设变量就自动跳过，CI 不需要游戏。

## 目录结构

```text
crates/
  wt-blk/       BLK 格式（模型、二进制编解码、名表、文本输出、GUID）
  wt-vromfs/    .vromfs.bin 容器与镜像（zstd、XOR、MD5/SHA-1）
  wt-jsonc/     带注释 JSON
  wt-exepatch/  PE32+ 解析、特征码定位、补丁计划与写入
  wt-patcher/   地址重写、改包、游戏副本（硬链接）、native 站点解析
  wt-server/    本地服务器（HTTP/TLS、char、matching、IRC、战斗结算）
  wtools/       命令行入口（工具、打补丁、启动器、诊断）
native/
  wto-net/      wto_ws.dll 网络 Hook（上游 C 源码与构建脚本）
  third_party/  MinHook（BSD-2）
docs/ROADMAP.md
.github/workflows/  CI 与 Release
```

每个 crate 都对应上游一个 TypeScript 包，方便对照审查。

## 性能预期（说实话）

| 场景 | Rust 重写后 |
|---|---|
| 游戏本体启动 / 帧率 | ❌ 基本不变，瓶颈在闭源客户端、资源解包、着色器编译和 GPU |
| 本地服务器启动、常驻内存 | ✅ 明显更好（原生二进制毫秒级启动，无 Node/Electron 开销） |
| 解包、打补丁、解析 BLK | ✅ 更快，且可并行 / mmap |
| 启动器体积与内存 | ✅ Tauri 方案比 Electron 小一个数量级 |
| 大量 AI / 对局结算 | ✅ Node 单线程事件循环的 CPU 瓶颈会消失 |

如果目标是"游戏启动更快"，先查登录超时、磁盘和着色器缓存，比换语言有效。

## 硬件说明

- **写代码 / 编译**：8 GB 内存够用，4 核以上更舒服。
- **跑重写后的服务器 + 启动器**：几十 MB 到几百 MB。
- **真正跑离线对战**：战雷客户端官方推荐 16 GB 内存；磁盘需要原版游戏（约 95 GB）。
  离线副本默认用硬链接，几乎不额外占空间；只有被重写的包和 exe 会单独占用（约 150 MB）。
- **本项目的工具本身**：不复制游戏，只读写指定文件。

## 许可与法律

- 本项目是 WT-Offline 的衍生作品，按 **AGPL-3.0-or-later** 发布，见 [`LICENSE`](LICENSE)
  与 [`NOTICE.md`](NOTICE.md)。
- 仓库**不包含**任何游戏文件、资源、exe 或抓包数据。
- 仅用于离线单机研究。不要连接 Gaijin 官方服务器，不要绕过或干扰反作弊。
- 你需要拥有正版《战争雷霆》才能处理它的文件。

## 参与

见 [`CONTRIBUTING.md`](CONTRIBUTING.md)。欢迎按 [`docs/ROADMAP.md`](docs/ROADMAP.md)
认领模块；每个解析器/写入器都需要 round-trip 测试。
