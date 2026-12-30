package dev.chunkwake.eventprobe;

import java.util.List;
import java.util.Map;
import java.util.Random;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Consumer;
import java.util.function.Predicate;
import org.bukkit.GameMode;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.TreeType;
import org.bukkit.World;
import org.bukkit.WorldCreator;
import org.bukkit.block.BlockState;
import org.bukkit.entity.Player;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerMoveEvent;
import org.bukkit.generator.BlockPopulator;
import org.bukkit.generator.ChunkGenerator;
import org.bukkit.generator.LimitedRegion;
import org.bukkit.generator.WorldInfo;
import org.bukkit.plugin.Plugin;

/**
 * Комната ожидания в пустом мире: вошедший переносится на площадку генератора,
 * не может сойти с места и через пять секунд возвращается туда, где вошёл.
 * {@code CHUNKWAKE_LIMBO_PROBE=1}, бот — {@code limbo_probe}.
 */
final class LimboCheck implements Listener {
    private static final int FLOOR = 64;

    private final Plugin plugin;
    private final Consumer<String> out;
    private final World limbo;
    private final Set<UUID> held = ConcurrentHashMap.newKeySet();

    LimboCheck(Plugin plugin, Consumer<String> out) {
        this.plugin = plugin;
        this.out = out;
        this.limbo = new WorldCreator("probe_limbo").generator(new Platform()).generateStructures(false)
                .createWorld();
        // Соседний мир после комнаты: её `World` обязан остаться тем же.
        new WorldCreator("probe_other").generator(new Platform()).createWorld();
        World again = new WorldCreator("probe_limbo").seed(1).createWorld();
        out.accept("limbo same world " + (limbo == plugin.getServer().getWorld("probe_limbo") && again == limbo
                ? "ok" : "failed"));
        for (int[] at : new int[][] {{0, 0}, {-2, -2}, {2, 2}, {3, 0}}) {
            Material want = at[0] == 3 ? Material.AIR : Material.POLISHED_DEEPSLATE;
            Material got = limbo.getBlockAt(at[0], FLOOR, at[1]).getType();
            out.accept("limbo floor " + at[0] + " " + at[1] + (got == want ? " ok" : " failed: " + got));
        }
        trees();
    }

    /** Каждый {@code TreeType} через {@code LimitedRegion}: по дереву на чанк, корень в его центре. */
    private void trees() {
        World forest = new WorldCreator("probe_forest").generator(new Forest()).generateStructures(false)
                .createWorld();
        TreeType[] types = TreeType.values();
        long start = System.nanoTime();
        for (int i = 0; i < types.length; i++) {
            forest.getChunkAt(i * 3, 0);
        }
        long ms = (System.nanoTime() - start) / 1_000_000;
        for (int i = 0; i < types.length; i++) {
            int blocks = 0;
            for (int x = -12; x <= 12; x++) {
                for (int z = -12; z <= 12; z++) {
                    for (int y = FLOOR + 1; y < FLOOR + 45; y++) {
                        blocks += forest.getBlockAt(i * 48 + 8 + x, y, 8 + z).isEmpty() ? 0 : 1;
                    }
                }
            }
            String said = Forest.GROWN.get(i * 3);
            out.accept("forest " + types[i] + (blocks > 3 && "true".equals(said) ? " ok " : " failed ")
                    + blocks + " " + said);
        }
        out.accept("forest " + types.length + " chunks in " + ms + " ms");
        // Живой мир: отбор видит дерево раньше мира.
        int[] seen = new int[1];
        Location at = new Location(forest, 24 + 8, FLOOR + 1, 200);
        boolean grown = forest.generateTree(at, new Random(1), TreeType.TREE,
                (Predicate<? super BlockState>) state -> {
                    seen[0]++;
                    return false;
                });
        out.accept("forest dry run " + (grown && seen[0] > 20 && at.getBlock().isEmpty() ? "ok " : "failed ") + seen[0]);
    }

