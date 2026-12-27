package dev.chunkwake.bridge;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Random;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.structure.Mirror;
import org.bukkit.block.structure.StructureRotation;
import org.bukkit.util.BlockVector;

/**
 * {@code org.bukkit.structure.Structure} поверх формата шаблонов ванили
 * ({@code StructureTemplate}): блоки палитрой, NBT блок-сущностей и сущности.
 */
final class StructureImpl {
    record Entry(int x, int y, int z, int state, Map<String, Object> nbt) {}
    record Mob(double x, double y, double z, Map<String, Object> nbt) {}

    final org.bukkit.structure.Structure api = Stub.of(org.bukkit.structure.Structure.class, this);
    private int sx;
    private int sy;
    private int sz;
    /** Палитры строк состояний; у своих структур одна. */
    private final List<List<String>> palettes = new ArrayList<>();
    private final List<Entry> blocks = new ArrayList<>();
    private final List<Mob> entities = new ArrayList<>();
    private final Map<String, Object> pdc = new LinkedHashMap<>();
    private PdcImpl container;

    public BlockVector getSize() { return new BlockVector(sx, sy, sz); }
    public int getPaletteCount() { return palettes.size(); }
    public int getEntityCount() { return entities.size(); }

    public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() {
        if (container == null) {
            container = new PdcImpl(pdc, changed -> {
                if (changed != pdc) {
                    pdc.clear();
                    pdc.putAll(changed);
                }
            });
        }
        return container.api;
    }

    public List<org.bukkit.structure.Palette> getPalettes() {
        List<org.bukkit.structure.Palette> out = new ArrayList<>();
        for (List<String> palette : palettes) {
            out.add(Stub.of(org.bukkit.structure.Palette.class, new Palette(this, palette)));
        }
        return out;
    }

    record Palette(StructureImpl owner, List<String> states) {
        public int getBlockCount() { return owner.blocks.size(); }

        /** Непоставленные состояния; место — внутри структуры, не в мире. */
        public List<org.bukkit.block.BlockState> getBlocks() {
            List<org.bukkit.block.BlockState> out = new ArrayList<>(owner.blocks.size());
            for (Entry e : owner.blocks) {
                out.add(BlockSnapshots.unplaced(BlockDataImpl.parse(states.get(e.state())),
                        e.nbt() == null ? new LinkedHashMap<>() : BlockSnapshots.Tile.copyMap(e.nbt())));
            }
            return out;
        }
    }

    StructureImpl duplicate() {
        StructureImpl out = new StructureImpl();
        out.read(write());
        return out;
    }

    // ----- преобразования (`StructureTemplate.transform` вокруг нуля)

    static int[] turn(int x, int z, Mirror mirror, StructureRotation rotation) {
        if (mirror == Mirror.LEFT_RIGHT) {
            z = -z;
        } else if (mirror == Mirror.FRONT_BACK) {
            x = -x;
        }
        return switch (rotation) {
            case CLOCKWISE_90 -> new int[] {-z, x};
            case CLOCKWISE_180 -> new int[] {-x, -z};
            case COUNTERCLOCKWISE_90 -> new int[] {z, -x};
            default -> new int[] {x, z};
        };
    }

    /** То же для точки внутри блока: блок занимает [x, x + 1). */
    static double[] turn(double x, double z, Mirror mirror, StructureRotation rotation) {
        if (mirror == Mirror.LEFT_RIGHT) {
            z = 1 - z;
        } else if (mirror == Mirror.FRONT_BACK) {
            x = 1 - x;
        }
        return switch (rotation) {
            case CLOCKWISE_90 -> new double[] {1 - z, x};
            case CLOCKWISE_180 -> new double[] {1 - x, 1 - z};
            case COUNTERCLOCKWISE_90 -> new double[] {z, 1 - x};
            default -> new double[] {x, z};
        };
    }

    // ----- мир

    public void fill(Location corner, Location other, boolean includeEntities) {
        com.google.common.base.Preconditions.checkArgument(corner != null && other != null,
                "corners cannot be null");
        com.google.common.base.Preconditions.checkArgument(corner.getWorld() != null
                && corner.getWorld().equals(other.getWorld()), "corner1 and corner2 must be in the same world");
        Location min = new Location(corner.getWorld(), Math.min(corner.getBlockX(), other.getBlockX()),
                Math.min(corner.getBlockY(), other.getBlockY()), Math.min(corner.getBlockZ(), other.getBlockZ()));
        fill(min, new BlockVector(Math.abs(corner.getBlockX() - other.getBlockX()),
                Math.abs(corner.getBlockY() - other.getBlockY()),
                Math.abs(corner.getBlockZ() - other.getBlockZ())), includeEntities);
    }

