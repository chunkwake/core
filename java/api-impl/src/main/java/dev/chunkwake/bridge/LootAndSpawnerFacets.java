package dev.chunkwake.bridge;

import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.function.Consumer;
import org.bukkit.block.spawner.SpawnRule;
import org.bukkit.block.spawner.SpawnerEntry;
import org.bukkit.entity.EntitySnapshot;
import org.bukkit.entity.EntityType;
import org.bukkit.inventory.ItemStack;

/** Вагонетки: спавнер и добыча контейнера. */
final class LootAndSpawnerFacets {
    private LootAndSpawnerFacets() {}

    /**
     * {@code LootableInventory}. Повторное наполнение у Paper по умолчанию
     * выключено ({@code auto-replenish}), и сервер его не ведёт: ответы —
     * «ни разу не наполнялся заново и никем не отмечен».
     */
    interface NeverRefilled {
        default boolean isRefillEnabled() { return false; }
        default boolean hasBeenFilled() { return false; }
        default boolean hasPlayerLooted(UUID player) { return false; }
        default boolean canPlayerLoot(UUID player) { return true; }
        default Long getLastLooted(UUID player) { return null; }
        default boolean setHasPlayerLooted(UUID player, boolean looted) { return false; }
        default boolean hasPendingRefill() { return false; }
        default long getLastFilled() { return -1; }
        default long getNextRefill() { return -1; }
        default long setNextRefill(long refillAt) { return -1; }
    }

    static final class LootFacet extends Facet implements NeverRefilled {
        LootFacet(Ctx c) { super(c); }
        public org.bukkit.entity.Entity getEntity() { return c.api.get(); }
        public org.bukkit.loot.LootTable getLootTable() {
            return nbt.read().get("LootTable") instanceof String s && !s.isEmpty() ? TileNbt.lootTable(s) : null;
        }

        public long getSeed() { return nbt.read().get("LootTableSeed") instanceof Number n ? n.longValue() : 0L; }
        public boolean hasLootTable() { return getLootTable() != null; }
        public void setLootTable(org.bukkit.loot.LootTable table) { setLootTable(table, getSeed()); }

        /** Пустая строка — без таблицы: правка NBT только сливает ключи. */
        public void setLootTable(org.bukkit.loot.LootTable table, long seed) {
            nbt.write("LootTable", table == null ? "" : table.getKey().toString(),
                    "LootTableSeed", table == null ? 0L : seed);
        }

        public void setSeed(long seed) { nbt.write("LootTableSeed", seed); }
        public void clearLootTable() { setLootTable(null, 0L); }
    }

    /** {@code SpawnerMinecart}: те же поля спавнера, но в NBT вагонетки. */
    static final class SpawnerCartFacet extends Facet {
        SpawnerCartFacet(Ctx c) { super(c); }

        private TileStates.SpawnerState state() {
            var state = new TileStates.SpawnerState();
            state.nbt = BlockSnapshots.Tile.copyMap(nbt.read());
            return state;
        }

        /** Пишет обратно только изменённые ключи. */
        private void edit(Consumer<TileStates.SpawnerState> change) {
            var state = state();
            Map<String, Object> before = new LinkedHashMap<>(state.nbt);
            change.accept(state);
            Map<String, Object> patch = new LinkedHashMap<>();
            state.nbt.forEach((key, value) -> {
                if (before.get(key) != value) {
                    patch.put(key, value);
                }
            });
            if (!patch.isEmpty()) {
                c.world().request("entity nbtset " + c.id + " " + PdcImpl.Nbt.encode(patch));
            }
        }

        public EntityType getSpawnedType() { return state().getSpawnedType(); }
        public void setSpawnedType(EntityType type) { edit(s -> s.setSpawnedType(type)); }
        public int getDelay() { return state().getDelay(); }
        public void setDelay(int v) { edit(s -> s.setDelay(v)); }
        public int getMinSpawnDelay() { return state().getMinSpawnDelay(); }
        public void setMinSpawnDelay(int v) { edit(s -> s.setMinSpawnDelay(v)); }
        public int getMaxSpawnDelay() { return state().getMaxSpawnDelay(); }
        public void setMaxSpawnDelay(int v) { edit(s -> s.setMaxSpawnDelay(v)); }
        public int getSpawnCount() { return state().getSpawnCount(); }
        public void setSpawnCount(int v) { edit(s -> s.setSpawnCount(v)); }
        public int getMaxNearbyEntities() { return state().getMaxNearbyEntities(); }
        public void setMaxNearbyEntities(int v) { edit(s -> s.setMaxNearbyEntities(v)); }
        public int getRequiredPlayerRange() { return state().getRequiredPlayerRange(); }
        public void setRequiredPlayerRange(int v) { edit(s -> s.setRequiredPlayerRange(v)); }
        public int getSpawnRange() { return state().getSpawnRange(); }
        public void setSpawnRange(int v) { edit(s -> s.setSpawnRange(v)); }
        public EntitySnapshot getSpawnedEntity() { return state().getSpawnedEntity(); }
        public void setSpawnedEntity(EntitySnapshot snapshot) { edit(s -> s.setSpawnedEntity(snapshot)); }
        public void setSpawnedEntity(SpawnerEntry entry) { edit(s -> s.setSpawnedEntity(entry)); }
        public void setSpawnedItem(ItemStack stack) { edit(s -> s.setSpawnedItem(stack)); }
        public List<SpawnerEntry> getPotentialSpawns() { return state().getPotentialSpawns(); }
        public void setPotentialSpawns(java.util.Collection<SpawnerEntry> e) { edit(s -> s.setPotentialSpawns(e)); }
        public void addPotentialSpawn(SpawnerEntry entry) { edit(s -> s.addPotentialSpawn(entry)); }
        public void addPotentialSpawn(EntitySnapshot snapshot, int weight, SpawnRule rule) {
            edit(s -> s.addPotentialSpawn(snapshot, weight, rule));
        }
        public void resetTimer() { edit(TileStates.SpawnerState::resetTimer); }

        public boolean isActivated() {
            var at = c.api.get().getLocation();
            return c.world().request("blk spawneractive " + at.getBlockX() + " " + at.getBlockY() + " "
                    + at.getBlockZ() + " " + getRequiredPlayerRange()).trim().equals("1");
        }
    }
}
