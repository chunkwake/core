package dev.chunkwake.eventprobe;

import java.util.Locale;
import java.util.function.Consumer;
import java.util.function.IntToLongFunction;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.Server;
import org.bukkit.World;
import org.bukkit.entity.Player;

/** Цена частых вызовов API на живом сервере: лучший из пяти проходов, нс на вызов. */
final class ApiBench {
    private static volatile long sink;

    private ApiBench() {
    }

    static void run(Server server, Consumer<String> out) {
        World world = server.getWorlds().get(0);
        world.getChunkAt(0, 0);
        // Плоский мир прогона: трава на -61. Высоту не спрашиваем: сборки со
        // старым API отвечали на этот вопрос нулём, и сравнение было бы нечестным.
        int y = -61;
        world.getBlockAt(3, y + 40, 3).setType(Material.STONE, false);
        out.accept("check " + world.getBlockAt(3, y, 3).getType() + " " + world.getBlockAt(3, y + 40, 3).getType());
        one(out, "World.getName", i -> world.getName().length());
        one(out, "Block.getType", i -> world.getBlockAt(i & 15, y, i >> 4 & 15).getType().ordinal());
        one(out, "Block.getBlockData", i -> world.getBlockAt(i & 15, y, i >> 4 & 15).getBlockData().hashCode());
        one(out, "Block.setType(physics=false)", i -> {
            world.getBlockAt(i & 15, y + 40, i >> 4 & 15).setType((i >> 8 & 1) == 0 ? Material.STONE : Material.AIR, false);
            return 1;
        });
        world.getPlayers().stream().findFirst().ifPresent(player -> players(out, player));
    }

    private static void players(Consumer<String> out, Player player) {
        out.accept("inventory " + java.util.Arrays.toString(player.getInventory().getContents()));
        one(out, "Player.getName", i -> player.getName().length());
        one(out, "Player.getLocation", i -> player.getLocation().getBlockX());
        one(out, "Player.getHealth", i -> (long) player.getHealth());
        one(out, "Player.hasPermission", i -> player.hasPermission("probe.none") ? 1 : 0);
        one(out, "Player.getInventory.getItem", i -> player.getInventory().getItem(i % 36) == null ? 0 : 1);
        Location at = player.getLocation();
        one(out, "Player.distanceSquared", i -> (long) player.getLocation().distanceSquared(at));
    }

    /** Подбирает число повторов так, чтобы проход занял около 40 мс. */
    private static void one(Consumer<String> out, String name, IntToLongFunction body) {
        try {
            int n = 64;
            long took;
            while ((took = pass(body, n)) < 40_000_000L && n < 1 << 24) {
                n *= 2;
            }
            for (int i = 0; i < 4; i++) {
                took = Math.min(took, pass(body, n));
            }
            out.accept(String.format(Locale.ROOT, "%s %.0f ns", name, took / (double) n));
        } catch (RuntimeException e) {
            out.accept(name + " failed: " + e);
        }
    }

    private static long pass(IntToLongFunction body, int n) {
        long start = System.nanoTime();
        long sum = 0;
        for (int i = 0; i < n; i++) {
            sum += body.applyAsLong(i);
        }
        sink = sum;
        return System.nanoTime() - start;
    }
}
