# 双指触控使用指南

双指触控需要两步。先让引擎直接接收触摸，再为需要双指的视图开启第二个触点。下面的示例用金色圆点跟踪第一指，用蓝色圆点跟踪第二指。先抬起第一指，蓝点仍会跟着第二指移动。

## 开启双指

1. 在 `app.json` 中省略 `touch` 或设为 `false`。默认模板已经符合要求。使用 `pages` 时，检查对应页面的配置。自定义 `.ux` 页面在调用 `game.view(...)` 时也要省略 `touch` 或设为 `false`。设为 `true` 会改由页面转发触摸，真机只能收到单指事件。
2. 在每个需要双指的视图打开时调用下表中的接口。默认只接收一指，传入 `1` 可切回单指。

| 语言 | 开启双指 | 调用失败 |
| --- | --- | --- |
| Rust | `view.set_fingers(2)?;` | `Err`，示例用 `?` 将错误传给 `open` 的调用方 |
| C | `kern_view_set(view, KERN_VIEW_FINGERS, 2)` | 返回负数 |

**真机上，调用成功时返回面板曾同时检测到的最大触点数。** 刚打开时返回 `0` 或 `1` 很正常，仍应继续接收事件。要判断此刻是否有两指按下，检查两个触点的状态。

## 按编号跟踪触点

先在视图内按住第一指（`0`），再在同一视图内按下第二指（`1`）。两指各自有一组按下、移动、抬起或取消事件。第一指先抬起时，第二指仍用编号 `1`，不要把它移到编号 `0`。

| 操作 | Rust | C |
| --- | --- | --- |
| 读取触点编号和视图内的像素坐标 | `Event::Touch(t)` 的 `t.finger`、`t.x`、`t.y` | 触摸事件的 `e.c`、`e.a`、`e.b` |
| 记录或更新该指的位置 | `Phase::Down`、`Phase::Move` | `KERN_EV_DOWN`、`KERN_EV_MOVE` |
| 只清除该指的状态 | `Phase::Up`、`Phase::Cancel` | `KERN_EV_UP`、`KERN_EV_CANCEL` |
| 队列溢出，清空触点并结束当前手势 | `Event::Lost(_)` | `KERN_EV_LOST` |

每帧先读完队列，再用最新坐标绘制。下面的示例只打开一个视图。一个程序管理多个视图时，事件队列由程序共享，应按 `t.view` 或 `e.view` 分发触摸事件，为每个视图分别保存两个触点。

## 用两个圆点显示触点

