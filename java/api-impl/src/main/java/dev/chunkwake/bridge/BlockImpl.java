package dev.chunkwake.bridge;

import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;

/** {@link Block}: живой блок мира (тип читается из Rust; {@code key} — снимок события). */
final class BlockImpl {
    private static final Class<?>[] TYPES = {Block.class, org.bukkit.craftbukkit.block.CraftBlock.class};
    final Block api = (Block) Stub.ofAll(TYPES, this);
    private final World world;
    private final int x, y, z;
    /** Ключ блока на момент события, например {@code minecraft:stone}; {@code null} — читать из мира. */
    private final String key;

    BlockImpl(World world, int x, int y, int z, String key) {
        this.world = world;
        this.x = x;
        this.y = y;
        this.z = z;
        this.key = key;
    }

    private void ensureChunk() {
        WorldImpl impl = WorldImpl.of(world);
        if (impl != null) {
            impl.ensureChunk(x, z);
        }
    }

    public int getX() { return x; }
    public int getY() { return y; }
    public int getZ() { return z; }
    public World getWorld() { return world; }
    public Location getLocation() { return new Location(world, x, y, z); }
    public Block getRelative(int dx, int dy, int dz) { return new BlockImpl(world, x + dx, y + dy, z + dz, null).api; }
    public Block getRelative(BlockFace f) { return getRelative(f.getModX(), f.getModY(), f.getModZ()); }
    public Block getRelative(BlockFace f, int n) {
        return getRelative(f.getModX() * n, f.getModY() * n, f.getModZ() * n);
    }

    public Material getType() {
        ensureChunk();
        Object custom = customState();
        if (custom != null) {
            org.bukkit.block.data.BlockData data = engineBlockData(custom);
            if (data != null) {
                return data.getMaterial();
            }
            return Material.BRICKS;
        }
        if (key == null) {
            return BlockStates.material(BlockStates.at(world, x, y, z));
        }
        Material m = key.isEmpty() ? null : Material.matchMaterial(key);
        return m == null ? Material.AIR : m;
    }

    /** NMS-состояние из Java-оверлея мира (CE пишет туда через LevelWriter). */
    private net.minecraft.world.level.block.state.BlockState nmsState() {
        WorldImpl impl = WorldImpl.of(world);
        if (impl == null) {
            return null;
        }
        return impl.getHandle().getBlockState(new net.minecraft.core.BlockPos(x, y, z));
    }

    /** ClassLoader плагина CraftEngine (API-классы не видны системному). */
    private static ClassLoader craftEngineLoader() {
        try {
            org.bukkit.plugin.Plugin plugin =
                    org.bukkit.Bukkit.getPluginManager().getPlugin("CraftEngine");
            if (plugin != null) {
                return plugin.getClass().getClassLoader();
            }
        } catch (Throwable ignored) {
            // CE не загружен
        }
        return null;
    }

    /** Custom-состояние CraftEngine в Java-оверлее NMS-мира, если есть. */
    private Object customState() {
        ClassLoader loader = craftEngineLoader();
        if (loader == null) {
            return null;
        }
        Object state = engineState(loader);
        if (state != null) {
            record(state);
            return state;
        }
        // Рестарт: оверлей пуст, но блок был сохранён CustomBlockStore.
        WorldImpl impl = WorldImpl.of(world);
        if (impl != null) {
            net.minecraft.world.level.block.state.BlockState restored =
                    impl.restoreCustomBlock(new net.minecraft.core.BlockPos(x, y, z));
            if (restored != null) {
                state = engineState(loader);
                if (state != null) {
                    record(state);
                    return state;
                }
            }
        }
        return null;
    }

    private Object engineState(ClassLoader loader) {
        try {
            Class<?> api = Class.forName(
                    "net.momirealms.craftengine.bukkit.api.CraftEngineBlocks", false, loader);
            return api.getMethod("getCustomBlockState", Block.class).invoke(null, this.api);
        } catch (Throwable t) {
            return null;
        }
    }

    private void record(Object state) {
        WorldImpl impl = WorldImpl.of(world);
        if (impl == null) {
            return;
        }
        // Храним полное CE-состояние, включая свойства (facing/lit/age...),
        // а не только id block definition.
        CustomBlockStore.record(impl.dim, new net.minecraft.core.BlockPos(x, y, z),
                String.valueOf(state));
    }

