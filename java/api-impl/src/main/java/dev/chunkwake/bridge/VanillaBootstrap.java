package dev.chunkwake.bridge;

import java.io.PrintStream;
import java.util.concurrent.CompletableFuture;
import java.util.logging.Level;
import java.util.logging.Logger;

/**
 * Подготовка ванильных классов в JVM плагинов.
 *
 * <p>Классы {@code net.minecraft.*} лежат в classpath ({@code game-classes.jar}),
 * но без {@code Bootstrap.bootStrap()} падают с «Not bootstrapped». Плагины,
 * которые зовут NMS (commonnetworking, voicechat и т. п.), ждут готовые
 * классы — как на Paper, где бутстрап делает сам сервер до загрузки плагинов.
 *
 * <p>Реестры, блоки и предметы у моста свои ({@code BuiltInRegistries} из
 * {@code chunkwake-api.jar}): их данные приходят из Rust. Ванильный бутстрап
 * поверх них не проходит — он заполняет ванильные реестры, — поэтому с ними
 * выставляется только признак готовности. Целиком он идёт, когда реестры
 * тоже ванильные.
 *
 * <p>Полный бутстрап занимает несколько секунд, поэтому идёт в своём потоке сразу
 * после старта JVM, параллельно с загрузкой мира в Rust; загрузка плагинов
 * ждёт его ({@link #await()}). Ванильный бутстрап подменяет
 * {@code System.out}/{@code err} на log4j — потоки возвращаются обратно.
 */
final class VanillaBootstrap {
    private static final Logger LOG = Logger.getLogger("Chunkwake");
    private static volatile CompletableFuture<Boolean> done = CompletableFuture.completedFuture(false);

    private VanillaBootstrap() {}

    /** Запуск в фоне; без классов игры — ничего не делает. */
    static synchronized void start() {
        if (!done.isDone() || done.getNow(false)) {
            return;
        }
        ClassLoader loader = VanillaBootstrap.class.getClassLoader();
        try {
            Class.forName("net.minecraft.server.Bootstrap", false, loader);
        } catch (ClassNotFoundException | LinkageError e) {
            return;
        }
        CompletableFuture<Boolean> f = new CompletableFuture<>();
        done = f;
        Thread t = new Thread(() -> f.complete(run(loader)), "Vanilla Bootstrap");
        t.setDaemon(true);
        t.start();
    }

    private static boolean run(ClassLoader loader) {
        PrintStream out = System.out, err = System.err;
        long started = System.nanoTime();
        try {
            Class.forName("net.minecraft.SharedConstants", true, loader).getMethod("tryDetectVersion").invoke(null);
            Class<?> bootstrap = Class.forName("net.minecraft.server.Bootstrap", true, loader);
            if (ownRegistries(loader)) {
                java.lang.reflect.Field ready = bootstrap.getDeclaredField("isBootstrapped");
                ready.setAccessible(true);
                ready.setBoolean(null, true);
                return true;
            }
            bootstrap.getMethod("bootStrap").invoke(null);
            LOG.info("vanilla registries bootstrapped in " + (System.nanoTime() - started) / 1_000_000 + " ms");
            return true;
        } catch (Throwable t) {
            Throwable cause = t instanceof java.lang.reflect.InvocationTargetException i ? i.getCause() : t;
            LOG.log(Level.WARNING, "vanilla bootstrap failed; plugins using Minecraft internals may not work", cause);
            return false;
        } finally {
            System.setOut(out);
            System.setErr(err);
        }
    }

    /** Реестры моста: в отличие от ванильных, их нечем и незачем наполнять. */
    private static boolean ownRegistries(ClassLoader loader) throws ClassNotFoundException {
        Class<?> registries = Class.forName("net.minecraft.core.registries.BuiltInRegistries", false, loader);
        try {
            registries.getMethod("bootStrap");
            return false;
        } catch (NoSuchMethodException ours) {
            return true;
        }
    }

    /** Дождаться бутстрапа; {@code true} — реестры ванили подняты. */
    static boolean await() {
        return done.join();
    }
}
