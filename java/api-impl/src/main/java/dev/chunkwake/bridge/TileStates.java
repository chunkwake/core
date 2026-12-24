package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import org.bukkit.DyeColor;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.SkullType;
import org.bukkit.block.BlockFace;
import org.bukkit.block.banner.Pattern;
import org.bukkit.block.data.Directional;
import org.bukkit.block.data.Rotatable;
import org.bukkit.entity.EntityType;
import org.bukkit.inventory.ItemStack;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

/** Состояния блок-сущностей по видам: поля NBT — из {@code saveAdditional} ванили. */
final class TileStates {
    private TileStates() {}

    private static int number(Map<String, Object> nbt, String key, int fallback) {
        return nbt.get(key) instanceof Number n ? n.intValue() : fallback;
    }

    /** Вложенный compound, копией: правка возвращается через {@code put}. */
    private static Map<String, Object> compound(Object value) {
        Map<String, Object> out = new LinkedHashMap<>();
        if (value instanceof Map<?, ?> m) {
            m.forEach((k, v) -> out.put((String) k, PdcImpl.copy(v)));
        }
        return out;
    }

    private static int[] intArray(Object value, int size) {
        int[] out = new int[size];
        if (value instanceof int[] a) {
            System.arraycopy(a, 0, out, 0, Math.min(a.length, size));
        } else if (value instanceof List<?> l) {
            for (int i = 0; i < Math.min(l.size(), size); i++) {
                out[i] = ((Number) l.get(i)).intValue();
            }
        }
        return out;
    }

    // ----- спавнер (BaseSpawner)

    static final class SpawnerState extends BlockSnapshots.Tile {
        SpawnerState() { super(org.bukkit.block.CreatureSpawner.class); }

        @Override
        BlockSnapshots.State blank() { return new SpawnerState(); }

        public EntityType getSpawnedType() {
            Object id = compound(compound(nbt().get("SpawnData")).get("entity")).get("id");
            if (id instanceof String key) {
                String full = key.indexOf(':') < 0 ? "minecraft:" + key : key;
                for (EntityType type : EntityType.values()) {
                    if (type != EntityType.UNKNOWN && type.getKey().toString().equals(full)) {
                        return type;
                    }
                }
            }
            return null;
        }

        public void setSpawnedType(EntityType type) {
            if (type == EntityType.UNKNOWN) {
                throw new IllegalArgumentException("Can't spawn EntityType " + type + " from mob spawners!");
            }
            Map<String, Object> data = type == null ? new LinkedHashMap<>() : compound(nbt().get("SpawnData"));
            Map<String, Object> entity = compound(data.get("entity"));
            if (type != null) {
                entity.put("id", type.getKey().toString());
            }
            data.put("entity", entity);
            put("SpawnPotentials", new ArrayList<>());
            put("SpawnData", data);
        }

        public String getCreatureTypeName() {
            EntityType type = getSpawnedType();
            return type == null ? null : type.getKey().getKey();
        }

        public void setCreatureTypeByName(String name) {
            NamespacedKey key = name == null ? null : NamespacedKey.fromString(name.toLowerCase(java.util.Locale.ROOT));
            EntityType found = null;
            for (EntityType type : EntityType.values()) {
                if (type != EntityType.UNKNOWN && type.getKey().equals(key)) {
                    found = type;
                }
            }
            setSpawnedType(found);
        }

        private void delay(String key, int value) {
            put("Paper." + key, value > Short.MAX_VALUE ? value : null);
            put(key, (short) Math.min(Short.MAX_VALUE, value));
        }

        private int delay(String key, String paper, int fallback) {
            return number(nbt(), paper, number(nbt(), key, fallback));
        }

        public int getDelay() { return delay("Delay", "Paper.Delay", 20); }
        public void setDelay(int v) { delay("Delay", v); }
        public int getMinSpawnDelay() { return delay("MinSpawnDelay", "Paper.MinSpawnDelay", 200); }
        public int getMaxSpawnDelay() { return delay("MaxSpawnDelay", "Paper.MaxSpawnDelay", 800); }

        public void setMinSpawnDelay(int v) {
            if (v > getMaxSpawnDelay()) {
                throw new IllegalArgumentException(
                        "Minimum Spawn Delay must be less than or equal to Maximum Spawn Delay");
            }
            delay("MinSpawnDelay", v);
        }

