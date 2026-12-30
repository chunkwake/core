package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.Collection;
import java.util.Iterator;
import java.util.List;
import java.util.function.Predicate;
import org.bukkit.FluidCollisionMode;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.entity.Entity;
import org.bukkit.util.BoundingBox;
import org.bukkit.util.RayTraceResult;
import org.bukkit.util.Vector;

/** Лучи по блокам и сущностям, как {@code CraftWorld.rayTrace*} и {@code BlockGetter.clip}. */
final class RayTracing {
    private RayTracing() {}

    private static void check(Location start, Vector direction, double max) {
        if (start == null) {
            throw new IllegalArgumentException("Start location cannot be null");
        }
        start.checkFinite();
        if (direction == null) {
            throw new IllegalArgumentException("Direction cannot be null");
        }
        direction.checkFinite();
        if (!(direction.lengthSquared() > 0)) {
            throw new IllegalArgumentException("Direction's magnitude must be greater than 0");
        }
        if (Double.isNaN(max)) {
            throw new IllegalArgumentException("maxDistance cannot be NaN");
        }
    }

    /**
     * Ближайший блок на луче: {@code ignorePassable} берёт коробки коллизии,
     * иначе контур ({@code ClipContext.Block.COLLIDER}/{@code OUTLINE}).
     */
    static RayTraceResult blocks(World world, Location start, Vector direction, double max,
            FluidCollisionMode fluid, boolean ignorePassable, Predicate<? super Block> canCollide) {
        check(start, direction, max);
        if (fluid == null) {
            throw new IllegalArgumentException("FluidCollisionMode cannot be null");
        }
        if (start.getWorld() != null && start.getWorld() != world) {
            throw new IllegalArgumentException("Start location is in a different world");
        }
        if (max < 0.0) {
            return null;
        }
        Vector from = start.toVector();
        Vector dir = direction.clone().normalize();
        for (Iterator<int[]> cells = cells(from, dir, max); cells.hasNext();) {
            int[] c = cells.next();
            Block block = new BlockImpl(world, c[0], c[1], c[2], null).api;
            String state = BlockStates.spec(BlockStates.at(world, c[0], c[1], c[2]));
            if (state.isEmpty() || state.equals("minecraft:air")) {
                continue;
            }
            if (canCollide != null && !canCollide.test(block)) {
                continue;
            }
            RayTraceResult hit = block(world, block, state, from, dir, max, fluid, ignorePassable);
            if (hit != null) {
                return hit;
            }
        }
        return null;
    }

    /** Пересечение с формой и жидкостью одного блока. */
    static RayTraceResult block(World world, Block block, String state, Vector from, Vector dir, double max,
            FluidCollisionMode fluid, boolean ignorePassable) {
        BlockInfo info = BlockInfo.of(state);
        List<BoundingBox> boxes = ignorePassable ? info.collision() : info.outline();
        double fluidHeight = fluid == FluidCollisionMode.NEVER ? 0
                : fluidHeight(world, block, state, fluid == FluidCollisionMode.SOURCE_ONLY);
        RayTraceResult best = null;
        double bestSq = Double.MAX_VALUE;
        for (int i = 0; i <= boxes.size(); i++) {
            BoundingBox box;
            if (i < boxes.size()) {
                box = boxes.get(i).clone();
            } else if (fluidHeight > 0) {
                box = new BoundingBox(0, 0, 0, 1, fluidHeight, 1);
            } else {
                break;
            }
            RayTraceResult hit = box.shift(block.getX(), block.getY(), block.getZ()).rayTrace(from, dir, max);
            if (hit != null) {
                double sq = hit.getHitPosition().distanceSquared(from);
                if (sq < bestSq) {
                    bestSq = sq;
                    best = new RayTraceResult(hit.getHitPosition(), block, hit.getHitBlockFace());
                }
            }
        }
        return best;
    }

    /** {@code FluidState.getShape}: 0 — жидкости нет (или не источник при SOURCE_ONLY). */
    private static double fluidHeight(World world, Block block, String state, boolean sourceOnly) {
        String kind = fluidKind(state);
        if (kind == null) {
            return 0;
        }
        int level = level(state);
        if (sourceOnly && level != 0) {
            return 0;
        }
        String above = BlockStates.spec(BlockStates.at(world,
                block.getX(), block.getY() + 1, block.getZ()));
        if (kind.equals(fluidKind(above))) {
            return 1;
        }
        return level == 0 || level >= 8 ? 8 / 9.0 : (8 - level) / 9.0;
    }

