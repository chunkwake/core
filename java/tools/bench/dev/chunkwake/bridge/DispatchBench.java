package dev.chunkwake.bridge;

import java.util.UUID;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.entity.Player;

/**
 * Цена одного вызова API плагина без захода в Rust: только диспетчеризация
 * от интерфейса до делегата. Запуск описан в docs/perf.md.
 */
public final class DispatchBench {
    /** Делегат блока без моста: как BlockImpl, но с постоянными ответами. */
    public static final class FakeBlock {
        private final int x;
        FakeBlock(int x) { this.x = x; }
        public int getX() { return x; }
        public int getY() { return 64; }
        public int getZ() { return 7; }
    }

    /** Делегат мира без моста. */
    public static final class FakeWorld {
        public String getName() { return "world"; }
    }

    interface Body { long run(int n); }

    static void bench(String name, int n, Body body) {
        body.run(n);
        body.run(n);
        double best = Double.MAX_VALUE;
        long sink = 0;
        for (int i = 0; i < 7; i++) {
            long t = System.nanoTime();
            sink += body.run(n);
            best = Math.min(best, (System.nanoTime() - t) / (double) n);
        }
        System.out.printf(java.util.Locale.ROOT, "%-34s %9.1f ns%s%n", name, best, sink == 42 ? "!" : "");
    }

    public static void main(String[] args) throws Exception {
        java.lang.reflect.Field server = org.bukkit.Bukkit.class.getDeclaredField("server");
        server.setAccessible(true);
        server.set(null, Stub.of(org.bukkit.Server.class, new Object()));
        Player player = new PlayerImpl(null, UUID.randomUUID(), "bench").api;
        bench("Player.getName", 200_000, n -> {
            long s = 0;
            for (int i = 0; i < n; i++) s += player.getName().length();
            return s;
        });
        bench("Player.getUniqueId", 200_000, n -> {
            long s = 0;
            for (int i = 0; i < n; i++) s += player.getUniqueId().getLeastSignificantBits();
            return s;
        });
        Block[] blocks = new Block[64];
        for (int i = 0; i < 64; i++) blocks[i] = Stub.of(Block.class, new FakeBlock(i));
        bench("Block.getX", 2_000_000, n -> {
            long s = 0;
            for (int i = 0; i < n; i++) s += blocks[i & 63].getX();
            return s;
        });
        bench("Stub.of(Block)", 1_000_000, n -> {
            long s = 0;
            for (int i = 0; i < n; i++) s += Stub.of(Block.class, new FakeBlock(i)).getX();
            return s;
        });
        World world = new WorldApi(new FakeWorld());
        bench("World.getName", 1_000_000, n -> {
            long s = 0;
            for (int i = 0; i < n; i++) s += world.getName().length();
            return s;
        });
    }
}