    private static org.bukkit.block.data.BlockData engineBlockData(Object state) {
        ClassLoader loader = craftEngineLoader();
        if (loader == null) {
            return null;
        }
        try {
            Class<?> api = Class.forName(
                    "net.momirealms.craftengine.bukkit.api.CraftEngineBlocks", false, loader);
            Class<?> immutable = Class.forName(
                    "net.momirealms.craftengine.core.block.ImmutableBlockState", false, loader);
            return (org.bukkit.block.data.BlockData) api
                    .getMethod("getBukkitBlockData", immutable).invoke(null, state);
        } catch (Throwable ignored) {
            return null;
        }
    }

    public boolean isEmpty() { return getType().isAir(); }

    public org.bukkit.Chunk getChunk() { return world.getChunkAt(x >> 4, z >> 4); }

    /** Устаревший legacy data byte (CraftMagicNumbers). */
    @Deprecated
    public byte getData() {
        return (byte) ChunkSnapshotImpl.legacyData(getBlockData());
    }

    public org.bukkit.block.Biome getBiome() {
        String key = WorldImpl.request(world, "biome " + x + " " + y + " " + z).trim();
        if (key.isEmpty()) {
            return org.bukkit.block.Biome.PLAINS;
        }
        org.bukkit.NamespacedKey id = org.bukkit.NamespacedKey.fromString(key);
        org.bukkit.block.Biome biome =
                id == null ? null : org.bukkit.Registry.BIOME.get(id);
        return biome == null ? org.bukkit.block.Biome.PLAINS : biome;
    }

    public boolean isLiquid() {
        Material type = getType();
        return type == Material.WATER || type == Material.LAVA;
    }

    public void setType(Material type) { setType(type, true); }

    /** Состояние по умолчанию для типа; с физикой соседи (редстоун) обновятся в тике. */
    public void setType(Material type, boolean physics) {
        if (!type.isBlock()) {
            throw new IllegalArgumentException("Material " + type + " is not a block");
        }
        ensureChunk();
        BlockStates.set(world, x, y, z, type.getKey().toString(), physics);
    }

    public org.bukkit.block.data.BlockData getBlockData() {
        ensureChunk();
        Object custom = customState();
        if (custom != null) {
            org.bukkit.block.data.BlockData data = engineBlockData(custom);
            if (data != null) {
                return data;
            }
        }
        return BlockDataImpl.parse(BlockStates.spec(BlockStates.at(world, x, y, z)));
    }

    private String stateString() {
        ensureChunk();
        String s = BlockStates.spec(BlockStates.at(world, x, y, z));
        return s.isEmpty() ? "minecraft:air" : s;
    }

    /** Свойства состояния из {@code block_traits.csv}. */
    private BlockInfo info() {
        return BlockInfo.of(stateString());
    }

    private String blk(String op, String arg) {
        return WorldImpl.request(world, "blk " + op + " " + x + " " + y + " " + z
                + (arg.isEmpty() ? "" : " " + arg));
    }

    /** Коллизия: у custom-блока CE берём форму его visual/carrier-состояния. */
    public org.bukkit.util.VoxelShape getCollisionShape() {
        Object custom = customState();
        if (custom != null) {
            try {
                Object visual = custom.getClass().getMethod("visualBlockState").invoke(custom);
                Object raw = visual.getClass().getMethod("minecraftState").invoke(visual);
                if (raw instanceof net.minecraft.world.level.block.state.BlockState state) {
                    return VoxelShapeImpl.of(CustomShapes.collision(state));
                }
            } catch (Throwable ignored) {
                // fallback ниже
            }
            return VoxelShapeImpl.fullCube();
        }
        return VoxelShapeImpl.of(info().collision());
    }

    /** Охватывающий прямоугольник контура в координатах мира; пустой — нулевой. */
    public org.bukkit.util.BoundingBox getBoundingBox() {
        if (customState() != null) {
            return new org.bukkit.util.BoundingBox(x, y, z, x + 1, y + 1, z + 1);
        }
        org.bukkit.util.BoundingBox union = null;
        for (var box : info().outline()) {
            union = union == null ? box.clone() : union.union(box);
        }
        return union == null ? new org.bukkit.util.BoundingBox() : union.shift(x, y, z);
    }

