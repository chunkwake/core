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
        many(out, server, world);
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

    /** То, что плагины зовут каждый тик: счётчики, поиск и чтение сущностей. В мире 200 свиней и 200 сундуков. */
    private static void many(Consumer<String> out, Server server, World world) {
        for (int i = 0; i < 200; i++) {
            world.spawn(new Location(world, i % 20 * 2, -60, i / 20 * 2), org.bukkit.entity.Pig.class, p -> p.setAI(false));
            world.getBlockAt(i % 20, -50, i / 20).setType(Material.CHEST, false);
        }
        var pig = world.getEntitiesByClass(org.bukkit.entity.Pig.class).iterator().next();
        var display = world.spawn(pig.getLocation(), org.bukkit.entity.BlockDisplay.class);
        Location mid = new Location(world, 20, -59, 10);
        var key = new org.bukkit.NamespacedKey("probe", "bench");
        var uuid = pig.getUniqueId();
        var item = new org.bukkit.inventory.ItemStack(Material.DIAMOND_SWORD);
        item.editMeta(m -> m.setDisplayName("bench"));
        one(out, "Server.getWorlds", i -> server.getWorlds().size());
        one(out, "Server.getWorld(name)", i -> server.getWorld("world").hashCode());
        one(out, "Server.getOnlinePlayers", i -> server.getOnlinePlayers().size());
        one(out, "Server.getEntity(uuid)", i -> server.getEntity(uuid).getEntityId());
        one(out, "World.getChunkCount", i -> world.getChunkCount());
        one(out, "World.getEntityCount", i -> world.getEntityCount());
        one(out, "World.getTileEntityCount", i -> world.getTileEntityCount());
        one(out, "World.getLoadedChunks", i -> world.getLoadedChunks().length);
        one(out, "World.isChunkLoaded", i -> world.isChunkLoaded(i & 3, 0) ? 1 : 0);
        one(out, "World.getChunkAt", i -> world.getChunkAt(i & 3, 0).getX());
        one(out, "World.getPlayers", i -> world.getPlayers().size());
        one(out, "World.getEntities", i -> world.getEntities().size());
        one(out, "World.getLivingEntities", i -> world.getLivingEntities().size());
        one(out, "World.getEntitiesByClass", i -> world.getEntitiesByClass(org.bukkit.entity.Pig.class).size());
        one(out, "World.getNearbyEntities(8)", i -> world.getNearbyEntities(mid, 8, 8, 8).size());
        one(out, "World.getNearbyPlayers(8)", i -> world.getNearbyPlayers(mid, 8).size());
        one(out, "World.rayTraceBlocks", i -> {
            var hit = world.rayTraceBlocks(mid, new org.bukkit.util.Vector(1, -0.1, 0), 20);
            return hit == null ? 0 : 1;
        });
        one(out, "World.getHighestBlockYAt", i -> world.getHighestBlockYAt(i & 15, 3));
        one(out, "World.getTime", i -> world.getTime());
        one(out, "World.hasStorm", i -> world.hasStorm() ? 1 : 0);
        one(out, "World.getGameRuleValue", i -> world.getGameRuleValue(org.bukkit.GameRule.DO_MOB_SPAWNING) ? 1 : 0);
        one(out, "World.spawnParticle", i -> {
            world.spawnParticle(org.bukkit.Particle.FLAME, mid, 1);
            return 1;
        });
        one(out, "Chunk.getEntities", i -> world.getChunkAt(1, 0).getEntities().length);
        one(out, "Chunk.getTileEntities", i -> world.getChunkAt(0, 0).getTileEntities(false).length);
        one(out, "Block.getState(chest)", i -> world.getBlockAt(0, -50, 0).getState(false).getX());
        one(out, "Block.getLightLevel", i -> world.getBlockAt(i & 15, -60, 0).getLightLevel());
        one(out, "Block.isPassable", i -> world.getBlockAt(i & 15, -60, 0).isPassable() ? 1 : 0);
        one(out, "Entity.getLocation", i -> pig.getLocation().getBlockX());
        one(out, "Entity.isValid", i -> pig.isValid() ? 1 : 0);
        one(out, "Entity.getHealth", i -> (long) pig.getHealth());
        one(out, "Entity.getScoreboardTags", i -> pig.getScoreboardTags().size());
        one(out, "Entity.PDC.has", i -> pig.getPersistentDataContainer()
                .has(key, org.bukkit.persistence.PersistentDataType.BYTE) ? 1 : 0);
        one(out, "Entity.customName", i -> pig.customName() == null ? 0 : 1);
        one(out, "Entity.getVelocity", i -> (long) pig.getVelocity().getX());
        one(out, "Mob.getTarget", i -> pig.getTarget() == null ? 0 : 1);
        one(out, "Entity.teleport", i -> pig.teleport(mid) ? 1 : 0);
        one(out, "Display.setTransformation", i -> {
            display.setTransformation(new org.bukkit.util.Transformation(new org.joml.Vector3f(i & 7, 0, 0),
                    new org.joml.Quaternionf(), new org.joml.Vector3f(1), new org.joml.Quaternionf()));
            return 1;
        });
        one(out, "ItemStack.clone", i -> item.clone().getAmount());
        one(out, "ItemStack.getItemMeta", i -> item.getItemMeta().hashCode());
        one(out, "ItemStack.isSimilar", i -> item.isSimilar(item.clone()) ? 1 : 0);
        world.getPlayers().stream().findFirst().ifPresent(p -> {
            p.getInventory().setItemInMainHand(item);
            one(out, "Player.getItemInMainHand", i -> p.getInventory().getItemInMainHand().getAmount());
            one(out, "Player.getContents", i -> p.getInventory().getContents().length);
            one(out, "Player.PDC.has", i -> p.getPersistentDataContainer()
                    .has(key, org.bukkit.persistence.PersistentDataType.BYTE) ? 1 : 0);
            one(out, "Player.getGameMode", i -> p.getGameMode().ordinal());
            one(out, "Player.getPotionEffects", i -> p.getActivePotionEffects().size());
            one(out, "Player.isSneaking", i -> p.isSneaking() ? 1 : 0);
            one(out, "Player.sendActionBar", i -> {
                p.sendActionBar(net.kyori.adventure.text.Component.text("bench"));
                return 1;
            });
            one(out, "Player.getTargetBlockExact", i -> p.getTargetBlockExact(20) == null ? 0 : 1);
        });
        world.getEntitiesByClass(org.bukkit.entity.Pig.class).forEach(org.bukkit.entity.Entity::remove);
        display.remove();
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
