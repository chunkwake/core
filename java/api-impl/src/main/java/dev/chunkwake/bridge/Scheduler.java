package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.Callable;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Consumer;
import java.util.logging.Level;
import org.bukkit.plugin.Plugin;
import org.bukkit.scheduler.BukkitRunnable;
import org.bukkit.scheduler.BukkitScheduler;
import org.bukkit.scheduler.BukkitTask;

/**
 * {@link BukkitScheduler}: синхронные задачи выполняются в потоке плагинов по
 * тикам от Rust (20/с), асинхронные — в виртуальных потоках. Пока задач нет,
 * флаг в общей памяти сброшен и Rust не вызывает тик вовсе.
 *
 * <p>Порядок — как у {@code CraftScheduler}: срок считается от последнего
 * тика, асинхронные задачи тоже запускает тик. Поэтому всё, что плагин
 * поставил в {@code onEnable}, начнётся, только когда он включится целиком.
 */
final class Scheduler {
    final BukkitScheduler api = Stub.of(BukkitScheduler.class, this);
    private final AtomicInteger ids = new AtomicInteger();
    /** Добавления из любых потоков; разбираются в тике. */
    private final ConcurrentLinkedQueue<Task> incoming = new ConcurrentLinkedQueue<>();
    /** Только поток тика: ближайший срок первым, при равном — раньше созданная. */
    private final java.util.PriorityQueue<Task> queue = new java.util.PriorityQueue<>(
            java.util.Comparator.<Task>comparingLong(t -> t.due).thenComparingInt(t -> t.id));
    /** Живые задачи: ждут срока или выполняются. */
    private final java.util.Map<Integer, Task> live = new java.util.concurrent.ConcurrentSkipListMap<>();
    private final ExecutorService async = Executors.newVirtualThreadPerTaskExecutor();
    private volatile long now;
    /** Синхронная задача, которая выполняется прямо сейчас. */
    private volatile Task current;

    final class Task implements BukkitTask {
        final int id = ids.incrementAndGet();
        final Plugin owner;
        final Runnable body;
        final boolean isSync;
        final long period;
        long due;
        volatile boolean cancelled;
        /** Задача Folia-планировщика: не видна через {@code BukkitScheduler}. */
        boolean hidden;

        Task(Plugin owner, Runnable body, boolean isSync, long delay, long period) {
            this.owner = owner;
            this.body = body;
            this.isSync = isSync;
            this.period = period;
            this.due = now + Math.max(delay, 0);
        }

        @Override public int getTaskId() { return id; }
        @Override public Plugin getOwner() { return owner; }
        @Override public boolean isSync() { return isSync; }
        @Override public boolean isCancelled() { return cancelled; }
        @Override public void cancel() {
            cancelled = true;
            live.remove(id);
        }

        void run() {
            try {
                body.run();
            } catch (Throwable t) {
                owner.getLogger().log(Level.WARNING, "Task #" + id + " generated an exception", t);
                PluginManagerImpl.exception(new com.destroystokyo.paper.exception.ServerSchedulerException(t, this));
            }
        }
    }

    private Task schedule(Plugin plugin, Runnable body, boolean isSync, long delay, long period) {
        return submit(new Task(checked(plugin), body, isSync, delay, period));
    }

    private static Plugin checked(Plugin plugin) {
        if (plugin == null) {
            throw new IllegalArgumentException("Plugin cannot be null");
        }
        if (!plugin.isEnabled()) {
            throw new org.bukkit.plugin.IllegalPluginAccessException(
                    "Plugin attempted to register task while disabled");
        }
        return plugin;
    }

    private Task submit(Task t) {
        live.put(t.id, t);
        incoming.add(t);
        Bridge.setFlag(Bridge.FLAG_HAS_TASKS, 1);
        return t;
    }

    /** Синхронная задача Folia-планировщика: тот же тик, но вне {@code BukkitScheduler}. */
    Task scheduleHidden(Plugin plugin, Runnable body, long delay, long period) {
        // Срок Folia-задач отсчитывается от следующего тика.
        Task t = new Task(plugin, body, true, Math.max(delay, 0) + 1, period);
        t.hidden = true;
        return submit(t);
    }