    static String fluidKind(String state) {
        if (state.startsWith("minecraft:water") || state.contains("waterlogged=true")
                || state.startsWith("minecraft:bubble_column") || state.startsWith("minecraft:seagrass")
                || state.startsWith("minecraft:tall_seagrass") || state.startsWith("minecraft:kelp")) {
            return "water";
        }
        return state.startsWith("minecraft:lava[") || state.equals("minecraft:lava") ? "lava" : null;
    }

    private static int level(String state) {
        if (!state.startsWith("minecraft:water[") && !state.startsWith("minecraft:lava[")) {
            return 0;
        }
        int at = state.indexOf("level=");
        int end = state.indexOf(']', at);
        return at < 0 ? 0 : Integer.parseInt(state.substring(at + 6, end));
    }

    /** Клетки луча по порядку ({@code BlockGetter.traverseBlocks}). */
    static Iterator<int[]> cells(Vector from, Vector dir, double max) {
        double[] o = {from.getX(), from.getY(), from.getZ()};
        double[] d = {dir.getX(), dir.getY(), dir.getZ()};
        int[] cell = new int[3];
        int[] step = new int[3];
        double[] next = new double[3];
        double[] delta = new double[3];
        for (int i = 0; i < 3; i++) {
            cell[i] = (int) Math.floor(o[i]);
            step[i] = d[i] > 0 ? 1 : d[i] < 0 ? -1 : 0;
            delta[i] = step[i] == 0 ? Double.POSITIVE_INFINITY : Math.abs(1 / d[i]);
            double frac = step[i] > 0 ? cell[i] + 1 - o[i] : o[i] - cell[i];
            next[i] = step[i] == 0 ? Double.POSITIVE_INFINITY : frac * delta[i];
        }
        return new Iterator<>() {
            private boolean done;
            private int count;

            @Override
            public boolean hasNext() {
                return !done;
            }

            @Override
            public int[] next() {
                int[] out = cell.clone();
                int axis = next[0] < next[1] ? (next[0] < next[2] ? 0 : 2) : (next[1] < next[2] ? 1 : 2);
                // Предел на случай бесконечной дистанции.
                if (next[axis] > max || ++count >= 4096) {
                    done = true;
                } else {
                    cell[axis] += step[axis];
                    next[axis] += delta[axis];
                }
                return out;
            }
        };
    }

    static RayTraceResult entities(World world, Location start, Vector direction, double max, double raySize,
            Predicate<? super Entity> filter) {
        check(start, direction, max);
        if (start.getWorld() != null && start.getWorld() != world) {
            throw new IllegalArgumentException("Start location is in a different world");
        }
        if (max < 0.0) {
            return null;
        }
        Vector from = start.toVector();
        Vector dir = direction.clone().normalize();
        // Бесконечный луч: дальше симуляции сущностей всё равно нет.
        double reach = Math.min(max, 512);
        BoundingBox search = BoundingBox.of(from, from).expandDirectional(dir.clone().multiply(reach))
                .expand(raySize + 4);
        RayTraceResult best = null;
        double bestSq = Double.MAX_VALUE;
        EntityBoxes.Snapshot boxes = new EntityBoxes.Snapshot(world, search);
        for (Entity entity : within(world, search)) {
            if (filter != null && !filter.test(entity)) {
                continue;
            }
            RayTraceResult hit = boxes.of(entity).expand(raySize).rayTrace(from, dir, max);
            if (hit != null) {
                double sq = hit.getHitPosition().distanceSquared(from);
                if (sq < bestSq) {
                    bestSq = sq;
                    best = new RayTraceResult(hit.getHitPosition(), entity, hit.getHitBlockFace());
                }
            }
        }
        return best;
    }

    static Collection<Entity> within(World world, BoundingBox box) {
        Location center = box.getCenter().toLocation(world);
        return new ArrayList<>(world.getNearbyEntities(center, box.getWidthX() / 2, box.getHeight() / 2,
                box.getWidthZ() / 2));
    }

