# Kern Framework 与场景工具

Framework 0.2 在 [Rust SDK](../sdk/rust/src/framework/mod.rs) 中提供可选的固定容量 2D World，使用 Host ABI 2。生命周期由应用调用，场景数据随应用构建。现有程序可以继续直接使用图集、Canvas 和专用数组。

## 本地试用

准备好 Node、Rust、wasm32 和 C 编译器。在仓库根目录运行以下命令。

```sh
pnpm run preview:scene
pnpm run test:framework
pnpm run bench:framework
```

打开 `dist/Kern-Scene.html`，页面内嵌 Orbit 示例、WASM、组件描述和初始场景，无需服务器。

1. 在工程页选择 Voyager #41 和 #42。护盾分别为 100 和 60。修改 Transform2D.x 或点击画布时，子节点 Thruster 随父节点移动。复制实例保留关联，解除关联会分配新的场景对象 ID。
2. 选中 #42，在 Live Inspector 输入 25 并点“临时修改”。暂停、单步、切回工程页均保留运行实例。复位后恢复 60。要保留修改，先点“保存到实例”，再下载工程。要修改模板，回到工程页，在对应字段下点“应用到模板”。
3. 展开 ECS 实体，调整星点的 Velocity.dy，单步查看变化。运行时拖动画布控制首个节点。示例每步 40 ms，移动对象超过底部时回到顶部。
4. 编辑工程属性时重新编译并启动预览，历史最多 60 步。离线页可打开组件表与本次构建匹配的 v2 工程。组件定义变化后用 `pnpm run preview:scene path/to/project.json` 重建。示例使用 128 × 80 图集、32 个实体和 12 个节点上限。

命令行编译同一格式，输出目录需已存在。

```sh
node tools/scene/compile.mjs tools/examples/orbit/scene.json build/framework/orbit.kns
pnpm run preview:scene --device
```

第二条命令用示例 JSON 重新生成预览和 `build/framework/orbit.thumb.aot`，依赖 wamrc 2.4.6。未更改设备授信清单或安装包。浏览器冒烟测试可在解析得到 playwright-core 且 CHROME 指向 Chromium 的环境运行 `node tools/scene/check-ui.mjs`。

## 共享数据与更新顺序

```rust
use kern::framework::{World, Transform2D, Velocity, Error};

fn demo() -> Result<(), Error> {
    let mut world = World::<32, 8, 24, 16, u16>::with_data(100);
    let e = world.spawn(Transform2D { x: 10, y: 20 })?;
    let player = world.attach(e, 1, None)?;
    world.set_velocity(e, Some(Velocity { dx: 2, dy: 0 }))?;
    world.step();
    assert_eq!(player.position(&world)?.x, 12);
    *world.data_mut(player.entity())? -= 1;
    world.despawn(e)?;
    assert_eq!(player.position(&world), Err(Error::Stale));
    Ok(())
}
```

- `World<N,H,V,S,T>` 分别指定实体、节点、速度、精灵容量以及每个实体的应用数据类型。每个实体有一个局部平移。T 默认是零大小的 ()，也可以是自定义 Copy + Default 结构体。销毁时还原初值。大 World 使用 const 的 `World::with_data` 静态构造，避免 8 KiB 栈上的大临时对象。
- Entity 的低 16 位为槽位，高 16 位为代数。句柄仅在创建它的 World 中有效，调用方不能跨 World 传递。每次回收递增代数，FIFO 复用。代数耗尽的槽位退出使用，统计见 retired。Node 只包装 Entity。节点用非零 u16 稳定 ID 查找，普通实体无需名称和父子记录。
- 输入先修改本地状态，再调用 step 或 for_each_moving，最后 draw 和 Canvas.present。step 采用 i16 饱和加法。查询按速度池的稠密前缀遍历，回调可同时更改速度、坐标、应用数据。结构变化放到遍历前后。移除组件会移动尾项，遍历顺序可能变化。需要稳定遮挡关系时请指定不同的 layer。
- 节点、速度、精灵各使用稀疏索引和固定容量的稠密池。每个池的索引占 2N 字节，即使该池容量为零也保留索引。节点查找和销毁父节点会扫描节点池。父链只累计平移，改挂和删除父级均保持子节点局部坐标，删除后直属子节点成为根。拒绝自引用与循环。
- draw 接受单个图集，按世界坐标裁剪，clip 应与传给 Canvas 的值一致。超过 32 条命令返回 −28，调用方应放弃这一帧或重新组织绘制。批量逻辑更新可以独立于绘制。
- stats 提供存活数、历史峰值、退役槽、组件占用数与 World 预留字节数。调试版额外导出一组 `kern_debug_*` 函数，正式 Host ABI 1 和 KND2 性能快照保持原状。