    public org.bukkit.util.RayTraceResult rayTrace(Location start, org.bukkit.util.Vector direction,
            double maxDistance, org.bukkit.FluidCollisionMode fluid) {
        if (start == null || direction == null || fluid == null) {
            throw new IllegalArgumentException("arguments cannot be null");
        }
        if (start.getWorld() != world) {
            throw new IllegalArgumentException("Start location is in a different world");
        }
        start.checkFinite();
        direction.checkFinite();
        if (!(direction.lengthSquared() > 0)) {
            throw new IllegalArgumentException("Direction's magnitude must be greater than 0");
        }
        if (maxDistance < 0.0) {
            return null;
        }
        return RayTracing.block(world, api, stateString(), start.toVector(), direction.clone().normalize(),
                maxDistance, fluid, false);
    }

    public boolean isSolid() { return info().is(BlockInfo.SOLID); }
    public boolean isBuildable() { return info().is(BlockInfo.SOLID); }
    public boolean isBurnable() { return info().is(BlockInfo.BURNABLE); }
    public boolean isReplaceable() { return info().is(BlockInfo.REPLACEABLE); }
    public boolean isCollidable() { return info().is(BlockInfo.COLLIDABLE); }
    public boolean isSuffocating() { return info().is(BlockInfo.SUFFOCATING); }
    public boolean isPassable() { return info().collision().isEmpty(); }

    public org.bukkit.block.PistonMoveReaction getPistonMoveReaction() {
        return switch (info().piston()) {
            case "PUSH" -> org.bukkit.block.PistonMoveReaction.PUSH_ONLY;
            case "POPPED" -> org.bukkit.block.PistonMoveReaction.BREAK;
            case "IMMOVEABLE" -> org.bukkit.block.PistonMoveReaction.BLOCK;
            case "IGNORE_ENTITY" -> org.bukkit.block.PistonMoveReaction.IGNORE;
            default -> org.bukkit.block.PistonMoveReaction.MOVE;
        };
    }

    public org.bukkit.SoundGroup getBlockSoundGroup() {
        return Sounds.group(info().sound());
    }

    public com.destroystokyo.paper.block.BlockSoundGroup getSoundGroup() {
        org.bukkit.SoundGroup g = getBlockSoundGroup();
        return Stub.of(com.destroystokyo.paper.block.BlockSoundGroup.class, g);
    }

    /** Группа звуков {@code SoundType}: громкость, тон и пять звуков. */
    static final class Sounds {
        private Sounds() {}

        static org.bukkit.SoundGroup group(String[] s) {
            if (s.length < 7) {
                return null;
            }
            return new org.bukkit.SoundGroup() {
                public float getVolume() { return Float.parseFloat(s[0]); }
                public float getPitch() { return Float.parseFloat(s[1]); }
                public org.bukkit.Sound getBreakSound() { return sound(s[2]); }
                public org.bukkit.Sound getStepSound() { return sound(s[3]); }
                public org.bukkit.Sound getPlaceSound() { return sound(s[4]); }
                public org.bukkit.Sound getHitSound() { return sound(s[5]); }
                public org.bukkit.Sound getFallSound() { return sound(s[6]); }
            };
        }

        private static org.bukkit.Sound sound(String key) {
            return org.bukkit.Registry.SOUNDS.get(org.bukkit.NamespacedKey.fromString(key));
        }
    }

    public String translationKey() { return getType().translationKey(); }
    public String getTranslationKey() { return translationKey(); }

    private String[] climate() {
        return blk("climate", "").split(" ");
    }

    public double getTemperature() { return Float.parseFloat(climate()[0]); }
    public double getHumidity() { return Float.parseFloat(climate()[2]); }
    public org.bukkit.block.Biome getComputedBiome() { return getBiome(); }

    public void setBiome(org.bukkit.block.Biome biome) {
        if (biome == null) {
            throw new IllegalArgumentException("biome cannot be null");
        }
        world.setBiome(x, y, z, biome);
    }

    // --- редстоун ({@code CraftBlock}) ---

    /** Строки: прямой сигнал и сигнал соседей; затем по шести сторонам. */
    private int[][] redstone() {
        String[] lines = blk("redstone", "").split("\n");
        int[][] out = new int[lines.length][];
        for (int i = 0; i < lines.length; i++) {
            String[] f = lines[i].split(" ");
            out[i] = new int[f.length];
            for (int k = 0; k < f.length; k++) {
                out[i][k] = Integer.parseInt(f[k]);
            }
        }
        return out;
    }

