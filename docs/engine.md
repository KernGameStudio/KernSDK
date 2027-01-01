# 写 Kern 应用

一个应用由两半组成：快应用页面负责导航、存储、网络和普通控件，Kern 程序负责画面。页面装载程序，把页面上的元素交给它当视图，两边互发消息。

## 三种页面

`app.json` 的 `mode` 选择模板，也可以用 `page` 指定自己的 `.ux`，或用 `pages` 放多个页面（见 [Kern 测试](../examples/demo/app.json)）。

| mode | 用途 |
| --- | --- |
| `replace`（默认） | 打开即进入，程序结束就退出应用 |
| `embed` | 先显示菜单，点开始进入，程序结束回到菜单 |
| `route` | 首页是普通快应用，视图放在第二个路由 |

自己写页面时，一个程序可以有多个视图，也可以同时装载多个程序。参考 [双视图](../examples/demo/pages/duo.ux)。

```json
{
  "id": "com.example.mygame", "title": "My Game", "version": "0.1.0", "versionCode": 1,
  "source": "main.rs", "touch": true, "output": "dist/mygame.rpk"
}
```

程序默认最多用 64 KB 内存，其中 8 KB 是栈。不够时写 `"memory": 256, "stack": 16`，单位 KB，`memory` 是 64 的倍数。引擎不设上限，但手环的堆是所有应用共用的，要多少写多少。

`touch` 默认 `false`，触摸由引擎直接接收，延迟低。上例的 `"touch": true` 改由页面转发，只能收到单指事件。要用双指，删掉这个字段或设为 `false`，然后在视图打开时调用 `view.set_fingers(2)?`（C 用 `kern_view_set(view, KERN_VIEW_FINGERS, 2)`）。完整示例和预览脚本见[双指触控使用指南](two-finger-touch.md)。

没有写 `icon` 时用 Kern 的标志。模板的颜色可以换成应用自己的：

```json
"colors": {"background": "#071531", "text": "#fff6eb", "accent": "#ffd561"}
```

### 布局

- 根元素不写宽高就会铺满屏幕，再用弹性布局和间距往里排。不要用百分比，VelaOS 会算错。
- 媒体查询只用 `(shape: pill-shaped)`。宽度和高度的查询在 VelaOS 上不可靠。
- 两种屏幕的像素密度相近，字号不用随屏幕缩放。正文 22px，按钮和数值 26px，标题 32px，大段说明最小 18px。
- 程序里用 `kern::Screen`：`row(y,h,margin)` 返回不会被圆角切到的一行，字号常量在 `kern::screen`。

### 右滑返回

右滑默认离开页面。需要整块屏幕的时候，程序调用 `bridge::allow_back(false)` 拦住，回到菜单再放开。拦住期间的右滑会以 `invoke("back")` 送给程序，可以用来返回自己的上一层，也可以不理会。C 里对应 `kern_emit("back",4,&allowed,1)`。

## 页面接口

```js
import {connect, connectionMessage, loadMessage, text} from '../../common/kern.js'

const runtime = connect(name => $app_require$(name))   // status 不是 READY 时用 connectionMessage(runtime)
const game = runtime.load('com.example.mygame', 'common/game.aot')
game.on('score', data => { this.score = text(data) })
const reply = game.invoke('setup', {level: 2})          // 返回 ArrayBuffer 或数字，失败抛 KernError
const view = game.view(this.$element('stage'), {
  background: '#2b2b2b',                                // 元素自己的背景色
  color: css => { this.stageColor = css },              // 绑定到元素的 background-color
  state: s => {}                                        // 1 已显示，0 结束，< 0 失败
})
view.hide(); view.show(); view.close(); game.close()
```

`color` 是引擎定位元素的方式：元素变成一个和 `background` 几乎一样的颜色，引擎据此找到它。`background` 要写对，否则会看到闪色。

页面的 `onDestroy` 里关闭程序，`app.ux` 的 `onDestroy` 里调用 `shutdown()`。模板都已做好。

## 程序接口

每个新视图挂载后，引擎先在页面底色上放 Kern 标志的开场（上方小字 Powered by），共 0.9 秒，然后调用 `kern_open`。底色取自 `view()` 的 `background`，把它设成游戏第一帧的颜色，接过去就没有闪动。标志是矢量轮廓，浅色页面自动用深色。启动期间的触摸不会传给应用。隐藏视图会暂停计时，恢复同一视图不会重播；同一应用一分钟内再次打开不再播放，小于 160 像素的视图没有开场。

