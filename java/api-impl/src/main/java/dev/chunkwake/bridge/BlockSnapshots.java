package dev.chunkwake.bridge;

import com.google.gson.JsonParser;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.bukkit.Bukkit;
import org.bukkit.Chunk;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.block.data.BlockData;

/**
 * Снимки блоков, как {@code CraftBlockState}/{@code CraftBlockEntityState}:
 * данные и NBT блок-сущности берутся в момент {@code getState()}, правки живут
 * в снимке до {@code update()}. {@code getState(false)} пишет и читает сразу.
 */
final class BlockSnapshots {
    private BlockSnapshots() {}

    /** Состояние блока мира; {@code snapshot == false} — «живое». */
    static BlockState of(Block block, boolean snapshot) {
        BlockData data = block.getBlockData();
        Material type = data.getMaterial();
        if (isSign(type)) {
            org.bukkit.block.Sign sign = SignImpl.of(block);
            if (sign != null) {
                ((SignImpl) Stub.impl(sign)).live = !snapshot;
                return sign;
            }
        }
        return state(block, data, snapshot).api();
    }

    /** Снимок блока без обёртки API. */
    static State stateOf(Block block) { return state(block, block.getBlockData(), true); }

    private static State state(Block block, BlockData data, boolean snapshot) {
        State state = create(data.getMaterial());
        state.init(block, data);
        if (state instanceof Tile tile) {
            tile.live = !snapshot;
            tile.load();
        }
        return state;
    }

    /** Непоставленное состояние ({@code BlockData.createBlockState}). */
    static BlockState unplaced(BlockDataImpl data) {
        return unplaced(data.api(), new LinkedHashMap<>());
    }

    /** Непоставленное состояние с готовым NBT блок-сущности. */
    static BlockState unplaced(BlockData data, Map<String, Object> nbt) {
        State state = isSign(data.getMaterial()) ? SignImpl.unplaced(data.getMaterial(), nbt)
                : create(data.getMaterial());
        state.init(null, data);
        if (state instanceof Tile tile) {
            tile.nbt = nbt;
        }
        return state.api();
    }

    /** Снимок с заданными данными (заменённый блок в событиях). */
    static BlockState of(Block block, BlockData data) {
        State state = create(data.getMaterial());
        state.init(block, data);
        if (state instanceof Tile tile) {
            tile.nbt = new LinkedHashMap<>();
        }
        return state.api();
    }

    private static boolean isSign(Material type) {
        return type.getKey().getKey().endsWith("_sign");
    }

    /** Реализация по материалу; интерфейс выбирает Paper так же, по блоку. */
    static State create(Material type) {
        String key = type.getKey().getKey();
        if (ContainerStateImpl.interfaceFor(key) != null) {
            return new ContainerStateImpl(key);
        }
        if (key.endsWith("_bed")) {
            return new BlockStatesMore.BedState();
        }
        if (key.endsWith("_banner")) {
            return new TileStates.BannerState();
        }
        if (key.endsWith("_skull") || key.endsWith("_head") && !key.equals("piston_head")) {
            return new TileStates.SkullState();
        }
        if (key.startsWith("suspicious_")) {
            return new TileStates.BrushableState();
        }
        if (key.endsWith("campfire")) {
            return new TileStates.CampfireState();
        }
        if (key.endsWith("command_block")) {
            return new TileStates.CommandState();
        }
        if (key.endsWith("copper_golem_statue")) {
            return new Tile(org.bukkit.block.CopperGolemStatue.class);
        }
        if (key.endsWith("_shelf")) {
            return new TileStates.ShelfState();
        }
        return switch (key) {
            case "spawner" -> new TileStates.SpawnerState();
            case "jukebox" -> new TileStates.JukeboxState();
            case "lectern" -> new TileStates.LecternState();
            case "beehive", "bee_nest" -> new TileStates.BeehiveState();
            case "beacon" -> new TileStates.BeaconState();
            case "decorated_pot" -> new TileStates.PotState();
            case "end_gateway" -> new TileStates.GatewayState();
            case "enchanting_table" -> new Tile(org.bukkit.block.EnchantingTable.class);
            case "bell" -> new BlockStatesMore.BellState();
            case "conduit" -> new BlockStatesMore.ConduitState();
            case "comparator" -> new Tile(org.bukkit.block.Comparator.class);
            case "daylight_detector" -> new Tile(org.bukkit.block.DaylightDetector.class);
            case "end_portal" -> new Tile(org.bukkit.block.TileState.class);
            case "jigsaw" -> new Tile(org.bukkit.block.Jigsaw.class);
            case "structure_block" -> new BlockStatesMore.StructureState();
            case "test_block" -> new Tile(org.bukkit.block.TestBlock.class);
            case "test_instance_block" -> new Tile(org.bukkit.block.TestInstanceBlock.class);
            case "moving_piston" -> new Tile(org.bukkit.block.TileState.class);
            case "creaking_heart" -> new Tile(org.bukkit.block.CreakingHeart.class);
            case "potent_sulfur" -> new Tile(org.bukkit.block.TileState.class);
            case "sculk_catalyst" -> new Tile(org.bukkit.block.SculkCatalyst.class);
            case "sculk_sensor" -> new BlockStatesMore.SensorState(org.bukkit.block.SculkSensor.class);
            case "calibrated_sculk_sensor" ->
                    new BlockStatesMore.SensorState(org.bukkit.block.CalibratedSculkSensor.class);
            case "sculk_shrieker" -> new BlockStatesMore.ShriekerState();
            case "trial_spawner" -> new TrialStates.SpawnerState();
            case "vault" -> new TrialStates.VaultState();
            default -> new State(BlockState.class);
        };
    }