        public void setMaxSpawnDelay(int v) {
            if (v <= 0) {
                throw new IllegalArgumentException("Maximum Spawn Delay must be greater than 0.");
            }
            if (v < getMinSpawnDelay()) {
                throw new IllegalArgumentException(
                        "Maximum Spawn Delay must be greater than or equal to Minimum Spawn Delay");
            }
            delay("MaxSpawnDelay", v);
        }

        public int getMaxNearbyEntities() { return number(nbt(), "MaxNearbyEntities", 6); }
        public void setMaxNearbyEntities(int v) { put("MaxNearbyEntities", (short) v); }
        public int getSpawnCount() { return number(nbt(), "SpawnCount", 4); }
        public void setSpawnCount(int v) { put("SpawnCount", (short) v); }
        public int getRequiredPlayerRange() { return number(nbt(), "RequiredPlayerRange", 16); }
        public void setRequiredPlayerRange(int v) { put("RequiredPlayerRange", (short) v); }
        public int getSpawnRange() { return number(nbt(), "SpawnRange", 4); }
        public void setSpawnRange(int v) { put("SpawnRange", (short) v); }
    }

    // ----- голова

    static final class SkullState extends BlockSnapshots.Tile {
        SkullState() { super(org.bukkit.block.Skull.class); }

        @Override
        BlockSnapshots.State blank() { return new SkullState(); }

        @Override
        String nameKey() { return "custom_name"; }

        public boolean hasOwner() { return nbt().get("profile") != null; }

        public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() {
            Object value = nbt().get("profile");
            if (value instanceof String name) {
                return new ProfileImpl(null, name);
            }
            if (!(value instanceof Map<?, ?> m)) {
                return null;
            }
            UUID id = null;
            if (m.get("id") != null) {
                int[] a = intArray(m.get("id"), 4);
                id = new UUID((long) a[0] << 32 | a[1] & 0xFFFFFFFFL, (long) a[2] << 32 | a[3] & 0xFFFFFFFFL);
            }
            ProfileImpl out = new ProfileImpl(id, m.get("name") instanceof String s ? s : null);
            if (m.get("properties") instanceof List<?> list) {
                for (Object o : list) {
                    if (o instanceof Map<?, ?> p) {
                        out.setProperty(new com.destroystokyo.paper.profile.ProfileProperty(
                                (String) p.get("name"), (String) p.get("value"), (String) p.get("signature")));
                    }
                }
            }
            return out;
        }

        public void setPlayerProfile(com.destroystokyo.paper.profile.PlayerProfile profile) {
            if (profile == null) {
                throw new NullPointerException("profile");
            }
            owner(profile.getId(), profile.getName(), profile.getProperties());
        }

        private void owner(UUID id, String name,
                java.util.Collection<com.destroystokyo.paper.profile.ProfileProperty> properties) {
            Map<String, Object> out = new LinkedHashMap<>();
            if (id != null) {
                long hi = id.getMostSignificantBits(), lo = id.getLeastSignificantBits();
                out.put("id", new int[] {(int) (hi >> 32), (int) hi, (int) (lo >> 32), (int) lo});
            }
            if (name != null && !name.isEmpty()) {
                out.put("name", name);
            }
            List<Object> list = new ArrayList<>();
            for (var p : properties) {
                Map<String, Object> entry = new LinkedHashMap<>();
                entry.put("name", p.getName());
                entry.put("value", p.getValue());
                if (p.getSignature() != null) {
                    entry.put("signature", p.getSignature());
                }
                list.add(entry);
            }
            if (!list.isEmpty()) {
                out.put("properties", list);
            }
            put("profile", out);
        }

        public String getOwner() {
            var profile = getPlayerProfile();
            return profile == null ? null : profile.getName();
        }

        /** Только известные серверу игроки: в сеть за профилем не ходим. */
        public boolean setOwner(String name) {
            if (name == null || name.length() > 16) {
                return false;
            }
            org.bukkit.OfflinePlayer player = Bridge.server.getOfflinePlayerIfCached(name);
            if (player == null) {
                return false;
            }
            setOwningPlayer(player);
            return true;
        }