    /** Блоки и сущности: сущность засчитывается только ближе блока. */
    static RayTraceResult both(World world, Location start, Vector direction, double max,
            FluidCollisionMode fluid, boolean ignorePassable, double raySize, Predicate<? super Entity> entities,
            Predicate<? super Block> blocks) {
        RayTraceResult block = blocks(world, start, direction, max, fluid, ignorePassable, blocks);
        double reach = block == null ? max : start.toVector().distance(block.getHitPosition());
        RayTraceResult entity = entities(world, start, direction, reach, raySize, entities);
        return entity != null ? entity : block;
    }

    // --- взгляд живой сущности (`CraftLivingEntity`) ---

    private static List<Block> lineOfSight(Location eye, java.util.Set<org.bukkit.Material> transparent,
            int maxDistance, int maxLength) {
        if (maxDistance > 120) {
            maxDistance = 120;
        }
        List<Block> blocks = new ArrayList<>();
        Iterator<Block> itr = new org.bukkit.util.BlockIterator(eye.getWorld(), eye.toVector(), eye.getDirection(),
                0, maxDistance);
        while (itr.hasNext()) {
            Block block = itr.next();
            blocks.add(block);
            if (maxLength != 0 && blocks.size() > maxLength) {
                blocks.remove(0);
            }
            org.bukkit.Material type = block.getType();
            if (transparent == null ? !type.isAir() : !transparent.contains(type)) {
                break;
            }
        }
        return blocks;
    }

    static List<Block> lineOfSight(Location eye, java.util.Set<org.bukkit.Material> transparent, int maxDistance) {
        return lineOfSight(eye, transparent, maxDistance, 0);
    }

    static Block targetBlock(Location eye, java.util.Set<org.bukkit.Material> transparent, int maxDistance) {
        List<Block> blocks = lineOfSight(eye, transparent, maxDistance, 1);
        return blocks.isEmpty() ? null : blocks.get(0);
    }

    static List<Block> lastTwo(Location eye, java.util.Set<org.bukkit.Material> transparent, int maxDistance) {
        return lineOfSight(eye, transparent, maxDistance, 2);
    }

    static RayTraceResult sightBlocks(Location eye, double max, FluidCollisionMode fluid) {
        return blocks(eye.getWorld(), eye, eye.getDirection(), max, fluid, false, null);
    }

    static RayTraceResult sightEntities(Entity self, Location eye, int max, boolean ignoreBlocks) {
        if (max < 1 || max > 120) {
            throw new IllegalArgumentException("Max distance must be between 1 and 120");
        }
        Predicate<Entity> filter = e -> !e.getUniqueId().equals(self.getUniqueId()) && pickable(e);
        RayTraceResult entity = entities(eye.getWorld(), eye, eye.getDirection(), max, 0, filter);
        if (entity == null || ignoreBlocks) {
            return entity;
        }
        RayTraceResult block = sightBlocks(eye, max, FluidCollisionMode.NEVER);
        Vector from = eye.toVector();
        return block != null && block.getHitPosition().distanceSquared(from)
                < entity.getHitPosition().distanceSquared(from) ? null : entity;
    }

    /** {@code Entity.isPickable}: предметы, сферы и стрелы взглядом не выбираются. */
    private static boolean pickable(Entity e) {
        org.bukkit.entity.EntityType type = e.getType();
        if (e instanceof org.bukkit.entity.Player p && p.getGameMode() == org.bukkit.GameMode.SPECTATOR) {
            return false;
        }
        return switch (type.getKey().getKey()) {
            case "item", "experience_orb", "arrow", "spectral_arrow", "trident", "area_effect_cloud",
                    "lightning_bolt", "text_display", "item_display", "block_display", "marker" -> false;
            default -> true;
        };
    }

    /** {@code LivingEntity.hasLineOfSight}: 128 блоков, коллизия без жидкостей. */
    static boolean clearPath(Location from, Location to) {
        if (from.getWorld() != to.getWorld()) {
            return false;
        }
        Vector d = to.toVector().subtract(from.toVector());
        double length = d.length();
        if (length > 128) {
            return false;
        }
        return length < 1.0e-9
                || blocks(from.getWorld(), from, d, length, FluidCollisionMode.NEVER, true, null) == null;
    }
}
