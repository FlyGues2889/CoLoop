//! 任务列表性能基准：1000 条任务走 `load_tasks + enrich_tasks_slim` 等价路径，
//! 断言 P95 < 30ms（优化构建）并输出实测样本。

use coloop_core::task::{self, Task};
use coloop_service::taskmeta;
use std::time::{Duration, Instant};

/// 优化构建（release）阈值 30ms（验收口径）；debug 构建自身序列化未优化，实测在 45~70ms 波动，
/// 这里只做 200ms 的宽松退化检查防空转，不代表性能验收，验收以 release 实测为准。
fn p95_target() -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_millis(200)
    } else {
        Duration::from_millis(30)
    }
}

fn temp_root() -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("coloop-perf-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn tasks_list_1000_p95_under_30ms() {
    let root = temp_root();
    let tasks: Vec<Task> = (0..1000)
        .map(|i| Task {
            id: format!("t-{i:08}"),
            title: format!("任务 {i}"),
            goal: "目标说明".into(),
            status: "draft".into(),
            ..Default::default()
        })
        .collect();
    task::save_tasks(&root, &tasks).unwrap();

    // 预热：排除首次打开 / 迁移 / 缓存冷启动
    let warm = taskmeta::enrich_tasks_slim(&root, &task::load_tasks(&root));
    assert_eq!(warm.len(), 1000);

    let mut times: Vec<Duration> = Vec::with_capacity(20);
    let mut load_total = Duration::default();
    let mut enrich_total = Duration::default();
    for _ in 0..20 {
        let s1 = Instant::now();
        let loaded = task::load_tasks(&root);
        let d1 = s1.elapsed();
        load_total += d1;
        let s2 = Instant::now();
        let list = taskmeta::enrich_tasks_slim(&root, &loaded);
        let d2 = s2.elapsed();
        enrich_total += d2;
        times.push(d1 + d2);
        assert_eq!(list.len(), 1000);
    }
    times.sort();
    let p95 = times[((times.len() - 1) * 95) / 100];
    let max = times.last().copied().unwrap_or_default();
    let avg = times.iter().sum::<Duration>() / times.len() as u32;
    let target = p95_target();
    println!(
        "tasks_list(1000) 实测：avg={avg:?} P95={p95:?} max={max:?} 累计 load={load_total:?} enrich={enrich_total:?} 目标阈值={target:?} samples={times:?}"
    );
    assert!(
        p95 < target,
        "P95 {p95:?} 超过阈值 {target:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
