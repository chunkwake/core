package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import org.bukkit.Bukkit;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.inventory.ItemStack;
import org.bukkit.loot.LootTable;

/**
 * {@code org.bukkit.block.TrialSpawner} и {@code Vault} поверх NBT
 * блок-сущности; настройки режимов — {@link TrialConfigImpl}.
 * ({@code getNormalConfiguration}) пока не поддерживаются.
 */
final class TrialStates {
    private TrialStates() {}

    private static long number(Object value, long fallback) {
        return value instanceof Number n ? n.longValue() : fallback;
    }

    private static Map<String, Object> compound(Object value) {
        Map<String, Object> out = new LinkedHashMap<>();
        if (value instanceof Map<?, ?> m) {
            m.forEach((k, v) -> out.put((String) k, PdcImpl.copy(v)));
        }
        return out;
    }

    /** UUID из int-массива NBT. */
    private static UUID uuid(Object value) {
        int[] a = new int[4];
        if (value instanceof int[] raw && raw.length == 4) {
            a = raw;
        } else if (value instanceof List<?> l && l.size() == 4) {
            for (int i = 0; i < 4; i++) {
                a[i] = ((Number) l.get(i)).intValue();
            }
        } else {
            return null;
        }
        return new UUID((long) a[0] << 32 | a[1] & 0xffffffffL, (long) a[2] << 32 | a[3] & 0xffffffffL);
    }

    private static int[] ints(UUID id) {
        long hi = id.getMostSignificantBits();
        long lo = id.getLeastSignificantBits();
        return new int[] {(int) (hi >>> 32), (int) hi, (int) (lo >>> 32), (int) lo};
    }

    private static Set<UUID> uuids(Object value) {
        Set<UUID> out = new LinkedHashSet<>();
        if (value instanceof List<?> l) {
            for (Object o : l) {
                UUID id = uuid(o);
                if (id != null) {
                    out.add(id);
                }
            }
        }
        return out;
    }

    private static List<Object> tags(Set<UUID> ids) {
        List<Object> out = new ArrayList<>();
        ids.forEach(id -> out.add(ints(id)));
        return out;
    }

    static final class SpawnerState extends BlockSnapshots.Tile {
        SpawnerState() { super(org.bukkit.block.TrialSpawner.class); }

        @Override
        BlockSnapshots.State blank() { return new SpawnerState(); }

        public org.bukkit.spawner.TrialSpawnerConfiguration getNormalConfiguration() {
            return Stub.of(org.bukkit.spawner.TrialSpawnerConfiguration.class,
                    new TrialConfigImpl(this, "normal_config"));
        }

        public org.bukkit.spawner.TrialSpawnerConfiguration getOminousConfiguration() {
            return Stub.of(org.bukkit.spawner.TrialSpawnerConfiguration.class,
                    new TrialConfigImpl(this, "ominous_config"));
        }

        public long getCooldownEnd() { return number(nbt().get("cooldown_ends_at"), 0); }
        public void setCooldownEnd(long ticks) { put("cooldown_ends_at", ticks); }
        public long getNextSpawnAttempt() { return number(nbt().get("next_mob_spawns_at"), 0); }
        public void setNextSpawnAttempt(long ticks) { put("next_mob_spawns_at", ticks); }
        public int getCooldownLength() { return (int) number(nbt().get("target_cooldown_length"), 36000); }
        public void setCooldownLength(int ticks) { put("target_cooldown_length", ticks); }
        public int getRequiredPlayerRange() { return (int) number(nbt().get("required_player_range"), 14); }
        public void setRequiredPlayerRange(int range) { put("required_player_range", range); }

        private boolean track(String key, UUID id, boolean add) {
            Set<UUID> ids = uuids(nbt().get(key));
            boolean changed = add ? ids.add(id) : ids.remove(id);
            if (changed) {
                put(key, tags(ids));
            }
            return changed;
        }

        public java.util.Collection<Player> getTrackedPlayers() {
            List<Player> out = new ArrayList<>();
            for (UUID id : uuids(nbt().get("registered_players"))) {
                Player p = Bukkit.getPlayer(id);
                if (p != null) {
                    out.add(p);
                }
            }
            return out;
        }

        public boolean isTrackingPlayer(Player p) {
            return uuids(nbt().get("registered_players")).contains(p.getUniqueId());
        }

        public void startTrackingPlayer(Player p) { track("registered_players", p.getUniqueId(), true); }
        public void stopTrackingPlayer(Player p) { track("registered_players", p.getUniqueId(), false); }

        public java.util.Collection<Entity> getTrackedEntities() {
            List<Entity> out = new ArrayList<>();
            for (UUID id : uuids(nbt().get("current_mobs"))) {
                Entity e = Bukkit.getEntity(id);
                if (e != null) {
                    out.add(e);
                }
            }
            return out;
        }

