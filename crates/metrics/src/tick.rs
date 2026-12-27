//! Замеры тика: MSPT по окнам, TPS, перцентили и худшие тики.
//!
//! Раньше `TickMeter` держал 100 замеров (5 секунд) и печатал одну строку:
//! по ней нельзя было отличить разовый провал от устойчивой деградации.
//! Здесь кольцевой буфер на 15 минут, поэтому видно 1/5/15 минут как в `htop`.

use crate::snapshot::TickReport;
use std::collections::VecDeque;

/// Сколько тиков помним: 20 в секунду × 15 минут.
pub const WINDOW_TICKS: usize = 20 * 60 * 15;

/// Окно для перцентилей: минута.
pub const PERCENTILE_TICKS: usize = 20 * 60;

/// Целевая частота тика.
pub const TARGET_TPS: f64 = 20.0;

/// Замер одного тика.
#[derive(Clone, Copy, Debug)]
struct Sample {
    /// Работа самого тика, мс.
    work: f64,
    /// Полный интервал между тиками, мс (включая сон).
    gap: f64,
}

#[derive(Default)]
struct GapAverage {
    sum: f64,
    count: usize,
}

impl GapAverage {
    fn record(&mut self, gap: f64) {
        if gap > 0.0 {
            self.sum += gap;
            self.count += 1;
        }
    }

    /// Не выше заданной скорости: короткие интервалы — это догон после
    /// задержки, а не сервер быстрее обычного.
    fn tps(&self, target: f64) -> f64 {
        if self.count == 0 {
            target
        } else {
            (1000.0 / (self.sum / self.count as f64)).min(target)
        }
    }
}

/// Накопитель замеров тика.
#[derive(Debug)]
pub struct TickStats {
    samples: VecDeque<Sample>,
    /// Тиков всего с запуска.
    total: u64,
    /// Момент предыдущего тика: по нему считается интервал.
    last_at: Option<std::time::Instant>,
    /// Тиков, которые не уложились в интервал: TPS ниже целевого.
    late: u64,
    /// Худший тик за всё время.
    worst_work: f64,
    worst_gap: f64,
    /// Последний интервал между тиками, мс.
    last_gap: f64,
    /// Заданная скорость тика (20 в секунду — ванила).
    rate: f64,
    /// Тик остановлен (`/tick freeze`).
    frozen: bool,
    /// Сколько тиков осталось выполнить вручную (`/tick step`).
    steps_left: u64,
    /// `sprint`: ускоренный прогон и сколько тиков осталось.
    sprint_left: u64,
    /// Заказанная длина прогона; 0 — прогона нет.
    sprint_total: u64,
    /// Сколько миллисекунд заняли его тики.
    sprint_work: f64,
    /// Был ли мир заморожен до прогона.
    frozen_before: bool,
    /// Приблизительное время сна между тиками, мс: 1000 / rate.
    interval: f64,
}

impl Default for TickStats {
    fn default() -> Self {
        Self::new()
    }
}

