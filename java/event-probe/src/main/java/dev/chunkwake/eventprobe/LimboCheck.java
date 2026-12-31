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
import org.bukkit.GameRule;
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
    private final Map<UUID, Location> homes = new ConcurrentHashMap<>();
    /** Кто вышел прямо из комнаты: выход вернул его домой с вещью в руке. */
    private final Set<UUID> left = ConcurrentHashMap.newKeySet();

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
        ownSky();
        trees();
        loot();
        asyncChunks();
        // Отменённый шаг не уводит дальше порога события (1/16 блока).
        plugin.getServer().getScheduler().runTaskTimer(plugin, () -> {
            for (Player player : plugin.getServer().getOnlinePlayers()) {
                Location at = player.getLocation();
                if (held.contains(player.getUniqueId()) && at.getWorld().equals(limbo)
                        && Math.max(Math.abs(at.getX() - 0.5), Math.abs(at.getZ() - 0.5)) > 0.57) {
                    out.accept("limbo hold failed " + at);
                }
            }
        }, 1, 1);
    }

    /** Правила, время и погода комнаты не трогают основной мир, а повторный вход в неё — их самих. */
    private void ownSky() {
        World main = plugin.getServer().getWorlds().get(0);
        long age = main.getGameTime();
        main.setTime(1000);
        limbo.setGameRule(GameRule.DO_MOB_SPAWNING, false);
        limbo.setGameRule(GameRule.DO_DAYLIGHT_CYCLE, false);
        limbo.setTime(6000);
        limbo.setStorm(true);
        new WorldCreator("probe_limbo").createWorld();
        check("sky rules", !limbo.getGameRuleValue(GameRule.DO_MOB_SPAWNING)
                && !limbo.getGameRuleValue(GameRule.DO_DAYLIGHT_CYCLE)
                && main.getGameRuleValue(GameRule.DO_MOB_SPAWNING)
                && main.getGameRuleValue(GameRule.DO_DAYLIGHT_CYCLE));
        check("sky time", limbo.getTime() == 6000 && main.getTime() < 1200);
        check("sky storm", limbo.hasStorm() && !main.hasStorm());
        check("sky age", main.getGameTime() >= age && main.getGameTime() < age + 200);
        long[] start = {main.getTime()};
        plugin.getServer().getScheduler().runTaskLater(plugin, () -> check("sky frozen",
                limbo.getTime() == 6000 && main.getTime() > start[0] + 10), 40);
    }

    private void check(String what, boolean ok) {
        out.accept("limbo " + what + (ok ? " ok" : " failed"));
    }

    /** Чанк в 40 от площадки: без права создания его нет, с ним он приходит в главном потоке. */
    private void asyncChunks() {
        limbo.getChunkAtAsync(40, 40, false).thenAccept(none -> {
            out.accept("limbo async absent " + (none == null ? "ok" : "failed"));
            var next = limbo.getChunkAtAsync(40, 40);
            out.accept("limbo async deferred " + (next.isDone() ? "failed" : "ok"));
            next.thenAccept(chunk -> {
                boolean here = plugin.getServer().isPrimaryThread() && limbo.isChunkLoaded(40, 40);
                out.accept("limbo async main " + (here && chunk.getX() == 40 ? "ok" : "failed"));
                boolean now = limbo.getChunkAtAsync(40, 40).isDone();
                out.accept("limbo async loaded at once " + (now ? "ok" : "failed"));
            });
        });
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

    /** Добыча: сундук популятора и сундук, поставленный в живом мире. */
    private void loot() {
        World world = new WorldCreator("probe_loot").generator(new Loot()).generateStructures(false).createWorld();
        out.accept("loot populated " + table(world.getBlockAt(3, FLOOR + 1, 3)));
        var barrel = (org.bukkit.block.Barrel) world.getBlockAt(5, FLOOR + 1, 3).getState();
        var item = barrel.getInventory().getItem(4);
        out.accept("loot barrel " + (item != null && item.getAmount() == 7 ? "ok" : "failed " + item));
        var block = world.getBlockAt(7, FLOOR + 1, 3);
        block.setType(Material.CHEST);
        var chest = (org.bukkit.block.Chest) block.getState();
        chest.setLootTable(org.bukkit.loot.LootTables.IGLOO_CHEST.getLootTable());
        out.accept("loot placed " + chest.update(true, false) + " " + table(block));
        Location spawn = world.getSpawnLocation();
        out.accept("loot fixed spawn " + (spawn.toVector().equals(new org.bukkit.util.Vector(8, FLOOR + 1, 5))
                && spawn.getYaw() == 90 ? "ok" : "failed " + spawn));
        plugin.getServer().getScheduler().runTaskLater(plugin, () -> {
            var stands = world.getEntitiesByClass(org.bukkit.entity.ArmorStand.class);
            var stand = stands.isEmpty() ? null : stands.iterator().next();
            out.accept("loot region entity " + (stands.size() == 1 && stand.hasArms()
                    && stand.getEquipment().getHelmet().getType() == Material.IRON_HELMET ? "ok" : "failed " + stands));
        }, 20);
        var figure = world.spawn(new Location(world, 10.5, FLOOR + 1, 10.5), org.bukkit.entity.Mannequin.class, m -> {
            m.setImmovable(true);
            m.setDescription(null);
            m.setMainHand(org.bukkit.inventory.MainHand.LEFT);
            var parts = m.getSkinParts();
            parts.setHatsEnabled(false);
            m.setSkinParts(parts);
            m.getEquipment().setHelmet(new org.bukkit.inventory.ItemStack(Material.LEATHER_HELMET));
        });
        boolean set = figure.isImmovable() && figure.getDescription() == null
                && figure.getMainHand() == org.bukkit.inventory.MainHand.LEFT
                && figure.getSkinParts().getRaw() == 0x3F
                && figure.getEquipment().getHelmet().getType() == Material.LEATHER_HELMET;
        String state = figure.isImmovable() + " " + figure.getDescription() + " " + figure.getMainHand() + " "
                + figure.getSkinParts().getRaw() + " " + figure.getEquipment().getHelmet().getType();
        figure.setDescription(net.kyori.adventure.text.Component.text("Guide"));
        out.accept("loot mannequin " + (set && net.kyori.adventure.text.Component.text("Guide")
                .equals(figure.getDescription()) ? "ok" : "failed " + state));
        var before = world.getDifficulty();
        world.setDifficulty(org.bukkit.Difficulty.PEACEFUL);
        out.accept("loot difficulty " + (world.getDifficulty() == org.bukkit.Difficulty.PEACEFUL
                && limbo.getDifficulty() == before ? "ok" : "failed"));
    }

    private static String table(org.bukkit.block.Block block) {
        var table = block.getState() instanceof org.bukkit.block.Chest c ? c.getLootTable() : null;
        return table != null && table.getKey().getKey().equals("chests/igloo_chest") ? "ok" : "failed " + table;
    }

    private static final class Loot extends ChunkGenerator {
        @Override
        public Location getFixedSpawnLocation(World world, Random random) {
            return new Location(world, 8.5, FLOOR + 1, 5.5, 90, 0);
        }

        @Override
        public List<BlockPopulator> getDefaultPopulators(World world) {
            return List.of(new BlockPopulator() {
                @Override
                public void populate(WorldInfo info, Random random, int cx, int cz, LimitedRegion region) {
                    if (cx != 0 || cz != 0) {
                        return;
                    }
                    region.setType(3, FLOOR + 1, 3, Material.CHEST);
                    var chest = (org.bukkit.block.Chest) region.getBlockState(3, FLOOR + 1, 3);
                    chest.setLootTable(org.bukkit.loot.LootTables.IGLOO_CHEST.getLootTable());
                    chest.update(true, false);
                    region.setType(5, FLOOR + 1, 3, Material.BARREL);
                    var barrel = (org.bukkit.block.Barrel) region.getBlockState(5, FLOOR + 1, 3);
                    barrel.getInventory().setItem(4, new org.bukkit.inventory.ItemStack(Material.DIAMOND, 7));
                    barrel.update(true, false);
                    region.spawn(new Location(null, 12.5, FLOOR + 1, 3.5), org.bukkit.entity.ArmorStand.class, stand -> {
                        stand.setArms(true);
                        stand.getEquipment().setHelmet(new org.bukkit.inventory.ItemStack(Material.IRON_HELMET));
                    });
                }
            });
        }
    }

    @EventHandler
    public void onJoin(PlayerJoinEvent event) {
        Player player = event.getPlayer();
        Location home = player.getLocation();
        if (left.remove(player.getUniqueId())) {
            var item = player.getInventory().getItem(0);
            boolean kept = home.getWorld().equals(homes.get(player.getUniqueId()).getWorld())
                    && home.distance(homes.get(player.getUniqueId())) < 3
                    && player.getGameMode() == GameMode.SURVIVAL
                    && item != null && item.getType() == Material.DIAMOND && item.getAmount() == 5;
            out.accept("limbo after quit " + (kept ? "ok " : "failed ") + home + " " + player.getGameMode() + " " + item);
        }
        homes.put(player.getUniqueId(), home);
        held.add(player.getUniqueId());
        player.setGameMode(GameMode.ADVENTURE);
        out.accept("limbo enter " + player.teleport(new Location(limbo, 0.5, FLOOR + 1, 0.5)) + " from " + home);
        var scheduler = plugin.getServer().getScheduler();
        scheduler.runTaskLaterAsynchronously(plugin, () -> scheduler.runTask(plugin, () -> {
            if (!player.isOnline()) {
                return;
            }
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

    /** Вышел, не дождавшись: место, режим и вещи обязаны попасть в сохранение. */
    @EventHandler
    public void onQuit(org.bukkit.event.player.PlayerQuitEvent event) {
        Player player = event.getPlayer();
        if (!held.remove(player.getUniqueId())) {
            return;
        }
        left.add(player.getUniqueId());
        player.setGameMode(GameMode.SURVIVAL);
        player.getInventory().setItem(0, new org.bukkit.inventory.ItemStack(Material.DIAMOND, 5));
        out.accept("limbo quit " + player.teleport(homes.get(player.getUniqueId())) + " now "
                + player.getWorld().getName());
    }

    /** Стоять можно, перейти в соседний блок — нет. */
    @EventHandler
    public void onMove(PlayerMoveEvent event) {
        Location from = event.getFrom();
        Location to = event.getTo();
        boolean sameBlock = from.getBlockX() == to.getBlockX() && from.getBlockY() == to.getBlockY()
                && from.getBlockZ() == to.getBlockZ();
        if (!sameBlock && held.contains(event.getPlayer().getUniqueId())) {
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