    /** Порядок {@code Direction}: вниз, вверх, север, юг, запад, восток. */
    private static int side(BlockFace face) {
        return switch (face) {
            case DOWN -> 0;
            case UP -> 1;
            case NORTH -> 2;
            case SOUTH -> 3;
            case WEST -> 4;
            case EAST -> 5;
            default -> -1;
        };
    }

    private static int cartesian(BlockFace face) {
        int d = face == null ? -1 : side(face);
        if (d < 0) {
            throw new IllegalArgumentException(face + " is not a valid cartesian face");
        }
        return d;
    }

    public boolean isBlockPowered() { return redstone()[0][0] > 0; }
    public boolean isBlockIndirectlyPowered() { return redstone()[0][1] > 0; }
    public boolean isBlockFacePowered(BlockFace face) { return redstone()[1 + cartesian(face)][0] > 0; }
    public boolean isBlockFaceIndirectlyPowered(BlockFace face) {
        int[] f = redstone()[1 + cartesian(face)];
        return f[0] > 0 || f[2] > 0;
    }

    public int getBlockPower(BlockFace face) {
        if (face == null) {
            throw new IllegalArgumentException("face cannot be null");
        }
        int[][] r = redstone();
        int power = 0;
        for (int d = 0; d < 6; d++) {
            if ((face == BlockFace.SELF || side(face) == d) && r[1 + d][1] > 0 && r[1 + d][2] >= 0) {
                power = Math.max(power, r[1 + d][2]);
            }
        }
        if (power != 0) {
            return power;
        }
        boolean powered = face == BlockFace.SELF ? r[0][1] > 0
                : r[1 + cartesian(face)][0] > 0 || r[1 + cartesian(face)][2] > 0;
        return powered ? 15 : 0;
    }

    public int getBlockPower() { return getBlockPower(BlockFace.SELF); }

    public BlockFace getFace(Block other) {
        for (BlockFace face : BlockFace.values()) {
            if (x + face.getModX() == other.getX() && y + face.getModY() == other.getY()
                    && z + face.getModZ() == other.getZ()) {
                return face;
            }
        }
        return null;
    }

    public Location getLocation(Location into) {
        if (into != null) {
            into.setWorld(world);
            into.set(x, y, z);
            into.setRotation(0, 0);
        }
        return into;
    }

    public boolean applyBoneMeal(BlockFace face) {
        cartesian(face);
        ensureChunk();
        return "1".equals(blk("bonemeal", ""));
    }

    /** Скорость инструмента и {@code hasCorrectToolForDrops} для этого блока. */
    private String[] tool(org.bukkit.inventory.ItemStack item) {
        String line = item == null || item.getType().isAir() ? "-" : StackImpl.line(item);
        return blk("tool", line == null ? "-" : line).split(" ");
    }

    public boolean isPreferredTool(org.bukkit.inventory.ItemStack tool) {
        if (tool == null) {
            throw new IllegalArgumentException("tool cannot be null");
        }
        return "1".equals(tool(tool)[1]);
    }

    public boolean isValidTool(org.bukkit.inventory.ItemStack tool) { return isPreferredTool(tool); }

    public float getDestroySpeed(org.bukkit.inventory.ItemStack item, boolean considerEnchants) {
        float speed = Float.parseFloat(tool(item)[0]);
        if (considerEnchants && speed > 1.0f && item != null) {
            int level = item.getEnchantmentLevel(org.bukkit.enchantments.Enchantment.EFFICIENCY);
            if (level > 0) {
                speed += level * level + 1;
            }
        }
        return speed;
    }

    public float getDestroySpeed(org.bukkit.inventory.ItemStack item) { return getDestroySpeed(item, false); }

    public java.util.Collection<org.bukkit.inventory.ItemStack> getDrops(
            org.bukkit.inventory.ItemStack tool, org.bukkit.entity.Entity entity) {
        return getDrops(tool);
    }

    /** Дропы custom-блока через CE loot; для ванильного — сам блок. */
    public java.util.Collection<org.bukkit.inventory.ItemStack> getDrops() {
        return getDrops(new org.bukkit.inventory.ItemStack(Material.AIR));
    }