| 导出 | 调用时机 |
| --- | --- |
| `kern_open(view,w,h)` | 启动标志播放完毕，返回负数则拒绝 |
| `kern_frame(view,dt_ms)` | 到了间隔时间，或有新事件 |
| `kern_pause(view,paused)` | 隐藏、息屏、恢复 |
| `kern_close(view)` | 视图结束 |
| `kern_invoke`、`kern_alloc` | 页面调用 `invoke` 时，可选 |

Rust 用 `kern::exports!` 声明，C 用 `KERN_EXPORT2`。完整约定见 [kern_abi2.h](../sdk/include/kern_abi2.h)。

- **绘制**：每帧提交一串命令，可用填充、圆角矩形、图片、透视图片、文字、3D 场景，图层和 16.16 定点变换按 id 引用。整帧校验后才生效，出错时画面保持上一帧。引擎只重画变化的部分，画面不变时不要改命令。
- **文字**：系统 MiSans，任意字号，支持中文。
- **横屏**：`Frame::begin` 之后调用 `Frame::sideways(宽)`，之后按横着拿的画面作画，触摸点用 `graphics::turned` 换算。3D 转的是镜头，不多花时间；文字和图片会逐像素旋转，大图和左右对称的图用 `image_lying` 省掉这一步。全在 guest 里完成，内核不知道画面是横的。
- **3D**：网格上传一次，每帧提交矩阵。Rust 用 `kern::space` 的 `Mesh`、`Pose`、`Scene`，再调用 `Frame::scene` 和 `Frame::mesh`。`Scene::fog` 设置雾的颜色和起止距离，`Scene::fit` 按屏幕大小和倍率（0.1 到 2）算出画面尺寸、焦距和摆放位置，换倍率时画面不偏移（潮灯的设置页就是这样换精度的）；放大时自动柔和。面数和画面大小直接决定耗时，先用一半尺寸。引擎按网格剔除画面外的东西，大块地形要切成几块，远处换简单的网格。参照潮灯：半尺寸画面，每帧提交 2000 到 4500 个三角形，剔除后画出 800 到 1200 个，在 9 Pro 上接近 20 帧，已能感到轻微卡顿。持续的场景不要超过它，更重的画面只留给短暂的特效。示例见 [3D 场景](../examples/demo/src/world.rs)。
- **贴图**：RGB565、RGB565A8、ARGB8888、A8（可着色）、8 位索引。
- **事件**：`kern_events` 取触摸和加速度，加速度单位是 mm/s²。`KERN_EV_LOST` 说明队列满过。
- **视图设置**：`KERN_VIEW_INTERVAL` 设帧间隔，0 表示只在有事件时调用。还有常亮、双指、加速度采样周期和结束视图。常亮期间，放下手腕不会熄屏；手掌盖住屏幕仍然熄屏。不需要时要关掉。
- **计时**：绘制在后台完成，测量耗时要先调用 `sync()`，平时不用。
- **消息**：`kern_emit(name,data)` 发给页面，`kern_reply` 回应当前的 `invoke`。

浮点数用 f32，它直接走 FPU。f64 靠软件模拟，慢得多。C 里的 `1.0` 会自动当成 `1.0f`，不用写后缀；明确声明的 `double` 不变。`kern build` 和 `kern preview` 查到剩下的 f64 运算会警告并列出函数名。

## 树

引擎只认扁平命令。需要父子关系时用 SDK 里的树：Rust 的 `kern::tree::Tree`，C 的 [kern_tree.h](../sdk/include/kern_tree.h)。节点用父指针相连，隐藏父节点就隐藏整棵子树，支持继承变换、排序和命中测试。示例见 [界面树](../examples/demo/src/tree.rs)。

用树绘制的程序会在调试内核里自动显示节点名和层级。实现 `kern_debug_set` 后还能远程改参数。

## 物理

`kern::physics` 是 Rust SDK 里可选的 2D 物理库，全部在程序自己的内存里算，内核不知道它，不用的程序也不会变大。例子见 [物理页](../examples/demo/src/physics.rs)。

- **物体**：`world.body(kind,at,turns)`。`Kind::Fixed` 不动，`Kind::Driven` 只按程序给的速度走，`Kind::Moving` 会掉落、碰撞、被推动。
- **形状**：`ball`、`block`、`wall`（两点之间的一条）。一个物体可以由几块拼成，重心自动算。
- **材质**：每块形状各有 `Material { friction, bounce, density }`，就是摩擦力、弹性和密度。两块相碰时，摩擦力取几何平均，弹性取大的。水的密度是 1，比它轻的会浮。
- **连接**：`Link::Rope` 只限制最远距离，`Link::Rod` 保持距离，`Link::Hinge` 让两个物体绕一点转。`world.cut(from,to)` 切断一笔划过的所有绳子。
- **液体**：`Water` 是一群互相推挤的水滴，`Liquid { viscosity, tension, density }` 是粘稠度、张力和密度，自带 `WATER` 和 `HONEY`。先走 `world.step()`，再走 `water.step(&mut world)`。