    public void fill(Location origin, BlockVector size, boolean includeEntities) {
        com.google.common.base.Preconditions.checkArgument(origin != null && origin.getWorld() != null,
                "origin cannot be null");
        com.google.common.base.Preconditions.checkArgument(size.getBlockX() >= 1 && size.getBlockY() >= 1
                && size.getBlockZ() >= 1, "Size must be at least 1x1x1 but was %sx%sx%s",
                size.getBlockX(), size.getBlockY(), size.getBlockZ());
        World world = origin.getWorld();
        sx = size.getBlockX();
        sy = size.getBlockY();
        sz = size.getBlockZ();
        palettes.clear();
        blocks.clear();
        entities.clear();
        Map<String, Integer> palette = new LinkedHashMap<>();
        for (int x = 0; x < sx; x++) {
            for (int y = 0; y < sy; y++) {
                for (int z = 0; z < sz; z++) {
                    var block = world.getBlockAt(origin.getBlockX() + x, origin.getBlockY() + y,
                            origin.getBlockZ() + z);
                    BlockData data = block.getBlockData();
                    if (data.getMaterial() == org.bukkit.Material.STRUCTURE_VOID) {
                        continue;
                    }
                    int state = palette.computeIfAbsent(data.getAsString(), k -> palette.size());
                    Map<String, Object> nbt = BlockDataImpl.hasBlockEntity(BlockDataImpl.stateId(data))
                            ? BlockSnapshots.Tile.read(block) : null;
                    blocks.add(new Entry(x, y, z, state, nbt));
                }
            }
        }
        palettes.add(new ArrayList<>(palette.keySet()));
        if (!includeEntities) {
            return;
        }
        var box = new org.bukkit.util.BoundingBox(origin.getBlockX(), origin.getBlockY(), origin.getBlockZ(),
                origin.getBlockX() + sx, origin.getBlockY() + sy, origin.getBlockZ() + sz);
        for (var entity : world.getNearbyEntities(box)) {
            if (entity instanceof org.bukkit.entity.Player) {
                continue;
            }
            var snapshot = entity.createSnapshot();
            if (snapshot != null && Stub.impl(snapshot) instanceof SnapshotImpl made) {
                Location at = entity.getLocation();
                Map<String, Object> nbt = BlockSnapshots.Tile.copyMap(made.tags());
                nbt.put("id", made.getEntityType().getKey().toString());
                nbt.put("Rotation", new ArrayList<>(List.of(at.getYaw(), at.getPitch())));
                entities.add(new Mob(at.getX() - origin.getBlockX(), at.getY() - origin.getBlockY(),
                        at.getZ() - origin.getBlockZ(), nbt));
            }
        }
    }

