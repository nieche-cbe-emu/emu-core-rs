# emu-core-rs

CoolBar `.cbe` 模块的模拟核心（Rust）。尼彩等国产功能机上的 CoolBar 游戏是
ARMv5TE 机器码 + 私有容器格式，原机与配套服务器均已停止运行；本仓库在宿主上
用 Unicorn 执行模块代码、以陷阱表实现宿主 API，使这些模块可在现代系统上运行。

macOS、Windows、Android 三个外壳跑的都是这一份代码。

## 特性

- 容器与资源解码：两种头（`magic` 4 / 8）、多包容器、图片（原始 RGB565 / GIF 变体 / PNG）、9 位距离 LZ77 脚本流
- 两代模块入口 ABI：新 SDK 的 screen 模型与老 SDK 的数字系统调用
- 大端（BE-32）模块；模块自声明屏幕尺寸时自动认领
- 约 570 个宿主 API，按固件符号名注册
- 输入整形集中在核心：按键边沿、短按锁存、触摸排队、长按自动重复、软键两段式
- 三种对外形态：C ABI 动态库、无界面 `engine` 进程、Python ctypes 绑定

## 环境要求

- Rust 1.85 及以上（edition 2021）
- CMake 与 Ninja（`unicorn-engine` 构建依赖）
- 仓库所在路径不能含空格：`vendor/unicorn-engine-sys` 的 qemu `configure` 会拒绝

```bash
cargo build --release
```

产物位于 `target/release/`：

| 产物 | 说明 |
|---|---|
| `libnieche.dylib` / `nieche.dll` / `libnieche.so` | C ABI 动态库，接口见 `emuffi/nieche.h` |
| `engine` | 无界面引擎进程，stdin 收命令、stdout 吐二进制帧 |
| `framecmp` | 跑若干帧，输出逐帧的画面与调用序列指纹，回归用 |
| `ffitest` | 只经由 C ABI 跑一遍，输出逐帧画面指纹 |

## 快速开始

### engine 进程

```bash
# 以 30fps 运行，stdout 输出二进制帧分组
./target/release/engine game.cbe --fps 30
```

stdout 分组（小端）：

| 标签 | 载荷 |
|---|---|
| `FRM0` | `u32` 帧号 + `u16` 宽 + `u16` 高 + `u32` 长度 + RGB565 帧缓冲 |
| `LOG0` | `u32` 长度 + UTF-8 文本 |
| `AUD0` | `u32` 长度 + UTF-8 JSON |
| `INP0` | `u32` 长度 + UTF-8 JSON，模块要输入文字，答复前停着 |
| `CHT0` | `u32` 长度 + UTF-8 JSON，修改器命令的结果，一条命令一个 |
| `EXT0` | `u32` 长度 + `module` |

`AUD0` 的 `op` 取 `play` / `pause` / `resume` / `stop`；`play` 另带 `path`、`ext`、`loop`、`name`。

stdin 每行一个 JSON：`{"keys": 掩码}`、`{"touch": [x, y, "down|move|up"]}`、
`{"soft": "left|right"}`、`{"fps": 30}`、`{"input": "文字"}`（`null` 为取消）、
`{"pause": true}`（暂停时照常处理修改器命令）、`{"cheat": "命令"}`（见「修改器」）、`{"quit": true}`。

按键掩码的位：

| 位 | 键 |
|---|---|
| 0–9 | 数字 0–9 |
| 10、11 | `#`、`*` |
| 12、13 | 左软键、右软键 |
| 14 | 确定 |
| 15、16、17、18 | 左、右、上、下 |
| 19、20 | 音量加、音量减 |
| 31 | 呼叫 |

### 修改器

`engine` 的 `{"cheat": "命令"}`、C ABI 的 `nieche_cheat_cmd`、Python 的 `cheat("命令")` 用同一套命令：

| 命令 | 作用 |
|---|---|
| `list` | 只取当前状态 |
| `search <宽度> <值>` | 第一次全量搜索，之后在候选里筛选；宽度取 1、2、4 字节 |
| `reset` | 丢掉候选 |
| `write <地址> <宽度> <值>` | 改写一次 |
| `lock <地址> <宽度> <值>`、`unlock <地址>` | 锁定（每帧写回）、解锁 |
| `set <项> <数…>` | 改一项按游戏定制的选项，可用的项见返回的 `mods` |

每条命令返回一个 JSON 对象：

| 字段 | 内容 |
|---|---|
| `width` | 上次搜索的宽度，没搜过为 0 |
| `count` | 候选数，没搜过为 -1 |
| `info` | 提示文字 |
| `hits` | `[[地址, 当前值], …]`，超过 200 个时为空 |
| `locks` | `[[地址, 宽度, 值], …]` |
| `mods` | 当前游戏的定制选项，没有时为空 |

### Python 绑定

```python
import nieche                    # python/nieche.py

s = nieche.NiecheSession("game.cbe").boot()
s.set_keys(1 << 14)              # 按住确定键
px = s.step()                    # 返回小端 RGB565 帧缓冲
w, h = s.size
s.stop()                         # 必须调用：模块在 AppStop 里落存档
```

### C ABI

```c
#include "nieche.h"

NiecheSession *s = nieche_open("game.cbe");
nieche_boot(s);
size_t n = nieche_step(s, buf, sizeof buf);   /* 小端 RGB565 */
nieche_close(s);
```

## 命令行参数

`engine <module.cbe> [选项]`

| 参数 | 类型 | 默认值 | 说明 |
|---|---|---|---|
| `--fps` | 整数 | `30` | 目标帧率，取值夹到 1–240 |
| `--vclock` | 开关 | 关 | 长按连发改用「帧号 / fps」计时，日期和随机数种子固定，供逐帧比对使用 |

## 环境变量

| 变量 | 默认值 | 说明 |
|---|---|---|
| `NIECHE_HOME` | `~/.nieche-emu` | 数据根：存档、模块虚拟文件系统、落盘的音频 |
| `NIECHE_LIB` | 自动查找 | `nieche.py` 加载的动态库路径 |
| `NIECHE_FSBASE` | `assets/fatfs` | 虚拟文件系统的只读底层 |

## 帧率与游戏速度

模块的动画与计时按帧推进，每帧虚拟时钟前进 `frame_ms`（默认 40ms，
`VmSetFPS` 可改）。外壳的实际帧率直接决定游戏快慢。原机运行这些模块约
10–15 fps，本核心通常远高于此，外壳需要限制帧率。

## 测试

```bash
cargo test --release
```

`framecmp <module.cbe> [帧数]` 对同一个模块每次输出相同，改动前后各跑一遍即可比出画面或调用序列的变化。

## 说明

本仓库只包含代码。游戏数据、手机固件与真机文件系统不在此处，也不提供。

## 许可证

GPL-2.0，见 LICENSE。核心链接 unicorn（GPL-2.0），由它编出来的二进制只能按同样的条款分发。
`vendor/unicorn-engine-sys` 是 unicorn 2.1.5 的源码副本，改动只有一处：TLB 填充时只在页上确有已翻译代码才标记为未写脏页（`qemu/accel/tcg/cputlb.c`、`translate-all.c`）。
第三方组件逐项见 THIRD-PARTY.md。
