package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.StringReader;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import org.bukkit.plugin.IllegalPluginAccessException;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.scheduler.BukkitTask;
import org.junit.jupiter.api.Test;

/** Сроки, порядок и отмена — как у {@code CraftScheduler} и {@code CraftAsyncScheduler}. */
class SchedulerTest {
    private final Scheduler ticks = new Scheduler();

    private static Plugin plugin(boolean enabled) throws Exception {
        return Stub.of(Plugin.class, new PaperCommandsTest.FakePlugin(
                new PluginDescriptionFile(new StringReader("name: P\nversion: 1\nmain: p.P\n")), enabled));
    }

    /** Асинхронная задача из {@code onEnable} не обгоняет сам {@code onEnable}. */
    @Test
    void asyncTaskWaitsForTheTick() throws Exception {
        CountDownLatch ran = new CountDownLatch(1);
        ticks.runTaskAsynchronously(plugin(true), ran::countDown);
        assertFalse(ran.await(150, TimeUnit.MILLISECONDS));
        ticks.tick();
        assertTrue(ran.await(5, TimeUnit.SECONDS));
    }

    /** Задержки 0 и 1 — оба следующий тик; период отсчитывается от запуска. */
    @Test
    void delaysCountFromTheLastTick() throws Exception {
        Plugin p = plugin(true);
        List<String> log = new ArrayList<>();
        int[] tick = {0};
        ticks.runTaskLater(p, () -> log.add("two@" + tick[0]), 2);
        ticks.runTaskLater(p, () -> log.add("one@" + tick[0]), 1);
        ticks.runTask(p, () -> log.add("zero@" + tick[0]));
        ticks.runTaskTimer(p, () -> log.add("timer@" + tick[0]), 1, 2);
        for (tick[0] = 1; tick[0] <= 3; tick[0]++) {
            ticks.tick();
        }
        assertEquals(List.of("zero@1", "one@1", "timer@1", "two@2", "timer@3"), log);
    }

    /** {@code CraftScheduler} разбирает очередь после каждой задачи. */
    @Test
    void taskFromATaskRunsInTheSameTick() throws Exception {
        Plugin p = plugin(true);
        AtomicInteger inner = new AtomicInteger();
        ticks.runTask(p, () -> ticks.runTask(p, () -> inner.incrementAndGet()));
        ticks.tick();
        assertEquals(1, inner.get());
    }

    @Test
    void cancelTasksReachesAsyncOnes() throws Exception {
        Plugin p = plugin(true);
        AtomicInteger runs = new AtomicInteger();
        BukkitTask async = ticks.runTaskTimerAsynchronously(p, runs::incrementAndGet, 1, 1);
        BukkitTask sync = ticks.runTaskLater(p, runs::incrementAndGet, 1);
        assertTrue(ticks.isQueued(async.getTaskId()) && ticks.isQueued(sync.getTaskId()));
        assertEquals(List.of(async, sync), ticks.getPendingTasks());
        ticks.cancelTasks(p);
        assertFalse(ticks.isQueued(async.getTaskId()) || ticks.isQueued(sync.getTaskId()));
        ticks.tick();
        Thread.sleep(50);
        assertEquals(0, runs.get());
        assertEquals(List.of(), ticks.getPendingTasks());
    }

    @Test
    void currentlyRunningIsTheTaskItself() throws Exception {
        Plugin p = plugin(true);
        boolean[] inside = new boolean[1];
        BukkitTask[] self = new BukkitTask[1];
        self[0] = ticks.runTask(p, () -> inside[0] = ticks.isCurrentlyRunning(self[0].getTaskId()));
        ticks.tick();
        assertTrue(inside[0]);
        assertFalse(ticks.isCurrentlyRunning(self[0].getTaskId()));
    }

    @Test
    void disabledPluginGetsThePaperException() throws Exception {
        Plugin off = plugin(false);
        assertThrows(IllegalPluginAccessException.class, () -> ticks.runTask(off, () -> { }));
        assertThrows(IllegalPluginAccessException.class, () -> ticks.runTaskAsynchronously(off, () -> { }));
    }

    /** До ответа Rust предметы известны из поставки: {@code Material} запоминает первый ответ. */
    @Test
    void itemsAreKnownBeforeTheServerAnswers() {
        Registries.loadDefaultItems();
        assertTrue(org.bukkit.Material.GLASS.isItem());
        assertFalse(org.bukkit.Material.WATER.isItem());
        assertEquals(1, ItemDefaults.number("minecraft:diamond_sword", "max_stack_size", 64));
        assertEquals(16, ItemDefaults.number("minecraft:ender_pearl", "max_stack_size", 64));
    }
}