    public void place(Location at, boolean includeEntities, StructureRotation rotation, Mirror mirror,
            int palette, float integrity, Random random) {
        com.google.common.base.Preconditions.checkArgument(at != null && at.getWorld() != null,
                "location cannot be null");
        com.google.common.base.Preconditions.checkArgument(rotation != null && mirror != null && random != null,
                "rotation, mirror and random cannot be null");
        com.google.common.base.Preconditions.checkArgument(integrity >= 0F && integrity <= 1F,
                "Integrity value (%S) must be between 0 and 1 inclusive", integrity);
        com.google.common.base.Preconditions.checkArgument(palette >= -1 && palette < Math.max(1, palettes.size()),
                "Palette index (%s) is out of range", palette);
        if (palettes.isEmpty()) {
            return;
        }
        World world = at.getWorld();
        List<String> states = palettes.get(palette < 0 ? random.nextInt(palettes.size()) : palette);
        BlockData[] data = new BlockData[states.size()];
        for (int i = 0; i < data.length; i++) {
            data[i] = BlockDataImpl.parse(states.get(i));
            data[i].mirror(mirror);
            data[i].rotate(rotation);
        }
        for (Entry e : blocks) {
            if (integrity < 1F && random.nextFloat() > integrity) {
                continue;
            }
            int[] p = turn(e.x(), e.z(), mirror, rotation);
            var block = world.getBlockAt(at.getBlockX() + p[0], at.getBlockY() + e.y(), at.getBlockZ() + p[1]);
            block.setBlockData(data[e.state()], false);
            if (e.nbt() != null && !e.nbt().isEmpty()) {
                Map<String, Object> nbt = BlockSnapshots.Tile.copyMap(e.nbt());
                nbt.keySet().removeAll(List.of("id", "x", "y", "z"));
                if (!nbt.isEmpty()) {
                    WorldImpl.request(world, "data block " + block.getX() + " " + block.getY() + " "
                            + block.getZ() + " " + PdcImpl.Nbt.encode(nbt));
                }
            }
        }
        if (!includeEntities) {
            return;
        }
        for (Mob mob : entities) {
            var type = mob.nbt().get("id") instanceof String id ? entityType(id) : null;
            if (type == null) {
                continue;
            }
            double[] p = turn(mob.x(), mob.z(), mirror, rotation);
            Location where = new Location(world, at.getBlockX() + p[0], at.getBlockY() + mob.y(),
                    at.getBlockZ() + p[1]);
            if (mob.nbt().get("Rotation") instanceof List<?> r && r.size() == 2) {
                float yaw = ((Number) r.get(0)).floatValue();
                yaw = mirror == Mirror.FRONT_BACK ? -yaw : mirror == Mirror.LEFT_RIGHT ? 180 - yaw : yaw;
                where.setYaw(yaw + 90 * rotation.ordinal());
                where.setPitch(((Number) r.get(1)).floatValue());
            }
            new SnapshotImpl(type, mob.nbt()).api.createEntity(where);
        }
    }

    public void place(org.bukkit.RegionAccessor region, BlockVector at, boolean includeEntities,
            StructureRotation rotation, Mirror mirror, int palette, float integrity, Random random) {
        if (!(region instanceof World world)) {
            throw new UnsupportedOperationException("chunkwake: structures are placed into worlds only");
        }
        place(new Location(world, at.getBlockX(), at.getBlockY(), at.getBlockZ()), includeEntities, rotation,
                mirror, palette, integrity, random);
    }

    private static org.bukkit.entity.EntityType entityType(String id) {
        for (var type : org.bukkit.entity.EntityType.values()) {
            if (type != org.bukkit.entity.EntityType.UNKNOWN && type.getKey().toString().equals(id)) {
                return type;
            }
        }
        return null;
    }

    // ----- NBT

    private static List<Object> ints(int x, int y, int z) { return new ArrayList<>(List.of(x, y, z)); }

    private static double number(Object list, int i) {
        if (list instanceof int[] a) {
            return a[i];
        }
        return list instanceof List<?> l && l.get(i) instanceof Number n ? n.doubleValue() : 0;
    }

    private static List<String> paletteOf(Object value) {
        List<String> out = new ArrayList<>();
        if (value instanceof List<?> list) {
            for (Object o : list) {
                Map<?, ?> m = (Map<?, ?>) o;
                StringBuilder state = new StringBuilder(String.valueOf(m.get("Name")));
                if (m.get("Properties") instanceof Map<?, ?> props && !props.isEmpty()) {
                    char sep = '[';
                    for (var p : props.entrySet()) {
                        state.append(sep).append(p.getKey()).append('=').append(p.getValue());
                        sep = ',';
                    }
                    state.append(']');
                }
                out.add(state.toString());
            }
        }
        return out;
    }

    private static List<Object> paletteNbt(List<String> states) {
        List<Object> out = new ArrayList<>();
        for (String state : states) {
            Map<String, Object> entry = new LinkedHashMap<>();
            int open = state.indexOf('[');
            entry.put("Name", open < 0 ? state : state.substring(0, open));
            if (open >= 0) {
                Map<String, Object> props = new LinkedHashMap<>();
                for (String kv : state.substring(open + 1, state.length() - 1).split(",")) {
                    String[] p = kv.split("=", 2);
                    props.put(p[0], p[1]);
                }
                entry.put("Properties", props);
            }
            out.add(entry);
        }
        return out;
    }