        public org.bukkit.OfflinePlayer getOwningPlayer() {
            var profile = getPlayerProfile();
            if (profile == null) {
                return null;
            }
            if (profile.getId() != null) {
                return Bridge.server.getOfflinePlayer(profile.getId());
            }
            return profile.getName() == null ? null : Bridge.server.getOfflinePlayer(profile.getName());
        }

        public void setOwningPlayer(org.bukkit.OfflinePlayer player) {
            if (player == null) {
                throw new NullPointerException("player");
            }
            org.bukkit.entity.Player online = player.getPlayer();
            if (online != null) {
                setPlayerProfile(online.getPlayerProfile());
            } else {
                owner(player.getUniqueId(), player.getName(), List.of());
            }
        }

        public org.bukkit.profile.PlayerProfile getOwnerProfile() { return getPlayerProfile(); }

        public void setOwnerProfile(org.bukkit.profile.PlayerProfile profile) {
            if (profile == null) {
                put("profile", null);
            } else {
                setPlayerProfile((com.destroystokyo.paper.profile.PlayerProfile) profile);
            }
        }

        public NamespacedKey getNoteBlockSound() {
            return nbt().get("note_block_sound") instanceof String s ? NamespacedKey.fromString(s) : null;
        }

        public void setNoteBlockSound(NamespacedKey key) {
            put("note_block_sound", key == null ? null : key.toString());
        }

        public BlockFace getRotation() {
            return data instanceof Rotatable r ? r.getRotation() : ((Directional) data).getFacing();
        }

        public void setRotation(BlockFace face) {
            if (data instanceof Rotatable r) {
                r.setRotation(face);
            } else {
                ((Directional) data).setFacing(face);
            }
        }

        public SkullType getSkullType() {
            String key = getType().getKey().getKey();
            if (key.startsWith("wither_skeleton")) {
                return SkullType.WITHER;
            }
            for (SkullType type : SkullType.values()) {
                if (key.startsWith(type.name().toLowerCase(java.util.Locale.ROOT))) {
                    return type;
                }
            }
            throw new IllegalArgumentException("Unknown SkullType for " + getType());
        }

        public void setSkullType(SkullType type) {
            throw new UnsupportedOperationException("Must change block type");
        }
    }

    // ----- проигрыватель, кафедра

    static final class JukeboxState extends BlockSnapshots.Tile {
        JukeboxState() { super(org.bukkit.block.Jukebox.class); }

        @Override
        BlockSnapshots.State blank() { return new JukeboxState(); }

        public ItemStack getRecord() { return TileNbt.item(nbt().get("RecordItem")); }

        public void setRecord(ItemStack record) {
            Map<String, Object> item = TileNbt.item(record);
            put("ticks_since_song_started", null);
            put("RecordItem", item);
            if (data instanceof org.bukkit.block.data.type.Jukebox jukebox) {
                jukebox.setHasRecord(item != null);
            }
        }

        public Material getPlaying() { return getRecord().getType(); }

        public void setPlaying(Material record) {
            setRecord(new ItemStack(record == null || !record.isItem() ? Material.AIR : record));
        }

        public boolean hasRecord() {
            return data instanceof org.bukkit.block.data.type.Jukebox j && j.hasRecord()
                    && nbt().get("RecordItem") != null;
        }
    }

    static final class LecternState extends BlockSnapshots.Tile {
        LecternState() { super(org.bukkit.block.Lectern.class); }

        @Override
        BlockSnapshots.State blank() { return new LecternState(); }

        public int getPage() { return number(nbt(), "Page", 0); }

        public void setPage(int page) {
            ItemStack book = TileNbt.item(nbt().get("Book"));
            if (book.getType().isAir()) {
                return;
            }
            int pages = book.getItemMeta() instanceof org.bukkit.inventory.meta.BookMeta meta
                    ? meta.getPageCount() : 0;
            put("Page", Math.max(0, Math.min(page, pages - 1)));
        }
    }

    // ----- улей, костёр

    static final class BeehiveState extends BlockSnapshots.Tile {
        BeehiveState() { super(org.bukkit.block.Beehive.class); }

        @Override
        BlockSnapshots.State blank() { return new BeehiveState(); }

        public Location getFlower() {
            Object flower = nbt().get("flower_pos");
            if (flower == null) {
                return null;
            }
            int[] p = intArray(flower, 3);
            return new Location(block == null ? null : block.getWorld(), p[0], p[1], p[2]);
        }

