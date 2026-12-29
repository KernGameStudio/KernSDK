# Kern 调试与同步线协议

本文档描述 Kern 调试内核与文件同步收件箱的公开二进制线协议，供 `tools/debug/`、AstroBox 调试助手及第三方工具对接使用。所有多字节整数均为**小端序（Little-Endian）**，单条通道消息最长 **480 字节**。

---

## 1. 调试协议（`KDB1`）

仅在手环安装 **Kern 调试内核**（`KERN_DEBUG=1`）时生效；标准内核不响应调试指令。

### 请求与应答帧格式

- **请求**：`u32 magic ('KDB1' = 0x3142444b)`, `u32 sequence`, `u32 op`, `u32 args...`
- **应答**：`u32 magic ('KDB1')`, `u32 sequence`, `u32 op`, `i32 result`（`>= 0` 成功，负值为 errno）, `body...`
- **序号分配约定**：手机调试助手自身发起的轮询请求使用 `>= 0xC0000000` 的序号，电脑端 CLI 使用较小随机序号，互不冲突。

### 操作码列表

| `op` | 名称 | 请求参数 | 应答 `body` |
| --- | --- | --- | --- |
| `1` | `INFO` | 无 | `heap_bytes`, `gpu_on`, `program_count`；随后每个程序：`id`, `node_count`, `isolated_node` |
| `2` | `VIEWS` | 无 | `result = 视图数`；每个视图：`program`, `id`, `w`, `h`, `frames`, `last_ms`, `total_ms`, `max_ms`, 8 档帧耗时直方图（`<=1, 2, 4, 8, 12, 16, 32, >32 ms`） |
| `3` | `NODES` | `program`, `start` | `result = 下一页起始索引或 0`；每个节点：`id`, `parent`, `view`, `x \| (y << 16)`, `w \| (h << 16)`, `flags`（bit 0 = 隐藏）, `name_len`, `name`（4 字节对齐填充） |
| `4` | `HIDE` | `program`, `node`, `on` | 无 |
| `5` | `ISOLATE` | `program`, `node`（`0` 取消孤立） | 无 |
| `6` | `SET` | `program`, `node`, `key`, `value` | `result` 为程序回调返回值 |
| `7` | `GPU` | `on`（`0/1`） | `direct_frames`, `gpu_faults`, `last_driver_error` |
| `8` | `RESET` | 无 | 清空 `VIEWS` 统计计数 |
| `9` | `AUDIO` | 无 | `state`, `samples_sent`, `packets`, `underruns`, `retries`, `longest_gap_ms`, 协处理器游戏通道（3 项）, 协处理器音频通道（5 项） |
| `10` | `GPU_TEST` | `start` | `result = 已完成测试数`；随后每项耗时（纳秒），共 16 项基准 |
| `11` | `PROGRAMS` | 无 | `result = 程序数`；每个程序：`id`, `aot_size`, `aot_crc`, `patched (0/1)`, `ref_len`, `"<package>/<path>"`（4 字节对齐） |
| `12` | `PACKAGED` | `ref_len`, `ref` | 包内原始 AOT 的 `size`, `crc` |
| `13` | `RELOAD` | `program` | 向页面派发 `"reload"` 消息 |
| `14` | `INVOKE` | `program`, `name_len`, `data_len`, `name`（4 字节对齐）, `data` | `result = 回调返回值`；`reply_len`, `reply` |
| `15` | `LOG` | `text_len`, `text` | 页面写入一条调试日志 |

### 主动事件推送（`op = 0x100`）

`u32 'KDB1'`, `u32 serial`, `u32 0x100`, `u32 time_ms`, `u32 program`（`0` 为内核自身）, `u32 kind`, `u32 lost_lines`, `u32 text_len`, `text`

- `kind`：`0 = Text`, `1 = Loaded`, `2 = Closed`, `3 = Failed`
- 蓝牙音频 `state` 状态码：`0 / 7 = 空闲`, `3 = 缓冲`, `4 = 播放`, `5 = 暂停`, `6 = 收尾`

---

## 2. 热重载补丁格式（`KDP1`）

`kern dev` 计算本地新 `.aot` 与手环已安装 `.aot` 的二进制差分，通过下方同步协议写入：

```text
internal://files/sync/<AOT 文件名>.kdp
```

二进制结构（小端序）：
- 头部（20 字节）：`u32 'KDP1' (0x3150444b)`, `u32 base_size`, `u32 base_crc`, `u32 new_size`, `u32 new_crc`
- 数据流（循环直至还原完整 `new_size`）：
  1. `varint n`，紧跟 `n` 字节字面新增数据；
  2. `varint m`；若 `m > 0`，紧跟一个 `zigzag varint delta`，表示从上一次拷贝结尾偏移 `delta` 处，从原始安装包 AOT 拷贝 `m` 字节。

校验值均为 IEEE CRC32。当安装包重装导致 `base_size / base_crc` 不匹配或补丁损坏时，引擎自动忽略补丁并回退运行包内原 AOT。

---

## 3. 文件同步收件箱（Inbox `0x4b`）

包含 `common/sync.txt` 的快应用支持在未打开状态下从手机插件接收文件，文件仅允许落盘到应用自身的 `internal://files/sync/` 根目录。

- **请求帧**：`u8 magic (0x4b)`, `u8 version (1)`, `u8 op`, `u8 flags`, `u32 seq`, `body`
- **应答帧**：`u8 0x4b`, `u8 1`, `u8 (op | 0x80)`, `u8 flags`, `u32 seq`, `u16 status`, `body`

| `op` | 名称 | 请求 `body` | 应答 `body`（紧跟 `u16 status`） |
| --- | --- | --- | --- |
| `1` | `HELLO` | 无 | `u16 max_write`, `u16 max_inflight`, `u32 total_kb`, `u32 free_kb`, `u32 reserved_kb` |
| `2` | `OPEN` | `package`（UTF-8） | 无（锁定后续操作目标包名） |
| `3` | `BEGIN` | `u32 size`, `u32 crc`, `name` | `u32 offset`（同名同校验支持断点续传） |
| `4` | `WRITE` | `u32 offset`, `bytes` | `u32 offset`（`flags & 1` 时仅失败才应答） |
| `5` | `END` | 无 | 无（校验 IEEE CRC32 后原子落盘） |
| `6` | `READ` | `u32 offset`, `name` | `u32 size`, `bytes` |
| `7` | `REMOVE` | `name` | 无（文件不存在不报错） |
| `8` | `DONE` | 无 | 无（若应用正在运行，向页面发送 `"sync"` 消息） |

状态码 `status`：`0 OK`, `1 BAD`, `2 NO_APP`, `3 OFFSET`, `4 CRC`, `5 FULL`, `6 MISSING`, `7 IO`, `8 BUSY`。