按 [README](../README.md#环境准备) 准备环境，在 SDK 根目录运行 `pnpm install --ignore-scripts`。以下两种实现任选一种。

### Rust

运行 `node tools/cli.mjs new touchdemo`，替换 `touchdemo/main.rs`。

```rust
#![no_std]
use kern::{
    graphics::{Frame, Rect},
    input::{self, Event, Phase},
    Result, Single, View,
};

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    kern::debug::panic(info)
}

type Points = [Option<(i32, i32)>; 2];
static POINTS: Single<Points> = Single::new([None; 2]);

fn clear() {
    let _ = POINTS.with(|points| {
        *points = [None; 2];
        Ok(())
    });
}

fn open(view: View, _: i32, _: i32) -> Result<()> {
    view.set_fingers(2)?;
    view.wait_event()?;
    clear();
    frame(view, 0)
}

fn frame(view: View, _: i32) -> Result<()> {
    POINTS.with(|points| {
        input::drain(|event| match event {
            Event::Touch(t) if (0..=1).contains(&t.finger) => {
                points[t.finger as usize] = match t.phase {
                    Phase::Down | Phase::Move => Some((t.x, t.y)),
                    Phase::Up | Phase::Cancel => None,
                };
            }
            Event::Lost(_) => *points = [None; 2],
            _ => {}
        })?;

        let mut words = [0; 128];
        let mut f = Frame::new(&mut words, 0x182030);
        for (point, color) in points.iter().zip([0xffc857, 0x54baff]) {
            if let Some((x, y)) = *point {
                let rect = Rect::new((x - 20) as i16, (y - 20) as i16, 40, 40);
                f.round(rect, color, 20)?;
            }
        }
        f.submit(view)
    })
}

kern::exports! {
    open: open,
    close: |_| clear(),
    pause: |_, paused| if paused { clear() },
    frame: frame,
}
```

### C

运行 `node tools/cli.mjs new touchdemo --c`，替换 `touchdemo/main.c`。先判断事件类型再使用 `e.c`，因为加速度事件也使用这个字段保存 Z 轴分量。

```c
#include "kern_draw.h"

typedef struct { int down, x, y; } Point;
static Point points[2];

static void clear_points(void) {
    points[0].down = points[1].down = 0;
}

static int draw(int view) {
    uint32_t words[128];
    KernList f;
    kern_list_begin(&f, words, sizeof(words));
    kern_list_background(&f, 0x182030);
    for (int i = 0; i < 2; ++i) {
        Point p = points[i];
        if (!p.down) continue;
        KernBox box = {(int16_t)(p.x - 20), (int16_t)(p.y - 20), 40, 40};
        kern_list_round(&f, 0, box, 20, i == 0 ? 0xffc857 : 0x54baff);
    }
    return kern_list_submit(&f, view);
}

KERN_EXPORT2("kern_abi") int kern_abi(void) { return KERN_ABI2; }

KERN_EXPORT2("kern_open") int kern_open(int view, int w, int h) {
    (void)w; (void)h;
    int rc = kern_view_set(view, KERN_VIEW_FINGERS, 2);
    if (rc < 0) return rc;
    rc = kern_view_set(view, KERN_VIEW_INTERVAL, 0);
    if (rc < 0) return rc;
    clear_points();
    return draw(view);
}

KERN_EXPORT2("kern_frame") void kern_frame(int view, int dt_ms) {
    (void)dt_ms;
    KernEvent e;
    while (kern_events(&e, 1) > 0) {
        if (e.type == KERN_EV_LOST) {
            clear_points();
            continue;
        }
        if (e.type < KERN_EV_DOWN || e.type > KERN_EV_CANCEL) continue;
        if (e.c < 0 || e.c > 1) continue;
        if (e.type == KERN_EV_DOWN || e.type == KERN_EV_MOVE)
            points[e.c] = (Point){1, e.a, e.b};
        else
            points[e.c].down = 0;
    }
    draw(view);
}

KERN_EXPORT2("kern_pause") void kern_pause(int view, int paused) {
    (void)view;
    if (paused) clear_points();
}

KERN_EXPORT2("kern_close") void kern_close(int view) {
    (void)view;
    clear_points();
}
```

## 在电脑上回放

把以下内容保存为 `touchdemo/steps.json`。预览默认每步 20 毫秒，脚本从第 60 帧开始按下，避开启动动画。省略 `finger` 时预览器默认使用 `0`。

```json
[
  {"frame": 60, "type": "down",   "finger": 0, "x": 60,  "y": 160},
  {"frame": 65, "type": "down",   "finger": 1, "x": 150, "y": 300},
  {"frame": 65, "type": "shot",   "name": "both"},
  {"frame": 70, "type": "up",     "finger": 0, "x": 60,  "y": 160},
  {"frame": 75, "type": "move",   "finger": 1, "x": 120, "y": 240},
  {"frame": 75, "type": "shot",   "name": "second"},
  {"frame": 80, "type": "cancel", "finger": 1}
]
```

在 SDK 根目录运行以下命令。

```sh
node tools/cli.mjs preview touchdemo/app.json --script touchdemo/steps.json
```

在 `touchdemo/build/preview/` 中查看两种分辨率的截图。文件名以 `212x520-` 或 `336x480-` 开头。

| 截图后缀 | 预期画面 |
| --- | --- |
| `both.png` | 金点在 (60, 160)，蓝点在 (150, 300) |
| `second.png` | 金点消失，蓝点移到 (120, 240) |
| `final.png` | 第二指取消后只剩背景 |

## 真机上只有一个触点怎么办

桌面预览直接注入事件，设置双指时返回请求值 `2`。预览能验证程序如何处理事件，页面配置和触控面板仍需在真机上确认。

1. 如果目标页面设置了 `"touch": true`，将它改为 `false`。确认已对正确的视图开启双指。
2. 等开场结束，在同一视图内分开按住两指。先抬起第一指，再移动第二指，观察蓝点是否继续跟随。
3. 打开「Kern 测试 → 传感器」，双指按住时查看间距，松开后查看面板上报的最多触点数。反馈问题时可附上 `view.touch_controller()` 或 `kern_view_set(view, KERN_VIEW_FACT, 0)` 返回的控制器地址。

## 用触点实现手势

- **双指缩放。** 两个触点首次同时有效时，记下起始距离和当前缩放比例。如果两点重合，等它们分开后再记录。用「起始比例 × 当前距离 ÷ 起始距离」计算新比例。任一指抬起或取消时结束缩放，下次双指按下时重新记录。距离计算见[传感器示例](../examples/demo/src/sensors.rs)。
- **同时拖动两个物体。** 按下时为该编号记录命中的物体，移动时只更新它，抬起或取消时解除绑定。两指交叉时仍按编号跟踪。见[物理示例](../examples/demo/src/physics.rs)。

接口定义见 [Rust 视图设置](../sdk/rust/src/view.rs)、[Rust 输入事件](../sdk/rust/src/input.rs) 和 [C ABI](../sdk/include/kern_abi2.h)。
