# 数据格式说明

这里是 `wt-blk` 与 `wt-vromfs` 实现的格式摘要，方便审查移植是否正确，也方便其他语言
的实现者对照。所有多字节整数都是小端。

## BLK（Dagor DataBlock）

BLK 有两种形态：文本和二进制。本项目只读二进制、写二进制，文本只用于输出给人看。

### 头部

第一个字节是格式标签：

| 值 | 含义 |
|---|---|
| 1 | 自包含，后接未压缩的 dump |
| 2 | 3 字节压缩长度 + zstd(自包含文档，含标签) |
| 3 | 名字来自数据包的共享名表，后接未压缩 dump |
| 4 | 同 3，dump 用 zstd 压缩到文件末尾 |
| 5 | 同 4，但使用数据包的 zstd 字典 |
| 6 | 自包含，块记录带显式参数偏移（deduplicated） |
| 其他 | 文本 BLK，本项目不支持 |

### dump 布局

```text
name table
varUint blockCount
varUint paramCount
varUint complexSize
complex data
param records      paramCount * 8 字节
block records      blockCount 条，广度优先，第 0 条是根
```

名字表：

```text
varUint count
varUint 名字区字节数        (count > 0 时)
每个名字 UTF-8 + NUL
```

名字索引先数共享名表，再数本文档自己的名字。非法 UTF-8 按原始字节保留。

参数记录 8 字节：

```text
u32 header = (typeId << 24) | (nameIndex & 0xFFFFFF)
u32 value
```

类型 id：

| id | 类型 | 大小 | 存储 |
|---|---|---|---|
| 1 | string | - | 复杂区偏移，或高位置 1 的名表索引 |
| 2 | int | 4 | 内联 |
| 3 | real (f32) | 4 | 内联 |
| 4 | point2 (2×f32) | 8 | 复杂区 |
| 5 | point3 (3×f32) | 12 | 复杂区 |
| 6 | point4 (4×f32) | 16 | 复杂区 |
| 7 | ipoint2 | 8 | 复杂区 |
| 8 | ipoint3 | 12 | 复杂区 |
| 9 | bool | 1 | 内联 |
| 10 | color (0xAARRGGBB) | 4 | 内联 |
| 11 | matrix (12×f32) | 48 | 复杂区 |
| 12 | int64 | 8 | 复杂区 |
| 13 | ipoint4 | 16 | 复杂区 |

块记录：

```text
varUint nameIndex + 1      0 表示根
varUint 参数数
varUint 子块数
varUint 第一个子块        子块数 != 0 时
varUint 第一个参数        仅 deduplicated 且参数数 != 0 时
```

编码时：字符串先进复杂区，对齐到 4 字节后放其他大值；块按广度优先写。

## vromfs（`.vromfs.bin`）

### 容器

```text
0x00  16 字节头:
      magic      "VRFs" 或 "VRFx"
      platform   4 字节，例如 "win6"
      u32        解压后大小
      u32        packed = (packType << 26) | packedSize
0x10  仅 VRFx: 8 字节扩展头: u16 size(=8), u16 flags, 4 字节 version
       payload   zstd(经 XOR 混淆) 或原样
       16 字节   MD5(解压后的镜像)，packType=0x10 时没有
       0 或 256 字节签名
```

packType：`0x10` = zstd 无校验，`0x20` = 不压缩，`0x30` = zstd。

payload 的 XOR 混淆：前 16 字节与固定 4 个 32 位字的拼接异或；长度 ≥ 32 时，最后
一个 4 字节边界往前 16 字节再与逆序的同一组字异或。操作自逆。

### 镜像

所有块按 16 字节对齐。

```text
0x00  u32 名字偏移表位置
0x04  u32 文件数
0x10  u32 数据表位置
0x14  u32 文件数（必须与 0x04 相同）
0x20  仅名字偏移 == 0x30 时: u64 end, u64 digestsBegin
      名字偏移表   count × u64，指向 NUL 结尾的路径
      名字
      数据表       count × 16 字节: u32 dataOffset, u32 size, 8 字节填充
      SHA-1 摘要    count × 20 字节（digestsBegin != 0 时）
      文件数据
```