    Map<String, Object> write() {
        Map<String, Object> out = new LinkedHashMap<>();
        out.put("DataVersion", net.minecraft.SharedConstants.WORLD_VERSION);
        out.put("size", ints(sx, sy, sz));
        if (palettes.size() > 1) {
            List<Object> all = new ArrayList<>();
            palettes.forEach(p -> all.add(paletteNbt(p)));
            out.put("palettes", all);
        } else {
            out.put("palette", paletteNbt(palettes.isEmpty() ? List.of() : palettes.get(0)));
        }
        List<Object> list = new ArrayList<>();
        for (Entry e : blocks) {
            Map<String, Object> block = new LinkedHashMap<>();
            block.put("pos", ints(e.x(), e.y(), e.z()));
            block.put("state", e.state());
            if (e.nbt() != null) {
                block.put("nbt", BlockSnapshots.Tile.copyMap(e.nbt()));
            }
            list.add(block);
        }
        out.put("blocks", list);
        List<Object> mobs = new ArrayList<>();
        for (Mob mob : entities) {
            Map<String, Object> entity = new LinkedHashMap<>();
            entity.put("pos", new ArrayList<>(List.of(mob.x(), mob.y(), mob.z())));
            entity.put("blockPos", ints((int) Math.floor(mob.x()), (int) Math.floor(mob.y()),
                    (int) Math.floor(mob.z())));
            entity.put("nbt", BlockSnapshots.Tile.copyMap(mob.nbt()));
            mobs.add(entity);
        }
        out.put("entities", mobs);
        if (!pdc.isEmpty()) {
            out.put("BukkitValues", PdcImpl.copy(pdc));
        }
        return out;
    }

    @SuppressWarnings("unchecked")
    void read(Map<String, Object> nbt) {
        Object size = nbt.get("size");
        sx = (int) number(size, 0);
        sy = (int) number(size, 1);
        sz = (int) number(size, 2);
        palettes.clear();
        blocks.clear();
        entities.clear();
        pdc.clear();
        if (nbt.get("palettes") instanceof List<?> all) {
            all.forEach(p -> palettes.add(paletteOf(p)));
        } else if (nbt.get("palette") != null) {
            palettes.add(paletteOf(nbt.get("palette")));
        }
        if (nbt.get("blocks") instanceof List<?> list) {
            for (Object o : list) {
                Map<String, Object> m = (Map<String, Object>) o;
                Object pos = m.get("pos");
                blocks.add(new Entry((int) number(pos, 0), (int) number(pos, 1), (int) number(pos, 2),
                        ((Number) m.get("state")).intValue(), (Map<String, Object>) m.get("nbt")));
            }
        }
        if (nbt.get("entities") instanceof List<?> list) {
            for (Object o : list) {
                Map<String, Object> m = (Map<String, Object>) o;
                Object pos = m.get("pos");
                entities.add(new Mob(number(pos, 0), number(pos, 1), number(pos, 2),
                        (Map<String, Object>) m.get("nbt")));
            }
        }
        if (nbt.get("BukkitValues") instanceof Map<?, ?> values) {
            pdc.putAll((Map<String, Object>) values);
        }
    }

    static StructureImpl load(InputStream in) throws IOException {
        CompoundTag tag = NbtIo.readCompressed(in, NbtAccounter.unlimitedHeap());
        StructureImpl out = new StructureImpl();
        out.read(ItemNbtCodec.compoundToMap(tag));
        return out;
    }

    void save(OutputStream out) throws IOException {
        NbtIo.writeCompressed(ItemNbtCodec.mapToCompound(write()), out);
    }

    private static StructureImpl of(org.bukkit.structure.Structure structure) {
        if (Stub.impl(structure) instanceof StructureImpl impl) {
            return impl;
        }
        throw new IllegalArgumentException("chunkwake: foreign Structure " + structure);
    }

    /** {@code CraftStructureManager}: реестр в памяти и файлы {@code generated/<ns>/structure}. */
    static final class Manager {
        final org.bukkit.structure.StructureManager api =
                Stub.of(org.bukkit.structure.StructureManager.class, this);
        private final Map<org.bukkit.NamespacedKey, org.bukkit.structure.Structure> loaded = new LinkedHashMap<>();
        /** Найти файл шаблона (мир, датапаки, игра) и каталог для своих. */
        private final java.util.function.Function<org.bukkit.NamespacedKey, File> find;
        private final java.util.function.Function<org.bukkit.NamespacedKey, File> own;