    /**
     * Место снимка вне живого мира: область популятора. Блока мира за ним ещё
     * нет, {@code update()} пишет в будущий чанк.
     */
    interface Place {
        World world();
        Block block();
        int x();
        int y();
        int z();
        /** Записать снимок; другой вид блока без {@code force} — {@code false}. */
        boolean write(State state, boolean force);
    }

    /** Снимок блока области популятора с уже записанным NBT. */
    static State inRegion(Place place, BlockData data, Map<String, Object> nbt) {
        State state = isSign(data.getMaterial()) ? SignImpl.unplaced(data.getMaterial(), nbt)
                : create(data.getMaterial());
        state.init(null, data);
        state.place = place;
        if (state instanceof Tile tile) {
            tile.nbt = nbt;
        }
        return state;
    }

    /** {@code CraftBlockState}: данные блока. */
    static class State {
        final Class<? extends BlockState> iface;
        private BlockState api;
        Block block;
        BlockData data;
        /** Не {@code null} у снимков популятора; {@code block} у них {@code null}. */
        Place place;

        State(Class<? extends BlockState> iface) {
            this.iface = iface;
        }

        void init(Block block, BlockData data) {
            this.block = block;
            this.data = data;
        }

        final BlockState api() {
            if (api == null) {
                api = Stub.of(iface, this);
            }
            return api;
        }

        /** Пустой объект того же вида для {@code copy()}. */
        State blank() {
            return new State(iface);
        }

        public boolean isPlaced() { return block != null || place != null; }

        /** `CraftBlockState.equals`: тот же вид снимка, место и данные блока. */
        @Override
        public boolean equals(Object o) {
            return o == this || o instanceof State s && s.getClass() == getClass() && s.iface == iface
                    && java.util.Objects.equals(s.block, block) && java.util.Objects.equals(s.place, place) && s.data().equals(data());
        }

        @Override
        public int hashCode() { return (block == null ? 7 : block.hashCode()) * 73 + data().hashCode(); }

        /** Данные блока снимка; у таблички читаются, только когда понадобились. */
        final BlockData data() {
            if (data == null) {
                data = block.getBlockData();
            }
            return data;
        }

        final Block placed() {
            if (place != null) {
                return place.block();
            }
            if (block == null) {
                throw new IllegalStateException("The blockState must be placed to call this method");
            }
            return block;
        }

        public Block getBlock() { return placed(); }
        public World getWorld() { return place != null ? place.world() : placed().getWorld(); }
        public int getX() { return place != null ? place.x() : block == null ? 0 : block.getX(); }
        public int getY() { return place != null ? place.y() : block == null ? 0 : block.getY(); }
        public int getZ() { return place != null ? place.z() : block == null ? 0 : block.getZ(); }
        /** Мир снимка; у непоставленного — {@code null}. */
        final World worldOrNull() {
            return place != null ? place.world() : block == null ? null : block.getWorld();
        }
        public Location getLocation() {
            return new Location(worldOrNull(), getX(), getY(), getZ());
        }
        public Location getLocation(Location l) {
            if (l != null) {
                l.setWorld(worldOrNull());
                l.set(getX(), getY(), getZ());
                l.setYaw(0);
                l.setPitch(0);
            }
            return l;
        }
        public Chunk getChunk() { return placed().getChunk(); }
        public Material getType() { return data().getMaterial(); }
        public BlockData getBlockData() { return data().clone(); }

        public void setBlockData(BlockData next) {
            if (next == null) {
                throw new IllegalArgumentException("data cannot be null!");
            }
            data = next.clone();
        }

        public void setType(Material type) {
            if (type == null || !type.isBlock()) {
                throw new IllegalArgumentException("Material " + type + " is not a block");
            }
            if (type != getType()) {
                data = Bridge.server.createBlockData(type);
            }
        }

        public byte getLightLevel() { return block == null ? 0 : block.getLightLevel(); }

        public boolean isSuffocating() {
            return ((BlockDataImpl) Stub.impl(data())).suffocating();
        }