- 路径按 UTF-8 字节序排序；共享名表 `nm` 在文件里存成 `\xff?nm`，排最后。
- `nm` 文件本身是共享名表：8 字节哈希 + 32 字节字典 id（全 0 表示没有字典）+ zstd 名表。
- 超出范围的偏移必须拒绝，不能 panic，也不能写到输出目录之外。

## PE32+（`aces.exe`）

补丁器只读需要的部分，全部做边界检查：

- DOS 头 `MZ`，`0x3c` 处的 PE 头偏移，`PE\0\0` 签名；
- COFF 头里的节区数、可选头大小；可选头 magic 必须为 `0x20b`（PE32+）；
- 可选头 `+112` 为数据目录，索引 3 是异常目录（`RUNTIME_FUNCTION` 数组，
  每项 12 字节：begin RVA、end RVA、unwind 信息）。用它把地址映射到函数范围；
- 节区表每项 40 字节：名字、virtualSize、RVA、rawSize、rawOffset；
- RVA → 文件偏移：找到包含它的节区，`rawOffset + (rva - sectionRva)`，且必须落在
  `rawSize` 内；
- 版本资源的 `VS_FIXEDFILEINFO` 签名 `0xFEEF04BD`，读 `dwFileVersionMS/LS` 得到
  `major.minor.build.revision`。

补丁定义用空格分隔的十六进制字节和 `??` 通配符；`signature` 在节区里按最长固定段
定位，`string_ref` 用字符串地址反查 rip-relative `lea`，`within` 在已知函数范围内再
搜索。写之前先核对 `expect_original`，任何不确定都拒绝，而不是猜地址。

## GUI 脚本补丁集

`gui.vromfs.bin` 里是游戏界面的 `.nut` 脚本。补丁按目录组织，每个改动一个
`patches/gui/<域>/<名字>/`，里面是：

- `patch.jsonc`：`id`、`title`、`features` 和 `variants`；注释用 `wt-jsonc` 剥掉；
- 变体引用的片段文件（默认 `<名字>.nut`）：要查找的原始文本和替换文本。

变体对应一个游戏版本的脚本内容，`file` 是包内路径，`edits` 是一组
`find`/`replace` 片段名。片段文件正文加一个结尾换行，换行不算进片段；读入时统一成
`\n`。套用时不区分脚本里的 `\r\n` 与 `\n`，只替换命中的那一段，其他字节原样保留。

每个 `find` 必须在目标脚本里恰好出现一次；一个补丁的变体要么全部命中，要么整个补丁
不套用并记为 unavailable（不会套一半）。替换文本里的 `{{LOCAL_ENDPOINT}}` 换成
`127.0.0.1:<port>`。所有补丁处理完后一次性重写整个包；其他文件逐字节不变。

## 离线补丁改动的数据

| 文件（所在包） | 改动 |
|---|---|
| `config/network.blk`（char） | 每个环境的服务器地址改到本地 |
| `config/settings.blk`（aces） | `network` 块的 publicConfigsUrl(s) |
| `config/game_settings.blk`（char） | `features/<名字>/condition` 置空，所有玩家可见 |
| `config/shop.blk`（char） | 去掉 `showOnlyWhenResearch`、`showOnlyWhenAvailableForPurchase` |
| `dldata/downloadable_decals.blk`（char，新增） | 每个贴花一个块，`lod0`/`lod1` 指到内置贴图 |
| `dldata/downloadable_skins.blk`（char，新增） | 空文档 |
| `config/gui.blk`（aces） | `bundles/guid` 下写 `wto_pack_<载具>` 等礼包 GUID |
| `gui.vromfs.bin` 里的 `.nut` | 按 GUI 补丁集替换 |

