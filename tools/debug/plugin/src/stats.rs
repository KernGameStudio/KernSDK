//! 手机上看到的数字和图：帧率、平均、分布图、节点树的次序。只算，不碰界面。

use crate::kdb::Node;
use std::collections::VecDeque;

pub const BUCKETS: [&str; 8] = ["≤1", "≤2", "≤4", "≤8", "≤12", "≤16", "≤32", "更慢"];
const DEPTH_MAX: usize = 64;

/// 上次看到 `before` 帧，现在 `frames` 帧，隔了 `ms` 毫秒：每秒几帧的十倍。统计重来过就没有。
pub fn fps10(before: u32, frames: u32, ms: u64) -> Option<u32> {
    (frames >= before && ms > 0).then(|| ((frames - before) as u64 * 10_000 / ms).min(9999) as u32)
}
/// 平均每帧毫秒的十倍。
pub fn avg10(total: u32, frames: u32) -> Option<u32> {
    (frames > 0).then(|| (total as u64 * 10 / frames as u64).min(u32::MAX as u64) as u32)
}
/// 十倍的数写成一位小数。
pub fn tenths(n: u32) -> String {
    format!("{}.{}", n / 10, n % 10)
}
pub fn size(bytes: u32) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f32 / 1024.),
        _ => format!("{:.2} MB", bytes as f32 / 1_048_576.),
    }
}
/// 蓝牙音频播放状态码，定义见 docs/protocol.md。
pub fn playing(state: i32) -> String {
    match state {
        0 | 7 => "空闲".into(),
        3 => "缓冲".into(),
        4 => "播放".into(),
        5 => "暂停".into(),
        6 => "收尾".into(),
        n if n < 0 => format!("出错 {n}"),
        n => n.to_string(),
    }
}
/// 手环开机后的时间。
pub fn clock(ms: u32) -> String {
    let s = ms / 1000;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
/// "<包名>/<路径>" 里的包名。
pub fn package(name: &str) -> &str {
    name.split('/').next().unwrap_or(name)
}
fn count(n: u32) -> String {
    if n < 1000 { n.to_string() } else if n < 100_000 { format!("{:.1}k", n as f32 / 1000.) } else { format!("{}k", n / 1000) }
}

/// 一条曲线留最近这么多次。
pub const POINTS: usize = 60;
/// 没问到的那次是空的，曲线在那里断开，不当成零。
#[derive(Default, Clone)]
pub struct Trail(VecDeque<Option<u32>>);
impl Trail {
    pub fn push(&mut self, value: Option<u32>) {
        if self.0.len() == POINTS {
            self.0.pop_front();
        }
        self.0.push_back(value);
    }
    /// 断开一次。本来就断着的不再占位置。
    pub fn gap(&mut self) {
        if self.0.back().is_some_and(|v| v.is_some()) {
            self.push(None);
        }
    }
    /// 最低和最高。
    pub fn range(&self) -> Option<(u32, u32)> {
        let known = || self.0.iter().flatten().copied();
        Some((known().min()?, known().max()?))
    }
}
/// 图的顶：不小于 `most` 的 1、2、3、5 乘十的几次方，数字小动时刻度不跟着跳。
pub fn top(most: u32) -> u32 {
    let mut ten = 1u64;
    loop {
        for k in [1, 2, 3, 5] {
            if k * ten >= u64::from(most) {
                return (k * ten).min(u64::from(u32::MAX)) as u32;
            }
        }
        ten *= 10;
    }
}
/// 图有多高。图按它在卡片里真正的宽度画，这样各家宿主都不用拉伸。
pub const CURVE: u32 = 100;
pub const HISTOGRAM: u32 = 122;
/// 曲线：最新的在右边，底边是零，顶边是 `top`。
pub fn curve(trail: &Trail, top: u32, color: &str, wide: u32) -> String {
    let first = POINTS - trail.0.len();
    let at = |i: usize, v: u32| (1. + (first + i) as f32 * (wide as f32 - 2.) / (POINTS - 1) as f32, 98. - 96. * v.min(top) as f32 / top.max(1) as f32);
    let (mut line, mut area) = (String::new(), String::new());
    let points: Vec<Option<u32>> = trail.0.iter().copied().collect();
    let mut from = 0;
    for run in points.split(|v| v.is_none()) {
        for (k, v) in run.iter().flatten().enumerate() {
            let (x, y) = at(from + k, *v);
            if k == 0 {
                line += &format!("M{x:.1} {y:.1}");
                area += &format!("M{x:.1} 98V{y:.1}");
            } else {
                line += &format!("L{x:.1} {y:.1}");
                area += &format!("L{x:.1} {y:.1}");
            }
        }
        if !run.is_empty() {
            // 只有一次的画成一个点。
            if run.len() == 1 {
                line += "h.01";
            }
            area += "V98Z";
        }
        from += run.len() + 1;
    }
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {wide} {CURVE}' preserveAspectRatio='none' fill='none'>\
         <path d='M0 2H{wide}M0 34H{wide}M0 66H{wide}M0 98H{wide}' stroke='#808080' stroke-opacity='.3' vector-effect='non-scaling-stroke'/>\
         <path d='{area}' fill='{color}' fill-opacity='.14'/>\
         <path d='{line}' stroke='{color}' stroke-width='2' stroke-linecap='round' stroke-linejoin='round' vector-effect='non-scaling-stroke'/></svg>"
    )
}

