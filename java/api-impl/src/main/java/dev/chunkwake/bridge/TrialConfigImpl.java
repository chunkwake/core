package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.NamespacedKey;
import org.bukkit.block.spawner.SpawnRule;
import org.bukkit.block.spawner.SpawnerEntry;
import org.bukkit.entity.EntitySnapshot;
import org.bukkit.entity.EntityType;
import org.bukkit.loot.LootTable;

/**
 * {@code TrialSpawnerConfiguration}: {@code normal_config}/{@code ominous_config}
 * блок-сущности. Ссылка на реестр читается как есть, первая правка заменяет её
 * вложенным объектом (так же пишет Paper).
 */
final class TrialConfigImpl {
    private final BlockSnapshots.Tile owner;
    private final String key;

    TrialConfigImpl(BlockSnapshots.Tile owner, String key) {
        this.owner = owner;
        this.key = key;
    }

    private Map<String, Object> read() {
        Object value = owner.nbt().get(key);
        if (value instanceof String id) {
            String json = BlockStatesMore.ask(owner, "trialconfig", id.indexOf(':') < 0 ? "minecraft:" + id : id);
            value = json.isEmpty() ? null : plain(com.google.gson.JsonParser.parseString(json));
        }
        Map<String, Object> out = new LinkedHashMap<>();
        if (value instanceof Map<?, ?> map) {
            map.forEach((k, v) -> out.put((String) k, PdcImpl.copy(v)));
        }
        return out;
    }

    private static Object plain(com.google.gson.JsonElement e) {
        if (e.isJsonObject()) {
            Map<String, Object> out = new LinkedHashMap<>();
            e.getAsJsonObject().entrySet().forEach(x -> out.put(x.getKey(), plain(x.getValue())));
            return out;
        }
        if (e.isJsonArray()) {
            List<Object> out = new ArrayList<>();
            e.getAsJsonArray().forEach(x -> out.add(plain(x)));
            return out;
        }
        var p = e.getAsJsonPrimitive();
        if (p.isBoolean()) {
            return (byte) (p.getAsBoolean() ? 1 : 0);
        }
        if (p.isString()) {
            return p.getAsString();
        }
        String text = p.getAsString();
        return text.contains(".") ? (Object) p.getAsFloat() : (Object) p.getAsInt();
    }

    private void write(String field, Object value) {
        Map<String, Object> map = read();
        map.put(field, value);
        owner.put(key, map);
    }

    private float number(String field, float fallback) {
        return read().get(field) instanceof Number n ? n.floatValue() : fallback;
    }

    public float getBaseSpawnsBeforeCooldown() { return number("total_mobs", 6); }
    public void setBaseSpawnsBeforeCooldown(float v) { write("total_mobs", v); }
    public float getBaseSimultaneousEntities() { return number("simultaneous_mobs", 2); }
    public void setBaseSimultaneousEntities(float v) { write("simultaneous_mobs", v); }
    public float getAdditionalSpawnsBeforeCooldown() { return number("total_mobs_added_per_player", 2); }
    public void setAdditionalSpawnsBeforeCooldown(float v) { write("total_mobs_added_per_player", v); }
    public float getAdditionalSimultaneousEntities() { return number("simultaneous_mobs_added_per_player", 1); }
    public void setAdditionalSimultaneousEntities(float v) { write("simultaneous_mobs_added_per_player", v); }
    public int getDelay() { return (int) number("ticks_between_spawn", 40); }

    public void setDelay(int delay) {
        com.google.common.base.Preconditions.checkArgument(delay >= 0, "Delay cannot be negative");
        write("ticks_between_spawn", delay);
    }

    public int getSpawnRange() { return (int) number("spawn_range", 4); }
    public void setSpawnRange(int range) { write("spawn_range", range); }

    /** Дальность общая для обоих режимов. */
    public int getRequiredPlayerRange() {
        return owner.nbt().get("required_player_range") instanceof Number n ? n.intValue() : 14;
    }

    public void setRequiredPlayerRange(int range) { owner.put("required_player_range", range); }

    // --- что появляется: те же записи, что у обычного спавнера ---