        public void setFlower(Location location) {
            if (location != null && !getWorld().equals(location.getWorld())) {
                throw new IllegalArgumentException("Flower must be in same world");
            }
            put("flower_pos", location == null ? null
                    : new int[] {location.getBlockX(), location.getBlockY(), location.getBlockZ()});
        }

        public int getEntityCount() {
            return nbt().get("bees") instanceof List<?> l ? l.size() : 0;
        }

        public int getMaxEntities() { return number(nbt(), "Bukkit.MaxEntities", 3); }

        public void setMaxEntities(int max) {
            if (max <= 0) {
                throw new IllegalArgumentException("Max bees must be more than 0");
            }
            put("Bukkit.MaxEntities", max);
        }

        public boolean isFull() { return getEntityCount() >= getMaxEntities(); }
        public void clearEntities() { put("bees", new ArrayList<>()); }
    }

    static final class CampfireState extends BlockSnapshots.Tile {
        CampfireState() { super(org.bukkit.block.Campfire.class); }

        @Override
        BlockSnapshots.State blank() { return new CampfireState(); }

        public int getSize() { return 4; }

        private static int slot(int index) {
            if (index < 0 || index >= 4) {
                throw new IndexOutOfBoundsException(index);
            }
            return index;
        }

        public ItemStack getItem(int index) {
            slot(index);
            if (nbt().get("Items") instanceof List<?> list) {
                for (Object o : list) {
                    if (o instanceof Map<?, ?> m && m.get("Slot") instanceof Number n && n.intValue() == index) {
                        return TileNbt.item(o);
                    }
                }
            }
            return null;
        }

        public void setItem(int index, ItemStack stack) {
            slot(index);
            List<Object> out = new ArrayList<>();
            if (nbt().get("Items") instanceof List<?> list) {
                for (Object o : list) {
                    if (!(o instanceof Map<?, ?> m && m.get("Slot") instanceof Number n && n.intValue() == index)) {
                        out.add(o);
                    }
                }
            }
            Map<String, Object> item = TileNbt.item(stack);
            if (item != null) {
                item.put("Slot", (byte) index);
                out.add(item);
            }
            put("Items", out);
        }

        private void times(String key, int index, int value) {
            int[] all = intArray(nbt().get(key), 4);
            all[slot(index)] = value;
            put(key, all);
        }

        public int getCookTime(int index) { return intArray(nbt().get("CookingTimes"), 4)[slot(index)]; }
        public void setCookTime(int index, int v) { times("CookingTimes", index, v); }
        public int getCookTimeTotal(int index) { return intArray(nbt().get("CookingTotalTimes"), 4)[slot(index)]; }
        public void setCookTimeTotal(int index, int v) { times("CookingTotalTimes", index, v); }

        private byte[] stopped() {
            byte[] out = new byte[4];
            if (nbt().get("Paper.StopCooking") instanceof byte[] a) {
                System.arraycopy(a, 0, out, 0, Math.min(4, a.length));
            }
            return out;
        }

        public boolean isCookingDisabled(int index) { return stopped()[slot(index)] == 1; }

        private boolean cooking(int index, boolean stop) {
            byte[] all = stopped();
            boolean before = all[slot(index)] == 1;
            all[index] = (byte) (stop ? 1 : 0);
            put("Paper.StopCooking", all);
            return before;
        }

        public boolean stopCooking(int index) { return cooking(index, true); }
        public boolean startCooking(int index) { return cooking(index, false); }

        public void stopCooking() {
            for (int i = 0; i < 4; i++) {
                cooking(i, true);
            }
        }

        public void startCooking() {
            for (int i = 0; i < 4; i++) {
                cooking(i, false);
            }
        }
    }

    // ----- командный блок

    static final class CommandState extends BlockSnapshots.Tile {
        CommandState() { super(org.bukkit.block.CommandBlock.class); }

        @Override
        BlockSnapshots.State blank() { return new CommandState(); }

        public String getCommand() { return nbt().get("Command") instanceof String s ? s : ""; }
        public void setCommand(String command) { put("Command", command == null ? "" : command); }

        public net.kyori.adventure.text.Component name() {
            net.kyori.adventure.text.Component name = customName();
            return name == null ? net.kyori.adventure.text.Component.text("@") : name;
        }