        public java.util.Collection<org.bukkit.inventory.ItemStack> getDrops(org.bukkit.inventory.ItemStack tool,
                org.bukkit.entity.Entity entity) {
            return placed().getDrops(tool, entity);
        }

        /** Число данных до 1.13 — по той же таблице, что у снимка чанка. */
        public byte getRawData() { return (byte) ChunkSnapshotImpl.legacyData(data()); }

        @SuppressWarnings("deprecation")
        public void setData(org.bukkit.material.MaterialData legacy) {
            data = Bukkit.getUnsafe().fromLegacy(legacy.getItemType(), legacy.getData());
        }

        public boolean isCollidable() {
            return !((BlockDataImpl) Stub.impl(data())).boxes().isEmpty();
        }

        public boolean update() { return update(false, true); }
        public boolean update(boolean force) { return update(force, true); }

        public boolean update(boolean force, boolean physics) {
            if (place != null) {
                return place.write(this, force);
            }
            if (!isPlaced()) {
                return true;
            }
            if (block.getType() != getType() && !force) {
                return false;
            }
            block.setBlockData(data(), physics);
            return true;
        }

        public BlockState copy() { return duplicate(null); }

        public BlockState copy(Location location) {
            return duplicate(location == null || location.getWorld() == null ? null : location.getBlock());
        }

        private BlockState duplicate(Block at) {
            State c = blank();
            c.init(at, data().clone());
            copyInto(c);
            return c.api();
        }

        void copyInto(State other) {}

        public void setMetadata(String key, org.bukkit.metadata.MetadataValue value) {
            placed().setMetadata(key, value);
        }
        public List<org.bukkit.metadata.MetadataValue> getMetadata(String key) { return placed().getMetadata(key); }
        public boolean hasMetadata(String key) { return placed().hasMetadata(key); }
        public void removeMetadata(String key, org.bukkit.plugin.Plugin owner) {
            placed().removeMetadata(key, owner);
        }

        @Override
        public String toString() {
            return "CraftBlockState{type=" + getType() + ", data=" + data().getAsString() + "}";
        }
    }

    /** {@code CraftBlockEntityState}: ещё и NBT блок-сущности, PDC, имя, замок, лут. */
    static class Tile extends State {
        /** NBT без {@code id x y z}; {@code null} — ещё не читали. */
        Map<String, Object> nbt;
        boolean live;
        private PdcImpl pdc;

        Tile(Class<? extends BlockState> iface) {
            super(iface);
        }

        @Override
        State blank() {
            return new Tile(iface);
        }

        @Override
        void copyInto(State other) {
            ((Tile) other).nbt = copyMap(collected());
        }

        /** Ключи, которые меняются мимо снимка (живой инвентарь и таймеры). */
        Set<String> liveKeys() { return Set.of(); }

        @SuppressWarnings("unchecked")
        static Map<String, Object> copyMap(Map<String, Object> map) {
            return (Map<String, Object>) PdcImpl.copy(map);
        }

        /** NBT из мира; нет блок-сущности — {@code null}. */
        static Map<String, Object> read(Block block) {
            String json = WorldImpl.request(block.getWorld(),
                    "data block " + block.getX() + " " + block.getY() + " " + block.getZ());
            if (json == null || json.isEmpty()) {
                return null;
            }
            Map<String, Object> out = PdcImpl.Nbt.decode(JsonParser.parseString(json).getAsJsonObject());
            out.keySet().removeAll(List.of("id", "x", "y", "z"));
            return out;
        }

        void load() {
            Map<String, Object> read = block == null ? null : read(block);
            nbt = read == null ? new LinkedHashMap<>() : read;
        }

        /** Снимок для чтения; у «живого» — свежий. */
        final Map<String, Object> nbt() {
            if (nbt == null || live && block != null) {
                load();
            }
            return nbt;
        }

        /** NBT вместе с тем, что снимок держит отдельно (стопки, текст таблички). */
        Map<String, Object> collected() { return nbt(); }

        /** Правка снимка: {@code null} убирает ключ. */
        final void put(String key, Object value) {
            Map<String, Object> map = nbt();
            if (value == null) {
                map.remove(key);
            } else {
                map.put(key, value);
            }
            changed();
        }

        private void changed() {
            if (live && block != null) {
                write(false);
            }
        }

        public boolean isSnapshot() { return !live; }

        @Override
        public boolean update(boolean force, boolean physics) {
            if (place != null) {
                return place.write(this, force);
            }
            if (!isPlaced()) {
                return true;
            }
            boolean replaced = block.getType() != getType();
            if (replaced && !force) {
                return false;
            }
            Map<String, Object> snapshot = nbt();
            block.setBlockData(data(), physics);
            nbt = snapshot;
            write(replaced);
            return true;
        }