    /** Идущий запуск асинхронной задачи; у частой повторяющейся их бывает несколько. */
    private record Worker(Task task, Thread thread) implements org.bukkit.scheduler.BukkitWorker {
        @Override public int getTaskId() { return task.id; }
        @Override public Plugin getOwner() { return task.owner; }
        @Override public Thread getThread() { return thread; }
    }

    private final java.util.Set<Worker> workers = java.util.concurrent.ConcurrentHashMap.newKeySet();

    /** {@code getActiveWorkers}: только идущие сейчас, как у {@code CraftAsyncScheduler}. */
    public List<org.bukkit.scheduler.BukkitWorker> getActiveWorkers() {
        return new ArrayList<>(workers);
    }

    private void runAsync(Task t) {
        if (t.cancelled) {
            return;
        }
        Worker worker = new Worker(t, Thread.currentThread());
        workers.add(worker);
        try {
            t.run();
        } finally {
            workers.remove(worker);
            if (t.period <= 0) {
                live.remove(t.id);
            }
        }
    }

    /** Дела самого моста для главного потока ({@code MinecraftServer.processQueue}). */
    private final java.util.Queue<Runnable> posted = new java.util.concurrent.ConcurrentLinkedQueue<>();

    void post(Runnable job) {
        posted.add(job);
        Bridge.setFlag(Bridge.FLAG_HAS_TASKS, 1);
    }

    /** Тик сервера: задачи, срок которых наступил, по порядку. */
    void tick() {
        now++;
        for (Runnable r; (r = posted.poll()) != null; ) {
            try {
                r.run();
            } catch (Throwable e) {
                org.bukkit.Bukkit.getLogger().log(java.util.logging.Level.SEVERE, "Main-thread job failed", e);
            }
        }
        List<Task> again = new ArrayList<>();
        // Задача без задержки, поставленная из другой, идёт в этом же тике.
        for (Task t; (t = nextReady()) != null; ) {
            if (t.cancelled) {
                continue;
            }
            if (t.isSync) {
                current = t;
                try {
                    t.run();
                } finally {
                    current = null;
                }
            } else {
                Task job = t;
                async.execute(() -> runAsync(job));
            }
            if (t.period > 0) {
                t.due = now + t.period;
                again.add(t);
            } else if (t.isSync) {
                live.remove(t.id);
            }
        }
        for (Task t : again) {
            if (!t.cancelled) {
                queue.add(t);
            }
        }
        queue.removeIf(t -> t.cancelled);
        MobGoalsImpl goals = MobGoalsImpl.INSTANCE;
        if (goals.active()) {
            goals.tick();
        }
        Bridge.setFlag(Bridge.FLAG_HAS_TASKS,
                queue.isEmpty() && incoming.isEmpty() && posted.isEmpty() && !goals.active() ? 0 : 1);
    }

    private Task nextReady() {
        for (Task t; (t = incoming.poll()) != null; ) {
            queue.add(t);
        }
        Task first = queue.peek();
        return first != null && first.due <= now ? queue.poll() : null;
    }

    // --- BukkitScheduler ---

    public BukkitTask runTask(Plugin p, Runnable r) { return schedule(p, r, true, 0, 0); }
    public BukkitTask runTask(Plugin p, BukkitRunnable r) { return runTask(p, (Runnable) r); }
    public BukkitTask runTaskLater(Plugin p, Runnable r, long d) { return schedule(p, r, true, d, 0); }
    public BukkitTask runTaskLater(Plugin p, BukkitRunnable r, long d) { return runTaskLater(p, (Runnable) r, d); }
    public BukkitTask runTaskTimer(Plugin p, Runnable r, long d, long per) { return schedule(p, r, true, d, Math.max(per, 1)); }
    public BukkitTask runTaskTimer(Plugin p, BukkitRunnable r, long d, long per) { return runTaskTimer(p, (Runnable) r, d, per); }
    public BukkitTask runTaskAsynchronously(Plugin p, Runnable r) { return schedule(p, r, false, 0, 0); }
    public BukkitTask runTaskAsynchronously(Plugin p, BukkitRunnable r) { return runTaskAsynchronously(p, (Runnable) r); }
    public BukkitTask runTaskLaterAsynchronously(Plugin p, Runnable r, long d) { return schedule(p, r, false, d, 0); }
    public BukkitTask runTaskLaterAsynchronously(Plugin p, BukkitRunnable r, long d) { return runTaskLaterAsynchronously(p, (Runnable) r, d); }
    public BukkitTask runTaskTimerAsynchronously(Plugin p, Runnable r, long d, long per) { return schedule(p, r, false, d, Math.max(per, 1)); }
    public BukkitTask runTaskTimerAsynchronously(Plugin p, BukkitRunnable r, long d, long per) { return runTaskTimerAsynchronously(p, (Runnable) r, d, per); }

