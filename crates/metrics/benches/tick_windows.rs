use chunkwake_metrics::TickStats;
use chunkwake_metrics::tick::{PERCENTILE_TICKS, WINDOW_TICKS};
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

fn tick_windows(c: &mut Criterion) {
    let mut idle = TickStats::new();
    let mut active = TickStats::new();
    let mut rng = 43u32;
    for i in 0..WINDOW_TICKS {
        let work = if i % 53 == 0 { 0.1 } else { 0.005 };
        idle.record(work, 50.0);
        // Разное время работы с редкими длинными тиками.
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let work = f64::from(rng >> 12) / 65_536.0;
        active.record(if i % 97 == 0 { work + 50.0 } else { work }, 50.0);
    }

    let mut group = c.benchmark_group("tick_windows");
    group.bench_function("idle_minute", |b| {
        b.iter(|| black_box(idle.window(PERCENTILE_TICKS)));
    });
    group.bench_function("active_minute", |b| {
        b.iter(|| black_box(active.window(PERCENTILE_TICKS)));
    });
    group.bench_function("active_history", |b| {
        b.iter(|| black_box(active.window(WINDOW_TICKS)));
    });
    group.finish();
}

criterion_group!(benches, tick_windows);
criterion_main!(benches);