        /**
         * Снимок в мир. Мост умеет только слияние, поэтому убранный ключ
         * требует пересоздать блок-сущность (блок на миг становится воздухом).
         */
        private void write(boolean replaced) {
            Map<String, Object> current = read(block);
            if (current == null) {
                return;
            }
            Map<String, Object> desired = copyMap(nbt);
            Map<String, Object> kept = new LinkedHashMap<>();
            if (!replaced) {
                for (String key : liveKeys()) {
                    desired.remove(key);
                    Object now = current.remove(key);
                    if (now != null) {
                        kept.put(key, now);
                    }
                }
            }
            if (lacks(desired, current)) {
                desired.putAll(kept);
                block.setType(Material.AIR, false);
                block.setBlockData(data(), false);
            }
            if (!desired.isEmpty()) {
                WorldImpl.request(block.getWorld(), "data block " + block.getX() + " " + block.getY() + " "
                        + block.getZ() + " " + PdcImpl.Nbt.encode(desired));
            }
        }

        /** Есть ли в {@code current} ключ, которого нет в {@code desired} (на любой глубине). */
        static boolean lacks(Map<?, ?> desired, Map<?, ?> current) {
            for (Map.Entry<?, ?> e : current.entrySet()) {
                Object want = desired.get(e.getKey());
                if (want == null || want instanceof Map<?, ?> w && e.getValue() instanceof Map<?, ?> c && lacks(w, c)) {
                    return true;
                }
            }
            return false;
        }

        // ----- PDC

        @SuppressWarnings("unchecked")
        public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() {
            if (pdc == null || live) {
                Object stored = nbt().get("PublicBukkitValues");
                Map<String, Object> tags = stored instanceof Map<?, ?> m
                        ? (Map<String, Object>) m : new LinkedHashMap<>();
                pdc = new PdcImpl(tags, changed -> put("PublicBukkitValues", changed.isEmpty() ? null : changed));
            }
            return pdc.api;
        }

        // ----- имя (Nameable)

        String nameKey() { return "CustomName"; }

        public net.kyori.adventure.text.Component customName() {
            return TileNbt.component(nbt().get(nameKey()));
        }

        public void customName(net.kyori.adventure.text.Component name) {
            put(nameKey(), name == null ? null : TileNbt.nbt(name));
        }

        public String getCustomName() {
            net.kyori.adventure.text.Component name = customName();
            return name == null ? null : TileNbt.LEGACY.serialize(name);
        }

        public void setCustomName(String name) {
            customName(name == null || name.isEmpty() ? null : TileNbt.LEGACY.deserialize(name));
        }

        // ----- замок (Lockable): предикат по имени предмета

        public boolean isLocked() { return nbt().containsKey("lock"); }

        public String getLock() {
            Object name = nbt().get("lock") instanceof Map<?, ?> lock
                    && lock.get("components") instanceof Map<?, ?> c ? c.get("minecraft:custom_name") : null;
            net.kyori.adventure.text.Component out = TileNbt.component(name);
            return out == null ? "" : TileNbt.LEGACY.serialize(out);
        }

        public void setLock(String key) {
            if (key == null || key.isEmpty()) {
                put("lock", null);
                return;
            }
            Map<String, Object> components = new LinkedHashMap<>();
            components.put("minecraft:custom_name", TileNbt.nbt(TileNbt.LEGACY.deserialize(key)));
            put("lock", new LinkedHashMap<>(Map.of("components", components)));
        }

        /** `CraftLockable.setLockItem`: тип и компоненты предмета-ключа. */
        public void setLockItem(org.bukkit.inventory.ItemStack key) {
            Map<String, Object> item = TileNbt.item(key);
            if (item == null) {
                put("lock", null);
                return;
            }
            Map<String, Object> lock = new LinkedHashMap<>();
            lock.put("items", item.get("id"));
            if (item.get("components") != null) {
                lock.put("components", item.get("components"));
            }
            put("lock", lock);
        }

        // ----- лут (Lootable)

        public org.bukkit.loot.LootTable getLootTable() {
            return nbt().get("LootTable") instanceof String s ? TileNbt.lootTable(s) : null;
        }

        public void setLootTable(org.bukkit.loot.LootTable table) { setLootTable(table, getSeed()); }

        public void setLootTable(org.bukkit.loot.LootTable table, long seed) {
            put("LootTable", table == null ? null : table.getKey().toString());
            put("LootTableSeed", table == null || seed == 0 ? null : seed);
        }

        public boolean hasLootTable() { return nbt().containsKey("LootTable"); }
        public void clearLootTable() { setLootTable(null, 0L); }
        public long getSeed() { return nbt().get("LootTableSeed") instanceof Number n ? n.longValue() : 0L; }
        public void setSeed(long seed) { put("LootTableSeed", seed == 0 ? null : seed); }
    }
}
