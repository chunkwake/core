package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import org.junit.jupiter.api.Test;

/** Чанк грузится на рабочем потоке, а ответ приходит только через очередь главного. */
class AsyncChunksTest {
    private final LinkedBlockingQueue<Runnable> main = new LinkedBlockingQueue<>();

    private void runNext() throws Exception {
        Runnable next = main.poll(5, TimeUnit.SECONDS);
        assertTrue(next != null, "ответ не пришёл");
        next.run();
    }

    @Test
    void loadsAwayFromTheCallerAndAnswersThroughMain() throws Exception {
        List<Thread> loaders = Collections.synchronizedList(new ArrayList<>());
        List<Boolean> answers = new ArrayList<>();
        AsyncChunks.submit(false, () -> loaders.add(Thread.currentThread()), main::add, answers::add);
        AsyncChunks.submit(false, () -> { throw new IllegalStateException("x"); }, main::add, answers::add);
        runNext();
        runNext();
        assertNotSame(Thread.currentThread(), loaders.getFirst());
        Collections.sort(answers);
        assertEquals(List.of(false, true), answers);
    }

    /** Пока потоки заняты, срочный чанк встаёт впереди обычных. */
    @Test
    void urgentGoesFirst() throws Exception {
        int workers = Math.clamp(Runtime.getRuntime().availableProcessors() / 4, 1, 4);
        List<CountDownLatch> gates = new ArrayList<>();
        CountDownLatch busy = new CountDownLatch(workers);
        List<String> order = Collections.synchronizedList(new ArrayList<>());
        for (int i = 0; i < workers; i++) {
            CountDownLatch gate = new CountDownLatch(1);
            gates.add(gate);
            AsyncChunks.submit(true, () -> {
                busy.countDown();
                try {
                    return gate.await(10, TimeUnit.SECONDS);
                } catch (InterruptedException e) {
                    return false;
                }
            }, main::add, ok -> { });
        }
        assertTrue(busy.await(5, TimeUnit.SECONDS));
        for (String name : List.of("first", "second")) {
            AsyncChunks.submit(false, () -> order.add(name), main::add, ok -> { });
        }
        AsyncChunks.submit(true, () -> order.add("urgent"), main::add, ok -> { });
        // Свободен один поток: очередь он разбирает по одному.
        gates.getFirst().countDown();
        for (int i = 0; i < 4; i++) {
            runNext();
        }
        gates.forEach(CountDownLatch::countDown);
        assertEquals(List.of("urgent", "first", "second"), order);
    }
}