每一步固定是 1/60 秒，画面慢时按过去的时间多走几步。长度单位是像素，y 向下，角度是 1/65536 圈，和绘图接口一致。`World` 和 `Water` 都很大，放进静态变量，并从全零开始（重力之后再设），这样不占安装包。

自己写每帧跑上千次的循环时，有两处在手环上特别贵：小数转整数（`as i32`、`as u16`）每次约 40 条指令，能不转就不转；循环写在大函数里时寄存器不够，数据会反复进出栈，把循环单独放进一个 `#[inline(never)]` 小函数会快不少。

## 从手机收文件

包里带有 `common/sync.txt` 的应用可以从手机收文件，应用不必打开。文件只落在它自己的 `internal://files/sync/` 里，传完一轮后，正在运行的程序会收到消息 `sync`。一帧是 `4b 01 操作 标志 序号(u32) 内容`，应答的操作加 0x80、序号相同，内容前两字节是状态。操作与限制见 [inbox.h](protocol.md#文件同步收件箱-inbox)，断线重连后同名同校验值的文件从断点续传。完整帧格式见 [protocol.md](protocol.md#文件同步收件箱-inbox)。

## 过渡动画

`kern::tilt` 是倾斜操控，手感与 Demo 的物理场景一致：`view.set_accelerometer(20)`，每个 `Event::Accel` 交给 `Tilt::feel`，开局和暂停回来时 `level()` 以当时的拿法为水平，`pull(0.35)` 给出两个方向的力（-1 到 1）。倾斜是力不是位置，用 `Glide` 接住它，东西会加速、滑行。

`kern::motion` 是 Rust SDK 里可选的小工具：`Clock` 计时，`ease_in`、`ease_out`、`ease_in_out`、`spring` 是缓动，`enter(c,t,x,y)` 让接下来画的东西从旁边移进来并淡入。

3D 场景上面有东西在动时，让场景停住：场景命令和上一帧完全相同，内核就直接用上一张图，不再渲染。`Frame::mark` 和 `Frame::resume` 连命令也不用重写。

## 声音与批量计算

声音只从蓝牙耳机播放。没有耳机时，声音接口返回负数，不出声，也不影响程序。程序要自己做连接耳机的页面：Rust 用 `kern::headset` 搜索、连接、核对配对码和断开，C 用 `KERN_HEADPHONES`。改动连接前先停止声音。用法见 [kern::headset](../sdk/rust/src/headset.rs)。

`kern.h` 提供内置音色的音符序列，也可以交给引擎一个自己的音色库：

- **音色库**：`audio::load_bank(&bank)` 交一次，引擎复制一份，程序结束时释放。最多 64 KB、16 件乐器，每件一到两段 4 位压缩的单声道采样，带循环点和起音、衰减、延音、收音。交完后这块内存归程序自己用。
- **循环乐曲**：`audio::play_song(&song,fade_ms)`，正在放的曲子先淡出。`audio::layer(level,ms)` 淡入淡出第二层，`audio::effect(...)` 在乐曲上叠加音效，约 0.2 秒后听到，另加耳机自身的延迟。
- 声音打开后会一直占用耳机连接，直到 `audio::stop()`。隐藏时用 `audio::pause()` 和 `audio::resume()`。耳机断开后 `audio::alive()` 返回 `false`，重新调用 `play_song` 即可。

字节格式写在 [kern.h](../sdk/include/kern.h)，最多同时发 12 个采样音。

`kern_compute.h` 提供批量矩形碰撞，可交给协处理器。接口定义见 [kern_compute.h](../sdk/include/kern_compute.h) 与 [kern::compute](../sdk/rust/src/compute.rs)。

## 预览与排错

`kern preview --script steps.json --every 10` 按脚本点按并逐帧出图，格式见 [run.mjs](../tools/preview/run.mjs)。像素与手环一致，只有字形来自电脑字体。

| 错误码 | 含义 |
| --- | --- |
| -2 | RPK 里没有这个文件 |
| -11 | 引擎忙，稍后重试 |
| -12 | 内存不足 |
| -13 | 程序、视图或贴图不存在 |
| -22 | 参数或绘制命令有误 |
| -71 | 程序与引擎不匹配 |
