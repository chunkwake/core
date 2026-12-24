package dev.chunkwake.bridge;

import io.papermc.paper.raytracing.BlockCollisionMode;
import io.papermc.paper.raytracing.PositionedRayTraceConfigurationBuilder;
import io.papermc.paper.raytracing.RayTraceTarget;
import java.util.EnumSet;
import java.util.List;
import java.util.Random;
import java.util.Set;
import java.util.function.Consumer;
import java.util.function.Predicate;
import org.bukkit.Fluid;
import org.bukkit.FluidCollisionMode;
import org.bukkit.GameEvent;
import org.bukkit.Location;
import org.bukkit.TreeType;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.data.Levelled;
import org.bukkit.block.data.Waterlogged;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LightningStrike;
import org.bukkit.entity.LivingEntity;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;
import org.bukkit.util.RayTraceResult;
import org.bukkit.util.Vector;

/** Редкие методы {@code World}: деревья, жидкости, лучи настройкой, генератор. */
interface WorldMore {
    World world();

    private String dimension() { return WorldImpl.of(world()).dim; }

    private String ask(String line) { return WorldImpl.request(world(), line).trim(); }

    // --- чанки и сведения о мире ---

    default org.bukkit.ChunkSnapshot getEmptyChunkSnapshot(int x, int z, boolean biome, boolean climate) {
        return new EmptyChunk(world(), x, z);
    }

    default int getTileEntityCount() {
        int n = 0;
        for (org.bukkit.Chunk chunk : world().getLoadedChunks()) {
            n += chunk.getTileEntities(false).length;
        }
        return n;
    }

    default boolean hasBonusChest() { return false; }

    /** {@code ServerLevel.findLightningRod}: ближайший громоотвод под открытым небом в 128 блоках. */
    default Location findLightningTarget(Location at) {
        World world = world();
        Location top = world.getHighestBlockAt(at).getLocation().add(0, 1, 0);
        var column = org.bukkit.util.BoundingBox.of(top, top.clone().add(1, 0, 1)).expand(3);
        column.expand(0, 0, 0, 0, Math.max(0, world.getMaxHeight() - column.getMaxY()), 0);
        return world.getNearbyEntities(column, e -> e instanceof LivingEntity && !e.isDead()
                        && e.getLocation().getBlock().getLightFromSky() == 15)
                .stream().findAny().map(e -> e.getLocation().getBlock().getLocation()).orElse(top);
    }

    // --- спавн ---

    @SuppressWarnings("unchecked")
    default <T extends LivingEntity> T spawn(Location at, Class<? extends LivingEntity> type, SpawnReason reason,
            boolean randomize, Consumer<? super T> init) {
        return (T) world().spawn(at, (Class<T>) type, reason, init);
    }

    default boolean setSpawnLocation(int x, int y, int z, float angle) { return world().setSpawnLocation(x, y, z); }

    // --- деревья ---

    /** {@code CraftTreeType.toFeature}. */
    private static String feature(TreeType type, boolean normal) {
        return switch (type.name()) {
            case "BIG_TREE" -> "fancy_oak";
            case "REDWOOD" -> "spruce";
            case "TALL_REDWOOD" -> "pine";
            case "JUNGLE" -> "mega_jungle_tree";
            case "SMALL_JUNGLE" -> "jungle_tree_no_vine";
            case "COCOA_TREE" -> "jungle_tree";
            case "JUNGLE_BUSH" -> "jungle_bush";
            case "RED_MUSHROOM" -> "huge_red_mushroom";
            case "BROWN_MUSHROOM" -> "huge_brown_mushroom";
            case "SWAMP" -> "swamp_oak";
            case "MEGA_REDWOOD" -> "mega_spruce";
            case "TALL_BIRCH" -> "super_birch_bees_0002";
            case "CRIMSON_FUNGUS" -> normal ? "crimson_fungus_planted" : "crimson_fungus";
            case "WARPED_FUNGUS" -> normal ? "warped_fungus_planted" : "warped_fungus";
            case "AZALEA" -> "azalea_tree";
            case "TREE" -> "oak";
            case "POPLAR" -> "red_poplar";
            // `birch`, `acacia`, `dark_oak`, `mega_pine`, `mangrove`, `cherry`, `pale_oak`…
            default -> type.name().toLowerCase(java.util.Locale.ROOT);
        };
    }