占位贴花索引的 `hdr0`/`hdr1` 是 32 字节 Dagor `ddsx::Header` 的 base64：magic
`DDSx`、fourcc `DXT5`、宽高、mip 层数、DXT5 内存大小。客户端只有在贴图没有注册时才读它，
正常情况下 `lod0` 已经解析到客户端自带的 `star*` / `panther*`。

## 本地服务器数据（`wt-server`）

数据文件夹里：

| 路径 | 内容 |
|---|---|
| `accounts.json` | `formatVersion`、`nextUserId`、`accounts[]`；每个账号有 `login`、`userId`、`nick`、`passwordHash`、`created` |
| `saves/<userId>/save.json` | 存档格式版本和创建/更新时间 |
| `saves/<userId>/profile.blk` | 玩家档案，二进制 BLK；首次创建时基于游戏包的 `config/default_user.blk` |
| `saves/<userId>/cloud-settings/<blkType>.blk` | 云设置容器（`container{ version:i content{...} }`），类型为 `GBT_GENERAL_STORAGE`、`GBT_GENERAL_SETTINGS`、`GBT_GENERAL_MACHINE_SETTINGS` |
| `saves/<userId>/cloud-settings/meta.json` | 每个云设置块保存的版本号、内容 MD5 和更新时间 |
| `tls/server.crt`、`tls/server.key` | 首次启动生成的 ECDSA P-256 自签名证书（PEM），只给游戏看 |

`passwordHash` 是 `scrypt$<16 字节 salt 的 hex>$<32 字节 hash 的 hex>`，参数 N=2^14、r=8、p=1。
账号文件先写临时文件再替换，避免半写状态。

网络端口上按首字节/握手分流：`0x16` 是 TLS，解密后按 HTTP 处理；首字节 `1` 是 matching 二进制包；
`PASS`/`NICK`/`USER`/`CAP`/`PING`/`QUIT` 开头是 IRC；其余按 HTTP。HTTP 请求若第一个路径段是
Gaijin 域名或 IPv4，就把它当作原始主机名，其余路径才是服务路径
（`/char-lw-….warthunder.com/char` -> 主机 `char-lw-….warthunder.com`，路径 `/char`）。
CDN 主机（`dldata-*` 等）返回 404，客户端离线时不会下载在线资源。

char 服务的应答以 `i`（不压缩）开头，后面是二进制 BLK；未知动作返回空 BLK。
已实现的档案动作包括 `cln_get_initial_meta`、`cln_upd_entitlements_full`、
`cln_legacy_get_userdata`、`cln_update`、`cln_accept_eula`、`cln_set_starting_info`，以及
研发/购买/乘员动作：`cln_set_researchable`、`cln_reset_researchable`、`cln_convert_exp`、
`cln_move_exp_to_unit`、`cln_move_exp_to_module`、`cln_buy_aircraft`、`cln_buy_slot`、
`cln_bulk_train_aircraft`、`cln_train_aircraft`、`cln_upgrade_crew`、
`cln_purchase_skill_points`、`cln_specialize_crew`。
新档案从游戏自己的 `config/default_user.blk` 开始，再加入免费预备载具、开放的一级科技树、
新账号余额和首次教学进度；静态数据不会被打包进仓库。每次读取或修改档案时都会刷新派生状态：
`researchUnits`（每个国家/兵种的研发目标 `currUnit<Type>`、刚完成 `prevUnit<Type>`、沉淀的
`exp<Type>`）、`unitResearch/<vehicle>`（`unitStatus`、`exp`）、`eras/<Type>_<country>`、
`modifications/<vehicle>_<mod>`（`wpSpent`、`enabled`、`count`）、`weapons/<vehicle>_<weapon>`、
`modsResearch/<vehicle>_<mod>`（`modStatus`、`exp`），以及 `hangar/<vehicle>` 的
`investMode`、`tierNumber`、`excessExp`、`hp`/`time`/`lastGameMode`（损伤与免费修理计时）、
`spareAircraftsCount`。另有 `weapons/<vehicle>_<weapon>`、`weaponPresets/<vehicle>/<preset>`、
`items/<uid>`（含 `expiredTimeH`、`instCount`）、`itemActiveBoosters`/`itemActiveDiscounts`/
`itemActiveWagers`、`resourcesInfo/core/<key>`、`decals`/`attachables`、`unlocks`、
`pilotAppearance`/`title`、`wtoShowcase`。

