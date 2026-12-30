package dev.chunkwake.bridge;

import java.util.concurrent.PriorityBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.BooleanSupplier;
import java.util.function.Consumer;

/**
 * Загрузка чанков вне главного потока ({@code ChunkTaskScheduler.scheduleChunkLoad}).
 *
 * <p>Чтение с диска и генерация идут на рабочих потоках, ответ приходит в тике
 * сервера. Срочные чанки обгоняют обычные, остальные — в порядке запросов.
 */
final class AsyncChunks {
    private AsyncChunks() {}

    private record Job(boolean urgent, long number, Runnable body) implements Runnable, Comparable<Job> {
        @Override public void run() { body.run(); }

        @Override public int compareTo(Job other) {
            return urgent != other.urgent ? (urgent ? -1 : 1) : Long.compare(number, other.number);
        }
    }

    private static final AtomicLong NUMBERS = new AtomicLong();
    private static final AtomicInteger THREADS = new AtomicInteger();
    private static final ThreadPoolExecutor WORKERS = workers();

    private static ThreadPoolExecutor workers() {
        // Большая часть ядер остаётся тику и генерации вокруг игроков.
        int count = Math.clamp(Runtime.getRuntime().availableProcessors() / 4, 1, 4);
        var pool = new ThreadPoolExecutor(count, count, 5, TimeUnit.SECONDS, new PriorityBlockingQueue<>(), body -> {
            Thread thread = new Thread(body, "Chunk Loader " + THREADS.incrementAndGet());
            thread.setDaemon(true);
            return thread;
        });
        pool.allowCoreThreadTimeOut(true);
        return pool;
    }

    /** {@code load} — на рабочем потоке; {@code done} с его ответом — через {@code main}. */
    static void submit(boolean urgent, BooleanSupplier load, Consumer<Runnable> main, Consumer<Boolean> done) {
        WORKERS.execute(new Job(urgent, NUMBERS.incrementAndGet(), () -> {
            boolean present = false;
            try {
                present = load.getAsBoolean();
            } catch (Throwable t) {
                Bridge.log(1, "Async chunk load failed: " + t);
            }
            boolean loaded = present;
            main.accept(() -> done.accept(loaded));
        }));
    }
}
