//! Пул генерации чанков.
//!
//! Счёт чанка (шум, биомы, свет, кодирование, сжатие) идёт на своих потоках, а не
//! в задаче сессии игрока: иначе тик делит с ним ядра и мир замирает. Потоки
//! работают с приоритетом ниже обычного, поэтому тик их вытесняет, а не наоборот.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Одна задача пула: готовая работа без параметров.
pub type Job = Box<dyn FnOnce() + Send + 'static>;

/// Очередь задач и потоки-исполнители. Живёт столько же, сколько мир.
///
/// Очередь — `crossbeam_channel` с несколькими получателями. Раньше стоял
/// `std::sync::mpsc` за общим `Mutex`, и замок держался **на время `recv()`**:
/// простаивающие потоки выстраивались в очередь на замке, а выдача задачи
/// сериализовалась через него. Здесь каждый поток забирает задачу сам.
pub struct GenPool {
    queue: crossbeam_channel::Sender<Job>,
    /// Сколько задач ещё не выполнено: по нему видно, успевает ли пул.
    pending: AtomicUsize,
    /// Предел потоков (`/top` показывает глубину пула).
    workers: usize,
    /// Потоки живут, пока есть работа: см. [`GenPool::run`].
    jobs: crossbeam_channel::Receiver<Job>,
    alive: AtomicUsize,
    idle: AtomicUsize,
}

/// Сколько поток ждёт новую задачу, прежде чем завершиться.
const IDLE: std::time::Duration = std::time::Duration::from_secs(5);

#[chunkwake_units::own_unit]
impl GenPool {
    /// До `workers` потоков; вызывающий сам оставляет ядро тику.
    ///
    /// Сами потоки заводятся под очередь и уходят без дела: каждый держит стек
    /// и кучу аллокатора, а игроки чаще стоят в готовых чанках.
    pub fn new(workers: usize) -> Arc<Self> {
        let (queue, jobs) = crossbeam_channel::unbounded::<Job>();
        Arc::new(Self {
            queue,
            pending: AtomicUsize::new(0),
            workers: workers.max(1),
            jobs,
            alive: AtomicUsize::new(0),
            idle: AtomicUsize::new(0),
        })
    }

    /// Сколько потоков генерации может быть.
    pub fn workers(&self) -> usize {
        self.workers
    }

    /// Ставит задачу в очередь. Порядок очереди — порядок отправки: ближние первыми.
    pub fn submit(self: &Arc<Self>, job: Job) {
        self.pending.fetch_add(1, Ordering::Relaxed);
        if self.queue.send(job).is_err() {
            self.pending.fetch_sub(1, Ordering::Relaxed);
            return;
        }
        // Свободных потоков меньше, чем задач в очереди, — нужен ещё один.
        if self.jobs.len() > self.idle.load(Ordering::SeqCst) && self.hire() {
            let pool = self.clone();
            let spawned = std::thread::Builder::new()
                .name("chunk-gen".into())
                .spawn(move || {
                    crate::play::background_priority();
                    pool.run();
                });
            if let Err(error) = spawned {
                self.alive.fetch_sub(1, Ordering::SeqCst);
                tracing::error!("поток генерации не запустился: {error}");
            }
        }
    }

    /// Занимает место под ещё один поток, если предел не достигнут.
    fn hire(&self) -> bool {
        let mut n = self.alive.load(Ordering::SeqCst);
        while n < self.workers {
            let set = self
                .alive
                .compare_exchange(n, n + 1, Ordering::SeqCst, Ordering::SeqCst);
            match set {
                Ok(_) => return true,
                Err(now) => n = now,
            }
        }
        false
    }

    /// Тело потока: задачи по очереди, после [`IDLE`] без дела — выход.
    fn run(&self) {
        loop {
            self.idle.fetch_add(1, Ordering::SeqCst);
            let job = self.jobs.recv_timeout(IDLE);
            self.idle.fetch_sub(1, Ordering::SeqCst);
            if let Ok(job) = job {
                // Паника одной задачи не должна уносить место в пуле.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                continue;
            }
            // Задача могла прийти, пока поток ещё числился свободным: тогда
            // `submit` никого не нанял, и забрать её должен он сам.
            self.alive.fetch_sub(1, Ordering::SeqCst);
            if self.jobs.is_empty() || !self.hire() {
                return;
            }
        }
    }

    /// Задача выполнена (или отброшена): уменьшает счётчик незавершённых.
    pub fn done(&self) {
        self.pending.fetch_sub(1, Ordering::Relaxed);
    }

    pub fn pending(&self) -> usize {
        self.pending.load(Ordering::Relaxed)
    }
}

/// Сколько потоков отдать генерации: все ядра, кроме одного под тик.
pub fn workers() -> usize {
    static CORES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let cores = *CORES.get_or_init(|| {
        std::thread::available_parallelism()
            .map(|p| p.get())
            .unwrap_or(1)
    });
    cores.saturating_sub(1).max(1)
}