`cln_get_price_ex` 返回以 `Common` 块为根的价目表：`aircrafts/<vehicle>`（`cost`、`costGold`、
`mods`、`weapons`、`spare`、`repair`、`specialization`）、`skins`/`decals`/`attachable`、
`skills`、`unlocks`、`items`。价格为 0 的字段省略。

云设置的四个动作（`cln_get_meta_blk`、`cln_get_general_blk`、`cln_set_general_blk`、
`cln_bulk_set_gblk`）直接使用裸二进制 BLK（没有 `i` 标记）。上传体可以是带标记的 BLK（`i`、
`Z`=zstd、`z`=zlib、gzip），也可以由 `compr` 头声明 `zstd`/`zlib`/`gzip`。批量上传是 PBBD
流：8 字节头为 `PBBD` 魔数（小端 `0x44424250`）、版本 `u16=1`、块数 `u16`；每块是
`长度 u32 + 标记 u8 + 数据`，标记与 char 压缩标记相同；`desc:store_gblk` 块的下一块是容器，
`desc:bigquery` / `desc:logout` 各占两块（无负载）。

### matching 协议与战斗队列

matching 包由自实现 LZ4 块编解码、9 字节包头（长度等字段）和 JSON 消息封装（请求、应答、
ping、通知）组成。`mlogin.login` 用 RSA 解开会话密钥、用 AES-GCM 校验 `auth_jwt_enc`，并按
`user_id` 绑定账号；之后的消息用该会话的 AES-128-CBC 信封加密（IV 和 PKCS7 填充）。

已实现的请求：

- `wtmm_static.fetch_clusters_list`（EU/NA/CIS/SA）、`wtmm_static.fetch_game_settings`、
  `wtmm_static.fetch_game_modes_digest`、`match.fetch_game_modes_info`、
  `wtmm_static.calc_ranks`、`mrooms.leave_room`、`match.check_reconnect`；
- `match.enqueue`：按队列参数（`game_mode_id` / `game_modes_list` / `mode`）解析模式，读取玩家
  国家的乘员槽位与偏好（`bannedMissions`/`dislikedMissions`），由 matchmaker 选择模式、任务、
  阵营配对、AI 载具池和额外槽位，创建待结算战斗会话并返回 `{}`；
- `match.leave_queue`：取消该用户的待发战斗会话；
- `wto_battle.fact`：记录 live 事件（`event`/`life`/`kill`/`strike`），返回本次新完成的
  `streaks`（隐藏项不返回），supports 飞机的 lives/events 不计奖。

入队应答发出后，服务端检查会话仍处于 pending，再向该用户已认证的 matching 连接异步推送加密的
`mrpc.generic_notify`：`{from:"wto_battle", func:"launch", mission, lobby, battle}`。`mission`
是任务设置的 typed 树 `{p:[[name,type,value]], b:[[name,node]]}`（类型 `t`/`i`/`r`/`b`），
`lobby` 含模式、双方国家与任务名，`battle` 含 `sessionId`、`selectedSlot`、`extraBattleSlots`、
`spawnScore` 和奖章横幅参数 `awards`。游戏模式的 19 个可用模式从玩家自己的 `mis.vromfs.bin`
读取，空模式被过滤；未知 matching 请求返回 `{}`。

### 聊天（IRC）与 dldata