        public boolean isTrackingEntity(Entity e) {
            return uuids(nbt().get("current_mobs")).contains(e.getUniqueId());
        }

        public void startTrackingEntity(Entity e) { track("current_mobs", e.getUniqueId(), true); }
        public void stopTrackingEntity(Entity e) { track("current_mobs", e.getUniqueId(), false); }

        public boolean isOminous() { return data().getAsString().contains("ominous=true"); }

        public void setOminous(boolean ominous) {
            String now = data().getAsString();
            setBlockData(Bukkit.createBlockData(now.replace("ominous=" + !ominous, "ominous=" + ominous)));
        }
    }

    static final class VaultState extends BlockSnapshots.Tile {
        VaultState() { super(org.bukkit.block.Vault.class); }

        @Override
        BlockSnapshots.State blank() { return new VaultState(); }

        private Object get(String part, String key) {
            return compound(nbt().get(part)).get(key);
        }

        private void set(String part, String key, Object value) {
            Map<String, Object> map = compound(nbt().get(part));
            if (value == null) {
                map.remove(key);
            } else {
                map.put(key, value);
            }
            put(part, map);
        }

        private double range(String key, double fallback) {
            return get("config", key) instanceof Number n ? n.doubleValue() : fallback;
        }

        public double getActivationRange() { return range("activation_range", 4.0); }
        public double getDeactivationRange() { return range("deactivation_range", 4.5); }

        public void setActivationRange(double range) {
            if (!Double.isFinite(range) || range > getDeactivationRange()) {
                throw new IllegalArgumentException(
                        "New activation range must be finite and not greater than the deactivation range");
            }
            set("config", "activation_range", range);
        }

        public void setDeactivationRange(double range) {
            if (!Double.isFinite(range) || range < getActivationRange()) {
                throw new IllegalArgumentException(
                        "New deactivation range must be finite and not less than the activation range");
            }
            set("config", "deactivation_range", range);
        }

        public ItemStack getKeyItem() {
            Object key = get("config", "key_item");
            return key == null ? new ItemStack(org.bukkit.Material.TRIAL_KEY) : TileNbt.item(key);
        }

        public void setKeyItem(ItemStack key) {
            Map<String, Object> item = TileNbt.item(key);
            if (item == null) {
                throw new IllegalArgumentException("The key item cannot be empty");
            }
            set("config", "key_item", item);
        }

        public LootTable getLootTable() {
            Object id = get("config", "loot_table");
            return TileNbt.lootTable(id instanceof String s ? s : "minecraft:chests/trial_chambers/reward");
        }

        public void setLootTable(LootTable table) {
            set("config", "loot_table", table.getKey().toString());
        }

        public LootTable getDisplayedLootTable() {
            return get("config", "override_loot_table_to_display") instanceof String s
                    ? TileNbt.lootTable(s) : getLootTable();
        }

        public void setDisplayedLootTable(LootTable table) {
            set("config", "override_loot_table_to_display", table == null ? null : table.getKey().toString());
        }

        public long getNextStateUpdateTime() {
            return number(get("server_data", "state_updating_resumes_at"), 0);
        }

        public void setNextStateUpdateTime(long ticks) {
            set("server_data", "state_updating_resumes_at", ticks);
        }

        public java.util.Collection<UUID> getRewardedPlayers() {
            return java.util.Collections.unmodifiableSet(uuids(get("server_data", "rewarded_players")));
        }

        public boolean hasRewardedPlayer(UUID id) { return getRewardedPlayers().contains(id); }

        public boolean addRewardedPlayer(UUID id) {
            Set<UUID> ids = uuids(get("server_data", "rewarded_players"));
            if (!ids.add(id)) {
                return false;
            }
            while (ids.size() > 128) {
                ids.remove(ids.iterator().next());
            }
            set("server_data", "rewarded_players", tags(ids));
            return true;
        }

        public boolean removeRewardedPlayer(UUID id) {
            Set<UUID> ids = uuids(get("server_data", "rewarded_players"));
            if (!ids.remove(id)) {
                return false;
            }
            set("server_data", "rewarded_players", tags(ids));
            return true;
        }

        public Set<UUID> getConnectedPlayers() {
            return java.util.Collections.unmodifiableSet(uuids(get("shared_data", "connected_players")));
        }

        public boolean hasConnectedPlayer(UUID id) { return getConnectedPlayers().contains(id); }

        public ItemStack getDisplayedItem() { return TileNbt.item(get("shared_data", "display_item")); }

        public void setDisplayedItem(ItemStack item) {
            set("shared_data", "display_item", TileNbt.item(item));
        }
    }
}