impl TickStats {
    pub fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(WINDOW_TICKS),
            total: 0,
            last_at: None,
            late: 0,
            worst_work: 0.0,
            worst_gap: 0.0,
            last_gap: 0.0,
            rate: TARGET_TPS,
            frozen: false,
            steps_left: 0,
            sprint_left: 0,
            sprint_total: 0,
            sprint_work: 0.0,
            frozen_before: false,
            interval: 1000.0 / TARGET_TPS,
        }
    }

    /// Записывает тик: время работы и интервал от предыдущего.
    pub fn record(&mut self, work_ms: f64, gap_ms: f64) {
        if self.samples.len() == WINDOW_TICKS {
            self.samples.pop_front();
        }
        let work = work_ms.max(0.0);
        let gap = gap_ms.max(0.0);
        self.samples.push_back(Sample { work, gap });
        self.total += 1;
        if self.sprint_total > 0 {
            self.sprint_work += work;
        }
        self.worst_work = self.worst_work.max(work);
        self.worst_gap = self.worst_gap.max(gap);
        if gap > 0.0 {
            self.last_gap = gap;
        }
        // Опоздание — тик дольше целевого интервала (с запасом 10 % на
        // пробуждение таймера ОС), но не ускоренный прогон.
        if self.sprint_total == 0 && gap > self.interval * 1.10 {
            self.late += 1;
        }
    }

    /// Интервал с прошлого тика, мс: `0` в первый раз.
    ///
    /// Отметка времени живёт здесь, а не у мира: иначе `TickStats` пришлось
    /// бы знать, кто его вызывает, а миру — тащить ещё один `Instant`.
    pub fn last_interval_ms(&mut self, now: std::time::Instant) -> f64 {
        let gap = self
            .last_at
            .map_or(0.0, |prev| now.duration_since(prev).as_secs_f64() * 1000.0);
        self.last_at = Some(now);
        gap
    }

    /// Заданная скорость тика, тиков в секунду.
    pub fn rate(&self) -> f64 {
        self.rate
    }

    /// Текущий целевой интервал между тиками, мс.
    pub fn interval(&self) -> f64 {
        self.interval
    }

    /// Меняет скорость: 20 — ванила, больше — ускорение (лаборатория).
    pub fn set_rate(&mut self, rate: f64) {
        if rate.is_finite() && rate >= 1.0 {
            self.rate = rate;
            self.interval = 1000.0 / rate;
        }
    }

    pub fn frozen(&self) -> bool {
        self.frozen
    }

    pub fn set_frozen(&mut self, frozen: bool) {
        self.frozen = frozen;
    }

    /// Просит выполнить `ticks` тиков вручную (на замороженном сервере).
    pub fn request_steps(&mut self, ticks: u64) {
        self.steps_left = self.steps_left.saturating_add(ticks);
        self.frozen = true;
    }

    /// Забирает один шаг, если он запрошен; `true` — тик надо выполнить.
    pub fn take_step(&mut self) -> bool {
        if self.steps_left == 0 {
            return false;
        }
        self.steps_left -= 1;
        true
    }

    pub fn steps_pending(&self) -> u64 {
        self.steps_left
    }

    /// Отменяет заказанные шаги (`/tick step stop`).
    pub fn stop_steps(&mut self) -> bool {
        std::mem::take(&mut self.steps_left) > 0
    }

    /// `requestGameToSprint`: прогон без пауз между тиками; заморозка на это
    /// время снимается. `true` — прервал прежний прогон.
    pub fn start_sprint(&mut self, ticks: u64) -> bool {
        let interrupted = self.sprint_left > 0;
        self.sprint_left = ticks;
        self.sprint_total = ticks;
        self.sprint_work = 0.0;
        self.frozen_before = std::mem::take(&mut self.frozen);
        interrupted
    }

    /// `checkShouldSprintThisTick`: забирает тик прогона; `false` — прогона нет.
    pub fn take_sprint(&mut self) -> bool {
        if self.sprint_left == 0 {
            return false;
        }
        self.sprint_left -= 1;
        true
    }

    /// Прогон отыграл последний тик, а отчёта ещё не было.
    pub fn sprint_done(&self) -> bool {
        self.sprint_total > 0 && self.sprint_left == 0
    }

    /// `finishTickSprint`: тиков в секунду и мс на тик; заморозка возвращается.
    pub fn finish_sprint(&mut self) -> Option<(i32, f64)> {
        if self.sprint_total == 0 {
            return None;
        }
        let done = (self.sprint_total - self.sprint_left) as f64;
        let ms = self.sprint_work.max(1e-6);
        self.sprint_total = 0;
        self.sprint_left = 0;
        self.sprint_work = 0.0;
        self.frozen = self.frozen_before;
        let per_tick = if done == 0.0 {
            self.interval
        } else {
            ms / done
        };
        Some(((1000.0 * done / ms) as i32, per_tick))
    }

    pub fn sprint_left(&self) -> u64 {
        self.sprint_left
    }

    /// Тиков с запуска.
    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn late(&self) -> u64 {
        self.late
    }

    pub fn worst_work(&self) -> f64 {
        self.worst_work
    }

    pub fn worst_gap(&self) -> f64 {
        self.worst_gap
    }

    /// Последний MSPT (работа последнего тика).
    pub fn last_work(&self) -> f64 {
        self.samples.back().map_or(0.0, |s| s.work)
    }

    /// Средний TPS за окно `ticks` назад — без копий и сортировки.
    pub fn tps_over(&self, ticks: usize) -> f64 {
        let skip = self.samples.len().saturating_sub(ticks);
        let mut gaps = GapAverage::default();
        for sample in self.samples.range(skip..) {
            gaps.record(sample.gap);
        }
        gaps.tps(self.rate)
    }

    /// Метрики тика для общего снимка нагрузки.
    pub fn report(&self) -> TickReport {
        let minute = self.window(PERCENTILE_TICKS);
        let tps_1m = minute.map_or(self.rate, |w| w.tps);
        let (tps_5m, tps_15m) = if self.samples.len() <= PERCENTILE_TICKS {
            (tps_1m, tps_1m)
        } else {
            self.long_window_tps()
        };
        TickReport {
            tps_now: tps_1m,
            tps_1m,
            tps_5m,
            tps_15m,
            mspt_now: self.last_work(),
            mspt_1m: minute.map_or(0.0, |w| w.mspt_avg),
            mspt_p50: minute.map_or(0.0, |w| w.mspt_p50),
            mspt_p95: minute.map_or(0.0, |w| w.mspt_p95),
            mspt_p99: minute.map_or(0.0, |w| w.mspt_p99),
            mspt_worst: self.worst_work,
            rate: self.rate,
            frozen: self.frozen,
            sprint: self.sprint_total > 0,
            total: self.total,
            late: self.late,
        }
    }

    fn long_window_tps(&self) -> (f64, f64) {
        let split = self.samples.len().saturating_sub(PERCENTILE_TICKS * 5);
        if split == 0 {
            let tps = self.tps_over(WINDOW_TICKS);
            return (tps, tps);
        }
        let mut long = GapAverage::default();
        for sample in self.samples.range(..split) {
            long.record(sample.gap);
        }
        // Общий хвост читаем один раз, но суммы каждого окна ведём
        // отдельно и в порядке записи тиков.
        let mut recent = GapAverage::default();
        for sample in self.samples.range(split..) {
            long.record(sample.gap);
            recent.record(sample.gap);
        }
        (recent.tps(self.rate), long.tps(self.rate))
    }

    /// Работа тика за последние `ticks`: (среднее, минимум, максимум) в мс,
    /// `None` — замеров нет. Числа Paper `/mspt` (avg/min/max).
    pub fn mspt_over(&self, ticks: usize) -> Option<(f64, f64, f64)> {
        let skip = self.samples.len().saturating_sub(ticks);
        let (mut sum, mut min, mut max, mut n) = (0.0, f64::INFINITY, 0.0f64, 0usize);
        for s in self.samples.iter().skip(skip) {
            sum += s.work;
            min = min.min(s.work);
            max = max.max(s.work);
            n += 1;
        }
        (n > 0).then(|| (sum / n as f64, min, max))
    }

    /// Снимок окна `ticks` назад; `None` — замеров нет.
    pub fn window(&self, ticks: usize) -> Option<WindowStats> {
        let skip = self.samples.len().saturating_sub(ticks);
        if skip == self.samples.len() {
            return None;
        }
        // Один буфер на `work` и один проход: раньше здесь были `Vec<&Sample>`,
        // `Vec<f64>` для `work` и ещё один для `gaps`.
        let n = self.samples.len() - skip;
        let mut work: Vec<f64> = Vec::with_capacity(n);
        let mut gaps = GapAverage::default();
        for s in self.samples.range(skip..) {
            work.push(s.work);
            gaps.record(s.gap);
        }
        // record заменяет NaN и отрицательные значения нулём. Для этих
        // значений биты как i64 дают порядок total_cmp, включая -0.0 и +∞.
        work.sort_unstable_by_key(|ms| ms.to_bits() as i64);
        Some(WindowStats {
            samples: n,
            mspt_avg: work.iter().sum::<f64>() / n as f64,
            mspt_p50: percentile(&work, 50.0),
            mspt_p95: percentile(&work, 95.0),
            mspt_p99: percentile(&work, 99.0),
            mspt_max: work[n - 1],
            tps: gaps.tps(self.rate),
        })
    }

    /// Строка `/tps` и `/tick query`.
    ///
    /// Формат `TPS: … MSPT: … interval: … ms` сохранён: его разбирает
    /// `chunkwake-lab` при замерах.
    pub fn line(&self) -> String {
        let Some(window) = self.window(PERCENTILE_TICKS) else {
            return format!(
                "TPS: {:.1} MSPT: 0.0 interval: {:.1} ms",
                self.rate, self.interval
            );
        };
        let interval = if self.last_gap > 0.0 {
            self.last_gap
        } else {
            self.interval
        };
        format!(
            "TPS: {:.1} MSPT: {:.1} interval: {interval:.1} ms",
            window.tps, window.mspt_avg
        )
    }

    /// `/tick query`: TPS и перцентили времени тика, как у Paper.
    pub fn query_line(&self) -> String {
        let Some(window) = self.window(PERCENTILE_TICKS) else {
            return format!(
                "TPS: {:.1} MSPT: 0.0 p50: 0.0 p95: 0.0 p99: 0.0 max: 0.0 interval: {:.1} ms",
                self.rate, self.interval
            );
        };
        let interval = if self.last_gap > 0.0 {
            self.last_gap
        } else {
            self.interval
        };
        format!(
            "TPS: {:.1} MSPT: {:.1} p50: {:.1} p95: {:.1} p99: {:.1} max: {:.1} interval: {interval:.1} ms",
            window.tps,
            window.mspt_avg,
            window.mspt_p50,
            window.mspt_p95,
            window.mspt_p99,
            window.mspt_max
        )
    }
}