    public void runTask(Plugin p, Consumer<? super BukkitTask> c) { withSelf(p, c, true, 0, 0); }
    public void runTaskLater(Plugin p, Consumer<? super BukkitTask> c, long d) { withSelf(p, c, true, d, 0); }
    public void runTaskTimer(Plugin p, Consumer<? super BukkitTask> c, long d, long per) { withSelf(p, c, true, d, Math.max(per, 1)); }
    public void runTaskAsynchronously(Plugin p, Consumer<? super BukkitTask> c) { withSelf(p, c, false, 0, 0); }
    public void runTaskLaterAsynchronously(Plugin p, Consumer<? super BukkitTask> c, long d) { withSelf(p, c, false, d, 0); }
    public void runTaskTimerAsynchronously(Plugin p, Consumer<? super BukkitTask> c, long d, long per) { withSelf(p, c, false, d, Math.max(per, 1)); }

    private void withSelf(Plugin p, Consumer<? super BukkitTask> c, boolean isSync, long d, long per) {
        // Тело может начаться до возврата submit(): сначала задача, потом очередь.
        BukkitTask[] self = new BukkitTask[1];
        Task t = new Task(checked(p), () -> c.accept(self[0]), isSync, d, per);
        self[0] = t;
        submit(t);
    }

    public int scheduleSyncDelayedTask(Plugin p, Runnable r, long d) { return runTaskLater(p, r, d).getTaskId(); }
    public int scheduleSyncDelayedTask(Plugin p, Runnable r) { return runTask(p, r).getTaskId(); }
    public int scheduleSyncRepeatingTask(Plugin p, Runnable r, long d, long per) { return runTaskTimer(p, r, d, per).getTaskId(); }
    public int scheduleAsyncDelayedTask(Plugin p, Runnable r, long d) { return runTaskLaterAsynchronously(p, r, d).getTaskId(); }
    public int scheduleAsyncDelayedTask(Plugin p, Runnable r) { return runTaskAsynchronously(p, r).getTaskId(); }
    public int scheduleAsyncRepeatingTask(Plugin p, Runnable r, long d, long per) { return runTaskTimerAsynchronously(p, r, d, per).getTaskId(); }

    public <T> Future<T> callSyncMethod(Plugin p, Callable<T> task) {
        CompletableFuture<T> f = new CompletableFuture<>();
        runTask(p, () -> {
            try {
                f.complete(task.call());
            } catch (Throwable t) {
                f.completeExceptionally(t);
            }
        });
        return f;
    }

    public void cancelTask(int id) {
        Task t = live.get(id);
        if (t != null && !t.hidden) {
            t.cancel();
        }
    }

    public void cancelTasks(Plugin p) {
        for (Task t : live.values()) {
            if (t.owner == p && !t.hidden) {
                t.cancel();
            }
        }
    }

    public boolean isQueued(int id) {
        Task t = live.get(id);
        return t != null && !t.hidden;
    }

    public boolean isCurrentlyRunning(int id) {
        Task t = current;
        return t != null && t.id == id || workers.stream().anyMatch(w -> w.task.id == id);
    }

    public List<BukkitTask> getPendingTasks() {
        List<BukkitTask> out = new ArrayList<>();
        live.values().forEach(t -> { if (!t.hidden) out.add(t); });
        return out;
    }

    public java.util.concurrent.Executor getMainThreadExecutor(Plugin p) {
        return r -> runTask(p, r);
    }
}