## 场景协议 KNS2

场景工程 JSON、[内置字段](../sdk/scene/schema.json) 与 [编译器](../sdk/scene/compile.mjs) 由编辑器和 CLI 共享。每个资产内的 objectId 为非零 u32。匿名 ECS 记录也有 objectId。父级和所属实例使用构建时分配的局部行号，从 1 开始。名称、UUID 和工程对象编号保留在调试映射中。

所有数值采用小端编码。头部固定 32 字节，各分区连续且没有尾部填充。

| 字节偏移 | 类型 | 内容 |
| --- | --- | --- |
| 0 | 4 字节 | ASCII `KNS2` |
| 4、6 | u16 × 2 | 版本 2、头长 32 |
| 8、12 | u32 × 2 | 注册表版本、规范化 JSON 的 FNV-1a 32 位摘要，仅用于核对构建 |
| 16、18 | u16 × 2 | 实体数 n、附加记录数 m |
| 20、24、28 | u32 × 3 | 实体、模板归属、组件分区的偏移，必须依次为 32、32+24n、32+28n |

实体分区每行 24 字节，父节点先于子节点。

| 字节偏移 | 类型 | 内容 |
| --- | --- | --- |
| 0、2 | u16 × 2 | id、parent，0 分别表示纯实体、无父节点 |
| 4 | u16 | 位 0 表示 Velocity，位 1 表示 Sprite2D，其他位保留为零 |
| 6、8 | i16 × 2 | 局部 x、y |
| 10、12 | i16 × 2 | 每步 dx、dy |
| 14、16 | i16 × 2 | 图集非负源坐标 sx、sy |
| 18、20 | u16 × 2 | 图块宽、高 |
| 22 | i16 | 图层 |

未启用的字段必须为零。模板归属区有 n 行，每行是两个 u16，分别表示实例根行号和模板在工程列表中的序号，两者均从 1 开始。普通对象两个值均为 0。实例成员的父级必须属于本实例。模板单独导出时实例根行号为 1。

组件区的 m 条记录各占 12 字节，依次为行号 u16、组件版本 u16、组件 ID u32、字段 ID u16、值的 16 位编码。按行号、组件 ID、字段 ID 排序。每个组件先写字段和值均为零的挂载记录，再写全部持久字段。临时字段从表中初始化。二进制总长必须等于 32+28n+12m。

[Rust 加载器](../sdk/rust/src/framework/scene.rs) 在修改 World 前检查格式、引用、组件、图集和剩余容量。用 `SceneWorld::load_scene` 装入空世界，或用 `instantiate(bytes, atlas, root)` 加载指定实例。0 表示整份文件。C 用生成的 `orbit.h` 调用 `kern_project_validate` 和组件读取器，基础读取函数见 [kern_scene.h](../sdk/include/kern_scene.h)。C 调用方管理对象池与生命周期。

## 实测与限制

`pnpm run test:framework` 包含 Rust 单元行为、C 非对齐读取、JS 编译、WASM 渲染、触摸、释放和压力回放。WASM 的 World<2000,8,2000,0> 预留 40,140 字节。在单页 65,536 字节中分别激活 100、500、1,000、2,000 个移动实体，每档运行 100 步并核对总坐标。该测试不带精灵、图集和音频。Orbit 的 SceneWorld 在调试版预留 1,560 字节，在发布版预留 1,496 字节，另有 30,720 字节图集像素及其他应用状态。

[桌面微基准](../sdk/rust/examples/framework_bench.rs) 在 Windows x64、Rust 1.96、工作区 release 配置下的一次记录。每组 101 批，更新每批 100 步，建立与释放每批 10 轮。下表为每批平均时间的中位数，单位 ns。脚本也输出 P95。

| 2,000 个对象 | 结构字节 | 更新一步 | 建立并释放一轮 |
| --- | ---: | ---: | ---: |
| 固定数组 | 16,000 | 2,005 | 520 |
| 每对象独立 Box | 44,024 | 2,149 | 63,790 |
| World，8 个节点 | 40,168 | 2,345 | 29,830 |

数组仅初始化和更新坐标与速度。Box 模型额外保留 ID 和父引用。World 复用已分配的池，计入实体增删和 8 次节点挂载。字节数按结构布局计算，不含分配器开销、外部测试句柄、栈和临时资源。三组功能成本不同。已有专用数组应保留作性能基线。桌面结果不能推算手环帧率。真机峰值内存、碎片、整帧耗时、音频欠载与功耗仍待验证。