    public java.util.Collection<org.bukkit.inventory.ItemStack> getDrops(
            org.bukkit.inventory.ItemStack tool) {
        Object custom = customState();
        if (custom != null) {
            java.util.List<org.bukkit.inventory.ItemStack> out = new java.util.ArrayList<>();
            try {
                net.minecraft.world.level.storage.loot.LootParams.Builder builder =
                        new net.minecraft.world.level.storage.loot.LootParams.Builder(
                                (net.minecraft.server.level.ServerLevel) WorldImpl.of(world).getHandle());
                builder.withParameter(
                        net.minecraft.world.level.storage.loot.parameters.LootContextParams.ORIGIN,
                        new net.minecraft.world.phys.Vec3(x + 0.5, y + 0.5, z + 0.5));
                builder.withParameter(
                        net.minecraft.world.level.storage.loot.parameters.LootContextParams.TOOL,
                        org.bukkit.craftbukkit.inventory.CraftItemStack.asNMSCopy(tool));
                Object items = null;
                boolean found = false;
                for (java.lang.reflect.Method m : custom.getClass().getMethods()) {
                    if (m.getName().equals("getDrops") && m.getParameterCount() == 1
                            && m.getParameterTypes()[0].getName().endsWith("LootParams$Builder")) {
                        found = true;
                        items = m.invoke(custom, builder);
                        break;
                    }
                }
                if (!found) {
                    // ImmutableBlockState#getDrops(ContextHolder, World, Player):
                    // CE loot сам строит контекст для ore-дропа.
                    Object emptyContext = null;
                    try {
                        ClassLoader loader = custom.getClass().getClassLoader();
                        Class<?> context = Class.forName(
                                "net.momirealms.craftengine.core.plugin.context.ContextHolder",
                                true, loader);
                        emptyContext = context.getMethod("emptyImmutable").invoke(null);
                    } catch (Throwable ignored) {
                        // ниже null-context, CE может вернуть пусто
                    }
                    for (java.lang.reflect.Method m : custom.getClass().getMethods()) {
                        if (m.getName().equals("getDrops") && m.getParameterCount() == 3) {
                            found = true;
                            items = m.invoke(custom, emptyContext, null, null);
                            break;
                        }
                    }
                }
                if (items instanceof java.util.Collection<?> collection) {
                    for (Object item : collection) {
                        org.bukkit.inventory.ItemStack stack = bukkitItem(item);
                        if (stack != null && !stack.getType().isAir()) {
                            out.add(stack);
                        }
                    }
                }
            } catch (Throwable ignored) {
                // CE loot может требовать контекст игрока; не роняем API.
            }
            return out;
        }
        Material type = getType();
        return type.isAir() ? java.util.List.of()
                : java.util.List.of(new org.bukkit.inventory.ItemStack(type));
    }

    private static org.bukkit.inventory.ItemStack bukkitItem(Object item) {
        if (item == null) {
            return null;
        }
        if (item instanceof org.bukkit.inventory.ItemStack stack) {
            return stack;
        }
        try {
            java.lang.reflect.Method m = item.getClass().getMethod("getBukkitItem");
            Object value = m.invoke(item);
            if (value instanceof org.bukkit.inventory.ItemStack stack) {
                return stack;
            }
        } catch (Throwable ignored) {
            // fallback ниже
        }
        try {
            Object value = item.getClass().getMethod("platformItem").invoke(item);
            if (value instanceof org.bukkit.inventory.ItemStack stack) {
                return stack;
            }
        } catch (Throwable ignored) {
            // не Bukkit-предмет
        }
        return null;
    }

    public boolean breakNaturally() {
        return breakNaturally(new org.bukkit.inventory.ItemStack(Material.AIR));
    }

    public boolean breakNaturally(boolean effect, boolean experience) {
        return breakNaturally(null, effect, experience, false);
    }

    public boolean breakNaturally(org.bukkit.inventory.ItemStack tool, boolean effect, boolean experience) {
        return breakNaturally(tool, effect, experience, false);
    }