        public void name(net.kyori.adventure.text.Component name) { customName(name); }
        public String getName() { return TileNbt.LEGACY.serialize(name()); }
        public void setName(String name) { setCustomName(name); }
        public int getSuccessCount() { return number(nbt(), "SuccessCount", 0); }
        public void setSuccessCount(int v) { put("SuccessCount", v); }

        public net.kyori.adventure.text.Component lastOutput() {
            return TileNbt.component(nbt().get("LastOutput"));
        }

        public void lastOutput(net.kyori.adventure.text.Component out) {
            put("LastOutput", out == null ? null : TileNbt.nbt(out));
        }
    }

    // ----- маяк

    static final class BeaconState extends BlockSnapshots.Tile {
        BeaconState() { super(org.bukkit.block.Beacon.class); }

        @Override
        BlockSnapshots.State blank() { return new BeaconState(); }

        public int getTier() { return number(nbt(), "Levels", 0); }

        private PotionEffectType effect(String key) {
            if (!(nbt().get(key) instanceof String s)) {
                return null;
            }
            return org.bukkit.Registry.MOB_EFFECT.get(NamespacedKey.fromString(s));
        }

        private PotionEffect applied(PotionEffectType type, boolean primary) {
            int levels = getTier();
            int amplifier = levels >= 4 && java.util.Objects.equals(effect("primary_effect"),
                    effect("secondary_effect")) ? 1 : 0;
            return new PotionEffect(type, (9 + levels * 2) * 20, primary ? amplifier : 0, true, true);
        }

        public PotionEffect getPrimaryEffect() {
            PotionEffectType type = effect("primary_effect");
            return type == null ? null : applied(type, true);
        }

        public PotionEffect getSecondaryEffect() {
            PotionEffectType type = effect("secondary_effect");
            return type == null || getTier() < 4 || type.equals(effect("primary_effect"))
                    ? null : applied(type, false);
        }

        public void setPrimaryEffect(PotionEffectType type) {
            put("primary_effect", type == null ? null : type.getKey().toString());
        }

        public void setSecondaryEffect(PotionEffectType type) {
            put("secondary_effect", type == null ? null : type.getKey().toString());
        }

        public double getEffectRange() {
            double range = nbt().get("Paper.Range") instanceof Number n ? n.doubleValue() : -1.0;
            return range < 0 ? getTier() * 10 + 10 : range;
        }

        public void setEffectRange(double range) { put("Paper.Range", range); }
        public void resetEffectRange() { put("Paper.Range", -1.0); }
    }

    // ----- расписной горшок, подозрительные блоки

    static final class PotState extends BlockSnapshots.Tile {
        PotState() { super(org.bukkit.block.DecoratedPot.class); }

        @Override
        BlockSnapshots.State blank() { return new PotState(); }

        private static String sideKey(org.bukkit.block.DecoratedPot.Side side) {
            if (side == null) {
                throw new IllegalArgumentException("side must not be null");
            }
            return side.name().toLowerCase(java.util.Locale.ROOT);
        }

        public Material getSherd(org.bukkit.block.DecoratedPot.Side side) {
            Object value = compound(nbt().get("sherds")).get(sideKey(side));
            Object id = value instanceof Map<?, ?> m ? m.get("id") : value;
            Material out = id instanceof String s ? Material.matchMaterial(s) : null;
            return out == null ? Material.BRICK : out;
        }

        public void setSherd(org.bukkit.block.DecoratedPot.Side side, Material sherd) {
            String key = sideKey(side);
            if (sherd != null && sherd != Material.BRICK && !sherd.getKey().getKey().endsWith("_pottery_sherd")) {
                throw new IllegalArgumentException("sherd is not a valid sherd material: " + sherd);
            }
            Map<String, Object> sherds = compound(nbt().get("sherds"));
            if (sherd == null || sherd == Material.BRICK) {
                sherds.remove(key);
            } else {
                Map<String, Object> template = new LinkedHashMap<>();
                template.put("id", sherd.getKey().toString());
                sherds.put(key, template);
            }
            put("sherds", sherds.isEmpty() ? null : sherds);
        }

        public Map<org.bukkit.block.DecoratedPot.Side, Material> getSherds() {
            Map<org.bukkit.block.DecoratedPot.Side, Material> out =
                    new java.util.EnumMap<>(org.bukkit.block.DecoratedPot.Side.class);
            for (var side : org.bukkit.block.DecoratedPot.Side.values()) {
                out.put(side, getSherd(side));
            }
            return out;
        }