IRC 服务器支持 `CAP`/`NICK`/`USER`/`PING`/`JOIN`/`PART`/`PRIVMSG`/`NOTICE`/`NAMES`/`LIST`/
`TOPIC`/`MODE`/`WHO`/`WHOIS`/`XTJOIN`/`XTMETA`/`QUIT`，多会话广播、私聊和讨论线程；测试覆盖
了握手、频道与私聊互发。dldata 主机统一返回 404。

### 战斗结算（`cln_wto_finish_battle`）

客户端报告本地战斗（事件、生命、击杀、核打击、使用备件等）。服务端按 session id 与账号查找
待结算会话（找不到返回 `BAD_PARAMS`；已结算时幂等返回当前档案），过滤支援飞机事件后结算回档案：

- 按事件/时间/任务/技能公式计算奖励，叠加已激活加成卡（降序叠乘，5 张以上有保底点）、高级账号与
  护身符/金载具加成，结算银狮/自由研发点/载具经验；
- 载具研发点投入与跨分支重定向、改装件研发、乘员专家→王牌研发点、乘员技能点；
- 合同（wager）阶段与奖励、加成卡/合同使用记录、奖章与 `EULT_NEW_STREAK` 日志；
- 载具损伤、免费修理/自动修理、弹药补给费用、高级账号费用补偿；
- 结算表 `wtoDebriefing` 与 `EULT_SESSION_RESULT` 战报日志，用户日志刷新时裁剪到 80 条；
- 档案刷新时还会为支援飞机补发改装/武器，并清理过期道具、按时间恢复修理。

## 网络 Hook（`wto_ws.dll` / `wto_ws.cfg`）

`patch-apply --patches <目录>` 在 `native/` 存在时把 `wto_ws.dll` 和 `wto_ws.cfg` 写到副本的
`win64/`，与打过 `online/network-hook-library` 补丁的 `aces.exe` 放在一起。DLL 加载时用 MinHook
挂钩系统 `ws2_32.dll`：非 `localhost`、非数字地址的主机名一律解析成标记地址 `127.0.0.2`，
`connect`/`WSAConnect`/`ConnectEx`/`sendto`/`WSASendTo` 把标记地址和环回以外的地址改到
`127.0.0.1:<port>`；IPv6 外连或没有端口时返回 `WSAENETUNREACH`。所有决定写进同目录的
`wto_ws.log`，游戏启动时不会真的访问 Gaijin。挂钩装不上时 `DllMain` 返回失败，游戏不会启动。

`wto_ws.cfg` 是 `key=value` 文本：

```text
port=47115
exe.time_date_stamp=0x...
exe.size_of_image=0x...
native.<site>=0x...
native.<site>.<capture>=0x...
```

`exe.*` 来自**原版** `aces.exe` 的 PE 头（`FileHeader.TimeDateStamp` 和
`OptionalHeader.SizeOfImage`）；DLL 把它与当前进程比较，不一致就不启用 LocalMP 战斗模块
（但地址解析与重定向仍有效）。`native.*` 由 `wt-patcher::native` 按
`patches/native/<模块>.jsonc` 中的 `locate` 站点（与 exe 补丁同一套 `signature` /
`string_ref` / `within` 定位和捕获）在原版 `aces.exe` 上解析出来，供 `local_mp_*` 模块查找
游戏函数、全局变量和结构偏移。某个模块的任一站点找不到，该模块及其依赖模块记为不可用，
只写入可用模块的值。仓库不包含任何 `patches/native` 定义；数值不进仓库、不硬编码，换游戏
版本只需换补丁集。最小启动器命令 `wtools launch` 在启动游戏前启动本地服务器，`wtools diagnose`
检查副本文件、hook 配置与版本、端口和账号。

## 安全边界

- 解析器对长度、偏移、计数都做检查；失败返回错误，不 panic。
- `wtools vromfs-extract` 拒绝绝对路径、`..` 和反斜杠。
- 不执行任何文件内容，不联网。