    @EventHandler
    public void onJoin(PlayerJoinEvent event) {
        Player player = event.getPlayer();
        Location home = player.getLocation();
        held.add(player.getUniqueId());
        player.setGameMode(GameMode.ADVENTURE);
        out.accept("limbo enter " + player.teleport(new Location(limbo, 0.5, FLOOR + 1, 0.5)) + " from " + home);
        var scheduler = plugin.getServer().getScheduler();
        scheduler.runTaskLaterAsynchronously(plugin, () -> scheduler.runTask(plugin, () -> {
            out.accept("limbo known " + (player.getWorld().equals(limbo) ? "ok " : "failed ")
                    + player.getLocation());
            held.remove(player.getUniqueId());
            player.setGameMode(GameMode.SURVIVAL);
            player.setHealth(player.getHealth());
            out.accept("limbo release " + player.teleport(home) + " now " + player.getWorld().getName());
            for (int tick : new int[] {1, 5, 20, 60}) {
                scheduler.runTaskLater(plugin, () -> {
                    Location at = player.getLocation();
                    boolean back = at.getWorld().equals(home.getWorld()) && at.distance(home) < 3 && !player.isDead();
                    out.accept("limbo +" + tick + (back ? " ok " : " failed ") + at);
                }, tick);
            }
        }), 100);
    }

    @EventHandler
    public void onMove(PlayerMoveEvent event) {
        if (held.contains(event.getPlayer().getUniqueId())) {
            event.setCancelled(true);
        }
    }

    /** Земля и по дереву на каждый третий чанк. */
    private static final class Forest extends ChunkGenerator {
        static final Map<Integer, String> GROWN = new ConcurrentHashMap<>();

        @Override
        public void generateSurface(WorldInfo info, Random random, int cx, int cz, ChunkData data) {
            TreeType type = cx % 3 == 0 ? type(cx) : null;
            Material soil = type == TreeType.CRIMSON_FUNGUS ? Material.CRIMSON_NYLIUM
                    : type == TreeType.WARPED_FUNGUS ? Material.WARPED_NYLIUM : Material.GRASS_BLOCK;
            data.setRegion(0, FLOOR - 3, 0, 16, FLOOR, 16, Material.DIRT);
            data.setRegion(0, FLOOR, 0, 16, FLOOR + 1, 16, soil);
        }

        private static TreeType type(int cx) {
            int i = cx / 3;
            return cx >= 0 && i < TreeType.values().length ? TreeType.values()[i] : null;
        }

        @Override
        public List<BlockPopulator> getDefaultPopulators(World world) {
            return List.of(new BlockPopulator() {
                @Override
                public void populate(WorldInfo info, Random random, int cx, int cz, LimitedRegion region) {
                    TreeType type = cz == 0 && cx % 3 == 0 ? type(cx) : null;
                    if (type == null) {
                        return;
                    }
                    Location at = new Location(null, cx * 16 + 8, FLOOR + 1, 8);
                    boolean grown = false;
                    // Крупные деревья отказывают на части сидов, как в ваниле.
                    for (int i = 0; i < 20 && !grown; i++) {
                        grown = region.generateTree(at, random, type);
                    }
                    GROWN.put(cx, String.valueOf(grown));
                }
            });
        }

        @Override public boolean shouldGenerateDecorations() { return false; }
        @Override public boolean shouldGenerateMobs() { return false; }
        @Override public boolean shouldGenerateStructures() { return false; }
    }

    /** Площадка 5×5. Флаги ванильных стадий выключены, свои методы Paper зовёт всё равно. */
    private static final class Platform extends ChunkGenerator {
        @Override
        public void generateNoise(WorldInfo info, Random random, int cx, int cz, ChunkData data) {
            for (int x = 0; x < 16; x++) {
                for (int z = 0; z < 16; z++) {
                    if (Math.abs((cx << 4) + x) <= 2 && Math.abs((cz << 4) + z) <= 2) {
                        data.setBlock(x, FLOOR, z, Material.POLISHED_DEEPSLATE);
                    }
                }
            }
        }

        @Override public boolean shouldGenerateNoise() { return false; }
        @Override public boolean shouldGenerateSurface() { return false; }
        @Override public boolean shouldGenerateCaves() { return false; }
        @Override public boolean shouldGenerateDecorations() { return false; }
        @Override public boolean shouldGenerateMobs() { return false; }
        @Override public boolean shouldGenerateStructures() { return false; }
    }
}