    private TileStates.SpawnerState entries() {
        var state = new TileStates.SpawnerState();
        state.nbt = new LinkedHashMap<>();
        Object list = read().get("spawn_potentials");
        state.nbt.put("SpawnPotentials", list == null ? new ArrayList<>() : list);
        return state;
    }

    public List<SpawnerEntry> getPotentialSpawns() { return entries().getPotentialSpawns(); }

    public void setPotentialSpawns(java.util.Collection<SpawnerEntry> spawns) {
        var state = entries();
        state.setPotentialSpawns(spawns);
        write("spawn_potentials", state.nbt.get("SpawnPotentials"));
    }

    public void addPotentialSpawn(SpawnerEntry entry) {
        com.google.common.base.Preconditions.checkArgument(entry != null, "Entry cannot be null");
        var all = getPotentialSpawns();
        all.add(entry);
        setPotentialSpawns(all);
    }

    public void addPotentialSpawn(EntitySnapshot snapshot, int weight, SpawnRule rule) {
        addPotentialSpawn(new SpawnerEntry(snapshot, weight, rule));
    }

    public EntitySnapshot getSpawnedEntity() {
        var all = getPotentialSpawns();
        return all.isEmpty() ? null : all.get(0).getSnapshot();
    }

    public void setSpawnedEntity(EntitySnapshot snapshot) {
        setPotentialSpawns(snapshot == null ? List.of() : List.of(new SpawnerEntry(snapshot, 1, null)));
    }

    public void setSpawnedEntity(SpawnerEntry entry) {
        com.google.common.base.Preconditions.checkArgument(entry != null, "Entry cannot be null");
        setPotentialSpawns(List.of(entry));
    }

    public EntityType getSpawnedType() {
        var first = getSpawnedEntity();
        return first == null ? null : first.getEntityType();
    }

    public void setSpawnedType(EntityType type) {
        com.google.common.base.Preconditions.checkArgument(type != EntityType.UNKNOWN,
                "Can't spawn EntityType %s from mob spawners!", type);
        setSpawnedEntity(type == null ? (EntitySnapshot) null : new SnapshotImpl(type, Map.of()).api);
    }

    // --- награды ---

    public Map<LootTable, Integer> getPossibleRewards() {
        Object list = read().get("loot_tables_to_eject");
        // Без поля — набор по умолчанию.
        if (list == null) {
            list = List.of(
                    Map.of("data", "minecraft:spawners/trial_chamber/consumables", "weight", 1),
                    Map.of("data", "minecraft:spawners/trial_chamber/key", "weight", 1));
        }
        Map<LootTable, Integer> out = new LinkedHashMap<>();
        for (Object o : (List<?>) list) {
            if (o instanceof Map<?, ?> m && m.get("data") instanceof String s && m.get("weight") instanceof Number w) {
                out.put(TileNbt.lootTable(s), w.intValue());
            }
        }
        return out;
    }

    public void setPossibleRewards(Map<LootTable, Integer> rewards) {
        List<Object> out = new ArrayList<>();
        if (rewards != null) {
            rewards.forEach((table, weight) -> {
                com.google.common.base.Preconditions.checkArgument(weight != null && weight >= 1,
                        "Weight must be at least 1");
                NamespacedKey name = table.getKey();
                out.add(new LinkedHashMap<>(Map.of("data", name.toString(), "weight", weight)));
            });
        }
        write("loot_tables_to_eject", out);
    }

    public void addPossibleReward(LootTable table, int weight) {
        com.google.common.base.Preconditions.checkArgument(table != null, "Table cannot be null");
        var all = getPossibleRewards();
        all.keySet().removeIf(t -> t.getKey().equals(table.getKey()));
        all.put(table, weight);
        setPossibleRewards(all);
    }

    public void removePossibleReward(LootTable table) {
        com.google.common.base.Preconditions.checkArgument(table != null, "Key cannot be null");
        var all = getPossibleRewards();
        all.keySet().removeIf(t -> t.getKey().equals(table.getKey()));
        setPossibleRewards(all);
    }
}