    default boolean generateTree(Location at, TreeType type) {
        return ask("blk tree " + at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ() + " "
                + feature(type, world().getEnvironment() == World.Environment.NORMAL)).trim().equals("1");
    }

    default boolean generateTree(Location at, Random random, TreeType type) { return generateTree(at, type); }

    default boolean generateTree(Location at, Random random, TreeType type, Consumer<? super BlockState> each) {
        return generateTree(at, random, type, (Predicate<? super BlockState>) state -> {
            if (each != null) {
                each.accept(state);
            }
            return true;
        });
    }

    /** Блоки дерева показываются плагину после роста; отказ возвращает прежний блок. */
    default boolean generateTree(Location at, Random random, TreeType type, Predicate<? super BlockState> keep) {
        World w = world();
        int r = 8;
        int bottom = Math.max(w.getMinHeight(), at.getBlockY() - 4);
        int top = Math.min(w.getMaxHeight() - 1, at.getBlockY() + 40);
        var before = new java.util.HashMap<Long, BlockData>();
        forBox(at, r, bottom, top, b -> before.put(b.getBlockKey(), b.getBlockData()));
        if (!generateTree(at, type)) {
            return false;
        }
        forBox(at, r, bottom, top, b -> {
            BlockData was = before.get(b.getBlockKey());
            if (!was.equals(b.getBlockData()) && !keep.test(b.getState())) {
                b.setBlockData(was, false);
            }
        });
        return true;
    }

    private static void forBox(Location at, int r, int bottom, int top, Consumer<Block> each) {
        for (int x = at.getBlockX() - r; x <= at.getBlockX() + r; x++) {
            for (int z = at.getBlockZ() - r; z <= at.getBlockZ() + r; z++) {
                for (int y = bottom; y <= top; y++) {
                    each.accept(at.getWorld().getBlockAt(x, y, z));
                }
            }
        }
    }

    // --- жидкости ---

    default io.papermc.paper.block.fluid.FluidData getFluidData(int x, int y, int z) {
        return new FluidImpl(world().getBlockAt(x, y, z).getBlockData()).api();
    }

    /** {@code PaperFluidData}: вид, уровень и источник по состоянию блока. */
    record FluidImpl(BlockData data) {
        io.papermc.paper.block.fluid.FluidData api() {
            return Stub.of(io.papermc.paper.block.fluid.FluidData.class, this);
        }

        private boolean lava() { return data.getMaterial() == org.bukkit.Material.LAVA; }

        private boolean soaked() {
            return switch (data.getMaterial()) {
                case BUBBLE_COLUMN, KELP, KELP_PLANT, SEAGRASS, TALL_SEAGRASS -> true;
                default -> data instanceof Waterlogged w && w.isWaterlogged();
            };
        }

        private boolean liquid() { return lava() || data.getMaterial() == org.bukkit.Material.WATER; }

        /** Уровень блока: 0 — источник, 8 и выше — падает. */
        private int raw() { return liquid() && data instanceof Levelled l ? l.getLevel() : 0; }

        public Fluid getFluidType() {
            if (!liquid() && !soaked()) {
                return Fluid.EMPTY;
            }
            return lava() ? isSource() ? Fluid.LAVA : Fluid.FLOWING_LAVA
                    : isSource() ? Fluid.WATER : Fluid.FLOWING_WATER;
        }

        public boolean isSource() { return (liquid() || soaked()) && raw() == 0; }

        public int getLevel() {
            return !liquid() && !soaked() ? 0 : raw() == 0 || raw() >= 8 ? 8 : 8 - raw();
        }

        public float computeHeight(Location at) {
            var above = new FluidImpl(at.getBlock().getRelative(0, 1, 0).getBlockData());
            boolean same = above.liquid() || above.soaked();
            return same && above.lava() == lava() ? 1.0F : getLevel() / 9.0F;
        }