/// 帧耗时的分布：八根柱子，高矮看哪一格最多。
pub fn histogram(by_ms: &[u32; 8], wide: u32) -> String {
    const COLORS: [&str; 8] = ["#4ade80", "#4ade80", "#4ade80", "#a3e635", "#facc15", "#fb923c", "#f87171", "#ef4444"];
    let most = *by_ms.iter().max().unwrap_or(&0);
    let mut svg = format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {wide} {HISTOGRAM}' font-family='sans-serif'>");
    // 八根柱子占满整行，中间隔 6。
    let step = (wide as f32 + 6.) / 8.;
    for (i, n) in by_ms.iter().enumerate() {
        let (x, w) = (i as f32 * step, step - 6.);
        let mid = x + w / 2.;
        let high = if most == 0 { 0 } else { (*n as u64 * 76 / most as u64).max(u64::from(*n > 0) * 2) };
        svg += &format!("<rect x='{x:.1}' y='{}' width='{w:.1}' height='{high}' rx='{}' fill='{}'/>", 98 - high, 4.min(high / 2), COLORS[i]);
        svg += &format!("<text x='{mid:.1}' y='{}' font-size='12' fill='#808080' text-anchor='middle'>{}</text>", 93 - high, count(*n));
        svg += &format!("<text x='{mid:.1}' y='116' font-size='12' fill='#808080' text-anchor='middle'>{}</text>", BUCKETS[i]);
    }
    svg + "</svg>"
}

