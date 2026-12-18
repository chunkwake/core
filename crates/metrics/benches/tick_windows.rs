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

fn tick_reports(c: &mut Criterion) {
    let mut group = c.benchmark_group("tick_report");
    for (name, ticks) in [
        ("warming", PERCENTILE_TICKS * 3 / 4),
        ("full_history", WINDOW_TICKS + 311),
    ] {
        let mut stats = TickStats::new();
        for i in 0..ticks {
            let work = (i.wrapping_mul(8431) % 7841) as f64 / 373.0;
            let gap = if i % 113 == 0 {
                0.0
            } else {
                45.0 + (i % 17) as f64 * 0.8
            };
            stats.record(work, gap);
        }
        group.bench_function(name, |b| {
            b.iter(|| black_box(stats.report()));
        });
    }
    group.finish();
}

criterion_group!(benches, tick_windows, tick_reports);
criterion_main!(benches);