/// Статистика окна.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowStats {
    pub samples: usize,
    pub mspt_avg: f64,
    pub mspt_p50: f64,
    pub mspt_p95: f64,
    pub mspt_p99: f64,
    pub mspt_max: f64,
    pub tps: f64,
}

/// Перцентиль по отсортированному списку (ближайший ранг, как в spark).
fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[index.saturating_sub(1).min(sorted.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_reports_target() {
        let stats = TickStats::new();
        assert_eq!(stats.line(), "TPS: 20.0 MSPT: 0.0 interval: 50.0 ms");
        assert!(stats.window(20).is_none());
    }

    #[test]
    fn windows_average_and_tps() {
        let mut stats = TickStats::new();
        for _ in 0..1200 {
            stats.record(5.0, 50.0);
        }
        let window = stats.window(PERCENTILE_TICKS).unwrap();
        assert_eq!(window.samples, 1200);
        assert!((window.tps - 20.0).abs() < 1e-9);
        assert!((window.mspt_avg - 5.0).abs() < 1e-9);
        assert_eq!(stats.line(), "TPS: 20.0 MSPT: 5.0 interval: 50.0 ms");
    }

    #[test]
    fn report_matches_separate_tps_passes_across_window_boundaries() {
        let mut stats = TickStats::new();
        stats.set_rate(33.0);
        let mut recorded = 0;
        for size in [
            0,
            1,
            PERCENTILE_TICKS,
            PERCENTILE_TICKS + 1,
            PERCENTILE_TICKS * 5,
            PERCENTILE_TICKS * 5 + 1,
            WINDOW_TICKS + 311,
        ] {
            for i in recorded..size {
                let gap = if i % 53 == 0 {
                    0.0
                } else {
                    47.0 + (i % 19) as f64 * 0.1
                };
                stats.record((i % 7) as f64, gap);
            }
            recorded = size;
            let report = stats.report();
            for (ticks, actual) in [
                (PERCENTILE_TICKS, report.tps_now),
                (PERCENTILE_TICKS, report.tps_1m),
                (PERCENTILE_TICKS * 5, report.tps_5m),
                (WINDOW_TICKS, report.tps_15m),
            ] {
                let mut sum = 0.0;
                let mut count = 0;
                for sample in stats
                    .samples
                    .iter()
                    .skip(stats.samples.len().saturating_sub(ticks))
                {
                    if sample.gap > 0.0 {
                        sum += sample.gap;
                        count += 1;
                    }
                }
                let expected = if count == 0 {
                    stats.rate()
                } else {
                    1000.0 / (sum / count as f64)
                };
                assert_eq!(
                    actual.to_bits(),
                    expected.to_bits(),
                    "size={size}, window={ticks}"
                );
            }
        }
    }

    /// Догон после задержки идёт короткими интервалами — но сервер от этого
    /// не быстрее 20 тиков в секунду, во всех окнах.
    #[test]
    fn catching_up_never_shows_more_than_the_target() {
        let mut stats = TickStats::new();
        for _ in 0..PERCENTILE_TICKS * 2 {
            stats.record(5.0, 40.0);
        }
        let report = stats.report();
        for tps in [report.tps_now, report.tps_1m, report.tps_5m, report.tps_15m] {
            assert_eq!(tps, 20.0);
        }
        assert_eq!(stats.tps_over(100), 20.0);
        assert_eq!(stats.window(100).unwrap().tps, 20.0);
        // `/tick rate 30` поднимает и предел.
        stats.set_rate(30.0);
        assert_eq!(stats.tps_over(100), 25.0);
    }

    /// `/tick query`: перцентили времени тика, как в Paper.
    #[test]
    fn query_reports_percentiles() {
        let mut stats = TickStats::new();
        for i in 0..100 {
            stats.record(if i >= 98 { 20.0 } else { 1.0 }, 50.0);
        }
        assert_eq!(
            stats.query_line(),
            "TPS: 20.0 MSPT: 1.4 p50: 1.0 p95: 1.0 p99: 20.0 max: 20.0 interval: 50.0 ms"
        );
    }

    /// `/mspt`: окно берёт только последние тики.
    #[test]
    fn mspt_window_avg_min_max() {
        let mut stats = TickStats::new();
        assert!(stats.mspt_over(100).is_none());
        stats.record(30.0, 50.0);
        for work in [2.0, 4.0, 6.0] {
            stats.record(work, 50.0);
        }
        assert_eq!(stats.mspt_over(3), Some((4.0, 2.0, 6.0)));
        assert_eq!(stats.mspt_over(100), Some((10.5, 2.0, 30.0)));
    }

    /// Дрожание таймера ОС не считается опозданием: интервалы чередуются
    /// (47 и 63 мс) при верной средней частоте.
    #[test]
    fn timer_jitter_is_not_late() {
        let mut stats = TickStats::new();
        for i in 0..200 {
            stats.record(0.05, if i % 2 == 0 { 52.0 } else { 55.0 });
        }
        assert_eq!(stats.late(), 0, "запас 10 % покрывает пробуждение таймера");
    }

    /// Устойчивый провал виден: тики идут по 100 мс — это TPS 10.
    #[test]
    fn sustained_slowdown_is_late() {
        let mut stats = TickStats::new();
        for _ in 0..40 {
            stats.record(80.0, 100.0);
        }
        assert_eq!(stats.late(), 40);
        let window = stats.window(40).unwrap();
        assert!((window.tps - 10.0).abs() < 1e-9);
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let mut stats = TickStats::new();
        for i in 1..=100 {
            stats.record(f64::from(i), 50.0);
        }
        let window = stats.window(100).unwrap();
        assert_eq!(window.mspt_p50, 50.0);
        assert_eq!(window.mspt_p95, 95.0);
        assert_eq!(window.mspt_p99, 99.0);
        assert_eq!(window.mspt_max, 100.0);
    }

    #[test]
    fn window_matches_total_order_with_special_values() {
        let mut stats = TickStats::new();
        for value in [f64::INFINITY, 0.25, -0.0, 0.0, f64::NAN, -7.0, 1e-12, 0.1] {
            stats.record(value, 50.0);
        }
        for ticks in 1..=stats.samples.len() {
            let mut reference: Vec<_> = stats
                .samples
                .iter()
                .skip(stats.samples.len() - ticks)
                .map(|s| s.work)
                .collect();
            reference.sort_by(f64::total_cmp);
            let window = stats.window(ticks).unwrap();
            let avg = reference.iter().sum::<f64>() / ticks as f64;
            assert_eq!(window.mspt_avg.to_bits(), avg.to_bits());
            assert_eq!(
                window.mspt_p50.to_bits(),
                percentile(&reference, 50.0).to_bits()
            );
            assert_eq!(
                window.mspt_p95.to_bits(),
                percentile(&reference, 95.0).to_bits()
            );
            assert_eq!(
                window.mspt_p99.to_bits(),
                percentile(&reference, 99.0).to_bits()
            );
            assert_eq!(window.mspt_max.to_bits(), reference[ticks - 1].to_bits());
        }
    }

    #[test]
    fn ring_buffer_keeps_fifteen_minutes() {
        let mut stats = TickStats::new();
        for i in 0..(WINDOW_TICKS + 500) {
            stats.record(f64::from(i as u32 % 7), 50.0);
        }
        assert_eq!(stats.samples.len(), WINDOW_TICKS);
        assert_eq!(stats.total(), WINDOW_TICKS as u64 + 500);
    }

    #[test]
    fn freeze_and_steps() {
        let mut stats = TickStats::new();
        assert!(!stats.take_step());
        stats.request_steps(3);
        assert!(stats.frozen());
        assert!(stats.take_step());
        assert!(stats.take_step());
        assert!(stats.take_step());
        assert!(!stats.take_step());
    }

    #[test]
    fn sprint_counts_down() {
        let mut stats = TickStats::new();
        stats.set_frozen(true);
        assert!(!stats.start_sprint(2));
        // На время прогона мир оттаивает.
        assert!(!stats.frozen());
        assert!(!stats.sprint_done());
        for _ in 0..2 {
            assert!(stats.take_sprint());
            stats.record(5.0, 5.0);
        }
        assert!(!stats.take_sprint());
        assert!(stats.sprint_done());
        assert_eq!(stats.finish_sprint(), Some((200, 5.0)));
        assert!(stats.frozen());
        assert_eq!(stats.finish_sprint(), None);
        stats.start_sprint(5);
        assert!(stats.start_sprint(5), "прежний прогон прерван");
    }

    #[test]
    fn faster_rate_still_reports_above_twenty() {
        let mut stats = TickStats::new();
        stats.set_rate(40.0);
        stats.record(1.0, 25.0);
        assert_eq!(stats.line(), "TPS: 40.0 MSPT: 1.0 interval: 25.0 ms");
    }
}