        public List<Material> getShards() { return List.copyOf(getSherds().values()); }
    }

    static final class BrushableState extends BlockSnapshots.Tile {
        BrushableState() { super(org.bukkit.block.BrushableBlock.class); }

        @Override
        BlockSnapshots.State blank() { return new BrushableState(); }

        public ItemStack getItem() { return TileNbt.item(nbt().get("item")); }
        public void setItem(ItemStack item) { put("item", TileNbt.item(item)); }
    }

    // ----- флаг

    static final class BannerState extends BlockSnapshots.Tile {
        private DyeColor base;

        BannerState() { super(org.bukkit.block.Banner.class); }

        @Override
        BlockSnapshots.State blank() { return new BannerState(); }

        public DyeColor getBaseColor() {
            if (base != null) {
                return base;
            }
            String key = getType().getKey().getKey().replace("_wall_banner", "").replace("_banner", "");
            return DyeColor.valueOf(key.toUpperCase(java.util.Locale.ROOT));
        }

        /** Как у Paper: цвет задаёт блок, правка живёт только в снимке. */
        public void setBaseColor(DyeColor color) {
            if (color == null) {
                throw new IllegalArgumentException("color");
            }
            base = color;
        }

        public List<Pattern> getPatterns() {
            List<Pattern> out = new ArrayList<>();
            if (nbt().get("patterns") instanceof List<?> list) {
                for (Object o : list) {
                    if (o instanceof Map<?, ?> m && m.get("pattern") instanceof String id
                            && m.get("color") instanceof String color) {
                        var type = org.bukkit.Registry.BANNER_PATTERN.get(NamespacedKey.fromString(id));
                        if (type != null) {
                            out.add(new Pattern(DyeColor.valueOf(color.toUpperCase(java.util.Locale.ROOT)), type));
                        }
                    }
                }
            }
            return out;
        }

        @SuppressWarnings("deprecation")
        public void setPatterns(List<Pattern> patterns) {
            List<Object> out = new ArrayList<>();
            for (Pattern p : patterns) {
                Map<String, Object> entry = new LinkedHashMap<>();
                entry.put("pattern", p.getPattern().getKey().toString());
                entry.put("color", p.getColor().name().toLowerCase(java.util.Locale.ROOT));
                out.add(entry);
            }
            put("patterns", out.isEmpty() ? null : out);
        }

        public void addPattern(Pattern pattern) {
            List<Pattern> all = getPatterns();
            all.add(pattern);
            setPatterns(all);
        }

        public Pattern getPattern(int i) { return getPatterns().get(i); }

        public Pattern removePattern(int i) {
            List<Pattern> all = getPatterns();
            Pattern out = all.remove(i);
            setPatterns(all);
            return out;
        }

        public void setPattern(int i, Pattern pattern) {
            List<Pattern> all = getPatterns();
            all.set(i, pattern);
            setPatterns(all);
        }

        public int numberOfPatterns() { return getPatterns().size(); }
    }

    // ----- врата Края

    static final class GatewayState extends BlockSnapshots.Tile {
        GatewayState() { super(org.bukkit.block.EndGateway.class); }

        @Override
        BlockSnapshots.State blank() { return new GatewayState(); }

        public Location getExitLocation() {
            Object exit = nbt().get("exit_portal");
            if (exit == null) {
                return null;
            }
            int[] p = intArray(exit, 3);
            return new Location(block == null ? null : block.getWorld(), p[0], p[1], p[2]);
        }

        public void setExitLocation(Location location) {
            if (location == null) {
                put("exit_portal", null);
                return;
            }
            if (!java.util.Objects.equals(location.getWorld(), block == null ? null : block.getWorld())) {
                throw new IllegalArgumentException("Cannot set exit location to different world");
            }
            put("exit_portal", new int[] {location.getBlockX(), location.getBlockY(), location.getBlockZ()});
        }

        public boolean isExactTeleport() { return number(nbt(), "ExactTeleport", 0) != 0; }
        public void setExactTeleport(boolean exact) { put("ExactTeleport", exact ? (byte) 1 : null); }
        public long getAge() { return nbt().get("Age") instanceof Number n ? n.longValue() : 0L; }
        public void setAge(long age) { put("Age", age); }
    }
}