    /** {@code CraftBlock.breakNaturally}: осколки, добыча и опыт; клетка становится своей жидкостью. */
    public boolean breakNaturally(org.bukkit.inventory.ItemStack tool, boolean effect, boolean experience,
            boolean forceEffect) {
        if (getType().isAir()) {
            return false;
        }
        if (effect) {
            world.playEffect(new Location(world, x, y, z), org.bukkit.Effect.STEP_SOUND, getBlockData());
        }
        return breakNaturally(tool == null ? new org.bukkit.inventory.ItemStack(Material.AIR) : tool);
    }

    public boolean canPlace(org.bukkit.block.data.BlockData data) {
        return blk("canplace", data.getAsString()).trim().equals("1");
    }

    public float getBreakSpeed(org.bukkit.entity.Player player) {
        String speed = blk("speed", player.getUniqueId().toString()).trim();
        return speed.isEmpty() ? 0 : Float.parseFloat(speed);
    }

    public void tick() { blk("tick", "scheduled"); }
    public void randomTick() { blk("tick", "random"); }
    public void fluidTick() { blk("tick", "fluid"); }

    public boolean breakNaturally(org.bukkit.inventory.ItemStack tool) {
        java.util.Collection<org.bukkit.inventory.ItemStack> drops = getDrops(tool);
        WorldImpl.request(world, "set " + x + " " + y + " " + z + " minecraft:air 1");
        WorldImpl impl = WorldImpl.of(world);
        if (impl != null) {
            CustomBlockStore.remove(impl.dim, new net.minecraft.core.BlockPos(x, y, z));
        }
        if (impl != null) {
            impl.getHandle().setBlock(new net.minecraft.core.BlockPos(x, y, z),
                    net.minecraft.world.level.block.Blocks.AIR.defaultBlockState(), 3);
        }
        Location dropAt = new Location(world, x + 0.5, y + 0.5, z + 0.5);
        for (org.bukkit.inventory.ItemStack stack : drops) {
            try {
                world.dropItemNaturally(dropAt, stack);
            } catch (Throwable ignored) {
                // мир мог быть уже выгружен
            }
        }
        return true;
    }

    /** Свет неба и блоков одной строкой `sky block`: BlueMap рисует по нему освещение. */
    private String light() {
        return WorldImpl.request(world, "light " + x + " " + y + " " + z);
    }

    public byte getLightFromSky() {
        String line = light();
        return line.isEmpty() ? 15 : Byte.parseByte(line.substring(0, line.indexOf(' ')));
    }

    public byte getLightFromBlocks() {
        String line = light();
        return line.isEmpty() ? 0 : Byte.parseByte(line.substring(line.indexOf(' ') + 1).trim());
    }

    public byte getLightLevel() {
        return (byte) Math.max(getLightFromSky(), getLightFromBlocks());
    }

    public void setBlockData(org.bukkit.block.data.BlockData data) { setBlockData(data, true); }

    public void setBlockData(org.bukkit.block.data.BlockData data, boolean physics) {
        ensureChunk();
        BlockStates.set(world, x, y, z, data.getAsString(), physics);
    }

    /** Снимок блока с интерфейсом по виду блок-сущности. */
    public org.bukkit.block.BlockState getState() {
        ensureChunk();
        return BlockSnapshots.of(api, true);
    }

    public org.bukkit.block.BlockState getState(boolean useSnapshot) {
        ensureChunk();
        return BlockSnapshots.of(api, useSnapshot);
    }

    public void setMetadata(String k, org.bukkit.metadata.MetadataValue v) {
        Bridge.server.metadata().blocks.setMetadata(api, k, v);
    }
    public java.util.List<org.bukkit.metadata.MetadataValue> getMetadata(String k) {
        return Bridge.server.metadata().blocks.getMetadata(api, k);
    }
    public boolean hasMetadata(String k) { return Bridge.server.metadata().blocks.hasMetadata(api, k); }
    public void removeMetadata(String k, org.bukkit.plugin.Plugin owner) {
        Bridge.server.metadata().blocks.removeMetadata(api, k, owner);
    }

    @Override
    public boolean equals(Object o) {
        return o instanceof BlockImpl b && b.world == world && b.x == x && b.y == y && b.z == z;
    }

    @Override
    public int hashCode() {
        return (x * 31 + y) * 31 + z;
    }

    @Override
    public String toString() {
        return "ChunkwakeBlock{" + key + " at " + x + "," + y + "," + z + "}";
    }
}