        Manager(java.util.function.Function<org.bukkit.NamespacedKey, File> find,
                java.util.function.Function<org.bukkit.NamespacedKey, File> own) {
            this.find = find;
            this.own = own;
        }

        public Map<org.bukkit.NamespacedKey, org.bukkit.structure.Structure> getStructures() {
            return java.util.Collections.unmodifiableMap(loaded);
        }

        public org.bukkit.structure.Structure getStructure(org.bukkit.NamespacedKey key) {
            return loaded.get(java.util.Objects.requireNonNull(key, "structureKey"));
        }

        public org.bukkit.structure.Structure registerStructure(org.bukkit.NamespacedKey key,
                org.bukkit.structure.Structure structure) {
            java.util.Objects.requireNonNull(structure, "structure");
            return loaded.put(java.util.Objects.requireNonNull(key, "structureKey"), structure);
        }

        public org.bukkit.structure.Structure unregisterStructure(org.bukkit.NamespacedKey key) {
            return loaded.remove(java.util.Objects.requireNonNull(key, "structureKey"));
        }

        public org.bukkit.structure.Structure loadStructure(org.bukkit.NamespacedKey key, boolean register) {
            org.bukkit.structure.Structure out = loaded.get(java.util.Objects.requireNonNull(key, "structureKey"));
            if (out == null) {
                File file = find.apply(key);
                if (file == null || !file.isFile()) {
                    return null;
                }
                try {
                    out = loadStructure(file);
                } catch (IOException e) {
                    org.bukkit.Bukkit.getLogger().warning("Could not load structure " + key + ": " + e);
                    return null;
                }
                if (register) {
                    loaded.put(key, out);
                }
            }
            return out;
        }

        public org.bukkit.structure.Structure loadStructure(org.bukkit.NamespacedKey key) {
            return loadStructure(key, true);
        }

        public org.bukkit.structure.Structure loadStructure(File file) throws IOException {
            try (InputStream in = java.nio.file.Files.newInputStream(file.toPath())) {
                return load(in).api;
            }
        }

        public org.bukkit.structure.Structure loadStructure(InputStream in) throws IOException {
            return load(java.util.Objects.requireNonNull(in, "inputStream")).api;
        }

        public void saveStructure(org.bukkit.NamespacedKey key) {
            org.bukkit.structure.Structure structure = loaded.get(key);
            if (structure == null) {
                return;
            }
            try {
                saveStructure(key, structure);
            } catch (IOException e) {
                org.bukkit.Bukkit.getLogger().warning("Could not save structure " + key + ": " + e);
            }
        }

        public void saveStructure(org.bukkit.NamespacedKey key, org.bukkit.structure.Structure structure)
                throws IOException {
            saveStructure(getStructureFile(key), structure);
        }

        public void saveStructure(File file, org.bukkit.structure.Structure structure) throws IOException {
            if (file.getParentFile() != null) {
                java.nio.file.Files.createDirectories(file.getParentFile().toPath());
            }
            try (OutputStream out = java.nio.file.Files.newOutputStream(file.toPath())) {
                of(structure).save(out);
            }
        }

        public void saveStructure(OutputStream out, org.bukkit.structure.Structure structure) throws IOException {
            of(structure).save(java.util.Objects.requireNonNull(out, "outputStream"));
        }

        public void deleteStructure(org.bukkit.NamespacedKey key) throws IOException { deleteStructure(key, true); }

        public void deleteStructure(org.bukkit.NamespacedKey key, boolean unregister) throws IOException {
            if (unregister) {
                loaded.remove(key);
            }
            java.nio.file.Files.deleteIfExists(getStructureFile(key).toPath());
        }

        public File getStructureFile(org.bukkit.NamespacedKey key) {
            java.util.Objects.requireNonNull(key, "structureKey");
            com.google.common.base.Preconditions.checkArgument(!key.getKey().contains(".."),
                    "Invalid structure name: %s", key);
            return own.apply(key);
        }

        public org.bukkit.structure.Structure createStructure() { return new StructureImpl().api; }

        public org.bukkit.structure.Structure copy(org.bukkit.structure.Structure structure) {
            return of(structure).duplicate().api;
        }
    }
}