/// 节点按树的次序排：(序号, 缩进几层)。父节点不在名单里的当根；有环的也只排一次。
pub fn tree(nodes: &[Node]) -> Vec<(usize, usize)> {
    let at = |id: u32| nodes.iter().position(|n| n.id == id);
    let mut kids = vec![Vec::new(); nodes.len()];
    let mut roots = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        match at(n.parent).filter(|&p| p != i) {
            Some(p) => kids[p].push(i),
            None => roots.push(i),
        }
    }
    let mut seen = vec![false; nodes.len()];
    let mut out = Vec::with_capacity(nodes.len());
    let mut todo: Vec<(usize, usize)> = roots.iter().rev().map(|&i| (i, 0)).collect();
    while let Some((i, depth)) = todo.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        out.push((i, depth.min(DEPTH_MAX)));
        todo.extend(kids[i].iter().rev().map(|&k| (k, depth + 1)));
    }
    // 绕成圈、够不着根的
    for i in 0..nodes.len() {
        if !seen[i] {
            out.push((i, 0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, parent: u32) -> Node {
        Node { id, parent, view: 1, x: 0, y: 0, w: 1, h: 1, hidden: false, name: format!("n{id}") }
    }

    #[test]
    fn frame_rate_is_frames_over_time() {
        assert_eq!(fps10(100, 130, 1000), Some(300));
        assert_eq!(fps10(100, 129, 1010), Some(287));
        assert_eq!(fps10(5, 5, 1000), Some(0));
        // 重新统计过，或者两次看的是同一刻
        assert_eq!(fps10(100, 3, 1000), None);
        assert_eq!(fps10(100, 130, 0), None);
        assert_eq!(tenths(287), "28.7");
        assert_eq!(tenths(5), "0.5");
    }
    #[test]
    fn averages() {
        assert_eq!(avg10(1500, 300), Some(50));
        assert_eq!(avg10(7, 2), Some(35));
        assert_eq!(avg10(7, 0), None);
        assert_eq!(avg10(u32::MAX, 1), Some(u32::MAX));
    }
    #[test]
    fn words_for_numbers() {
        assert_eq!(size(900), "900 B");
        assert_eq!(size(2048), "2.0 KB");
        assert_eq!(size(3 * 1_048_576), "3.00 MB");
        assert_eq!(clock(3_725_000), "1:02:05");
        assert_eq!(clock(999), "0:00:00");
        assert_eq!(package("com.kern.a/common/g.aot"), "com.kern.a");
        assert_eq!(package(""), "");
    }
    #[test]
    fn draws_the_distribution() {
        let svg = histogram(&[100, 50, 0, 1, 0, 0, 0, 7], 300);
        assert_eq!(svg.matches("<rect").count(), 8);
        for label in BUCKETS {
            assert!(svg.contains(&format!(">{label}</text>")), "{label}");
        }
        assert!(svg.contains("height='76'"));
        assert!(svg.contains("height='38'"));
        // 有一帧也看得见，没有就是平的
        assert!(svg.contains("height='2'"));
        assert!(svg.contains("height='0'"));
        assert!(histogram(&[0; 8], 300).ends_with("</svg>"));
        assert!(histogram(&[u32::MAX; 8], 300).contains("height='76'"));
        assert!(count(1500) == "1.5k" && count(999) == "999" && count(250_000) == "250k");
    }
    /// `KERN_CHART=<文件夹> cargo test` 把图写出来看。
    #[test]
    fn writes_the_charts() {
        let Ok(dir) = std::env::var("KERN_CHART") else { return };
        let mut t = Trail::default();
        for i in 0..48u32 {
            t.push((!(20..23).contains(&i)).then_some(270 + i * 37 % 50 - if i % 11 == 0 { 120 } else { 0 }));
        }
        std::fs::write(format!("{dir}/fps.svg"), curve(&t, top(t.range().unwrap().1), "#27a89a", 332)).unwrap();
        std::fs::write(format!("{dir}/spread.svg"), histogram(&[3, 20, 140, 900, 1500, 420, 60, 7], 332)).unwrap();
    }
    #[test]
    fn scales_stay_put() {
        assert_eq!([0, 1, 4, 30, 31, 287, 300, 301, 501].map(top), [1, 1, 5, 30, 50, 300, 300, 500, 1000]);
        assert_eq!(top(u32::MAX), u32::MAX);
    }
    #[test]
    fn a_trail_keeps_the_last_ones() {
        let mut t = Trail::default();
        assert_eq!(t.range(), None);
        t.gap();
        assert!(t.0.is_empty(), "nothing to break off yet");
        for v in 0..100 {
            t.push(Some(v));
        }
        assert_eq!((t.0.len(), t.range()), (POINTS, Some((40, 99))));
        t.gap();
        t.gap();
        assert_eq!(t.0.iter().filter(|v| v.is_none()).count(), 1);
    }
    #[test]
    fn a_gap_is_neither_zero_nor_a_line() {
        let mut t = Trail::default();
        for v in [Some(0), Some(50), None, Some(100)] {
            t.push(v);
        }
        let svg = curve(&t, 100, "#123456", 297);
        // 最新的贴着右边，零在底边，断开的地方另起一笔。
        assert!(svg.contains("d='M281.0 98.0L286.0 50.0M296.0 2.0h.01'"), "{svg}");
        assert!(svg.contains("Z") && svg.matches("non-scaling-stroke").count() == 2);
        assert!(curve(&Trail::default(), 1, "#123456", 297).contains("d=''"));
    }
    #[test]
    fn orders_the_tree() {
        let all = [node(1, 0), node(3, 2), node(2, 1), node(4, 1), node(5, 3)];
        let order: Vec<_> = tree(&all).into_iter().map(|(i, d)| (all[i].id, d)).collect();
        assert_eq!(order, [(1, 0), (2, 1), (3, 2), (5, 3), (4, 1)]);
    }
    #[test]
    fn orphans_loops_and_selves_do_not_hang() {
        let all = [node(1, 9), node(2, 2), node(3, 4), node(4, 3)];
        let order = tree(&all);
        assert_eq!(order.len(), 4);
        let mut seen: Vec<_> = order.iter().map(|(i, _)| *i).collect();
        seen.sort();
        assert_eq!(seen, [0, 1, 2, 3]);
        assert!(tree(&[]).is_empty());
    }
}