        /** {@code FlowingFluid.getFlow}: к более низким соседям. */
        public Vector computeFlowDirection(Location at) {
            double x = 0;
            double z = 0;
            float own = getLevel() / 9.0F;
            for (var side : List.of(org.bukkit.block.BlockFace.NORTH, org.bukkit.block.BlockFace.SOUTH,
                    org.bukkit.block.BlockFace.WEST, org.bukkit.block.BlockFace.EAST)) {
                Block next = at.getBlock().getRelative(side);
                var f = new FluidImpl(next.getBlockData());
                float drop = 0;
                if (f.getLevel() > 0 && f.lava() == lava()) {
                    drop = own - f.getLevel() / 9.0F;
                } else if (!next.isSolid()) {
                    var below = new FluidImpl(next.getRelative(0, -1, 0).getBlockData());
                    if (below.getLevel() > 0 && below.lava() == lava()) {
                        drop = own - (below.getLevel() / 9.0F - 8.0F / 9.0F);
                    }
                }
                x += side.getModX() * drop;
                z += side.getModZ() * drop;
            }
            Vector flow = new Vector(x, raw() >= 8 ? -6 : 0, z);
            return flow.lengthSquared() < 1e-8 ? new Vector() : flow.normalize();
        }
    }

    // --- лучи ---

    default RayTraceResult rayTrace(Consumer<PositionedRayTraceConfigurationBuilder> setup) {
        Ray ray = new Ray();
        setup.accept(ray);
        if (ray.start == null || ray.direction == null || ray.targets.isEmpty()) {
            throw new IllegalStateException("start, direction and targets must be set");
        }
        boolean passable = ray.ignorePassable || ray.collision == BlockCollisionMode.COLLIDER;
        World w = world();
        RayTraceResult block = !ray.targets.contains(RayTraceTarget.BLOCK) ? null : w.rayTraceBlocks(
                io.papermc.paper.math.Position.fine(ray.start), ray.direction, ray.max, ray.fluid, passable, ray.blocks);
        if (!ray.targets.contains(RayTraceTarget.ENTITY)) {
            return block;
        }
        double max = block == null ? ray.max : block.getHitPosition().distance(ray.start.toVector());
        RayTraceResult entity = w.rayTraceEntities(ray.start, ray.direction, max, ray.size, ray.entities);
        return entity != null ? entity : block;
    }

    final class Ray implements PositionedRayTraceConfigurationBuilder {
        private Location start;
        private Vector direction;
        private double max;
        private double size;
        private FluidCollisionMode fluid = FluidCollisionMode.NEVER;
        private BlockCollisionMode collision = BlockCollisionMode.OUTLINE;
        private boolean ignorePassable;
        private Predicate<? super Entity> entities;
        private Predicate<? super Block> blocks;
        private final Set<RayTraceTarget> targets = EnumSet.noneOf(RayTraceTarget.class);

        public Ray start(Location v) { start = v; return this; }
        public Ray direction(Vector v) { direction = v; return this; }
        public Ray maxDistance(double v) { max = v; return this; }
        public Ray fluidCollisionMode(FluidCollisionMode v) { fluid = v; return this; }
        public Ray blockCollisionMode(BlockCollisionMode v) { collision = v; return this; }
        public Ray ignorePassableBlocks(boolean v) { ignorePassable = v; return this; }
        public Ray raySize(double v) { size = v; return this; }
        public Ray entityFilter(Predicate<? super Entity> v) { entities = v; return this; }
        public Ray blockFilter(Predicate<? super Block> v) { blocks = v; return this; }
        public Ray targets(RayTraceTarget first, RayTraceTarget... others) {
            targets.clear();
            targets.add(first);
            targets.addAll(List.of(others));
            return this;
        }
    }

    // --- прочее ---

    default void sendGameEvent(Entity source, GameEvent event, Vector at) {
        ask("blk emit " + at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ() + " " + event.getKey());
    }

    /** Кадр чанка заново всем, кто его видит. */
    default boolean refreshChunk(int x, int z) {
        return world().isChunkLoaded(x, z) && ask("blk refresh " + x + " 0 " + z).trim().equals("1");
    }

    default org.bukkit.generator.ChunkGenerator getGenerator() { return ChunkGeneratorHost.generator(dimension()); }

    default org.bukkit.generator.BiomeProvider getBiomeProvider() { return ChunkGeneratorHost.biomes(dimension()); }

    default List<org.bukkit.generator.BlockPopulator> getPopulators() {
        return ChunkGeneratorHost.populators(dimension());
    }

    default Set<org.bukkit.FeatureFlag> getFeatureFlags() { return Set.of(org.bukkit.FeatureFlag.VANILLA); }

    default World.Spigot spigot() {
        return new World.Spigot() {
            @Override
            public LightningStrike strikeLightning(Location at, boolean silent) { return world().strikeLightning(at); }

            @Override
            public LightningStrike strikeLightningEffect(Location at, boolean silent) {
                return world().strikeLightningEffect(at);
            }
        };
    }
}
