package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import org.bukkit.DyeColor;
import org.bukkit.block.structure.Mirror;
import org.bukkit.block.structure.StructureRotation;
import org.bukkit.block.structure.UsageMode;
import org.bukkit.util.BlockVector;

/** Состояния блок-сущностей сверх {@link TileStates}: структурный блок, кровать, колокол и т. п. */
final class BlockStatesMore {
    private BlockStatesMore() {}

    /** Запрос `blk <операция> x y z [аргумент]` о блоке мира. */
    static String ask(BlockSnapshots.State state, String op, String arg) {
        org.bukkit.block.Block at = state.placed();
        return WorldImpl.request(at.getWorld(), "blk " + op + " " + at.getX() + " " + at.getY() + " " + at.getZ()
                + (arg.isEmpty() ? "" : " " + arg)).trim();
    }

    private static int[] numbers(String line, int size) {
        int[] out = new int[size];
        String[] f = line.split("\\s+");
        for (int i = 0; i < size && i < f.length; i++) {
            try {
                out[i] = Integer.parseInt(f[i]);
            } catch (NumberFormatException e) {
                return new int[size];
            }
        }
        return out;
    }

    // ----- структурный блок

    /** Поворот в NBT (`Rotation.getSerializedName`). */
    static String rotationName(StructureRotation rotation) {
        return rotation == StructureRotation.CLOCKWISE_180 ? "180" : rotation.name().toLowerCase(Locale.ROOT);
    }

    static final class StructureState extends BlockSnapshots.Tile {
        private static final int REACH = 48;

        StructureState() { super(org.bukkit.block.Structure.class); }

        @Override
        BlockSnapshots.State blank() { return new StructureState(); }

        private String text(String key) { return nbt().get(key) instanceof String s ? s : ""; }

        private int number(String key, int fallback) {
            return nbt().get(key) instanceof Number n ? n.intValue() : fallback;
        }

        private boolean flag(String key, boolean fallback) { return number(key, fallback ? 1 : 0) != 0; }
        private void mark(String key, boolean value) { put(key, (byte) (value ? 1 : 0)); }

        public String getStructureName() {
            String name = text("name");
            return name.startsWith("minecraft:") ? name.substring(10) : name;
        }

        public void setStructureName(String name) {
            com.google.common.base.Preconditions.checkArgument(name != null, "Structure Name cannot be null");
            org.bukkit.NamespacedKey key = name.isEmpty() ? null
                    : org.bukkit.NamespacedKey.fromString(name.toLowerCase(Locale.ROOT));
            put("name", key == null ? "" : key.toString());
        }

        public String getAuthor() { return text("author"); }

        public void setAuthor(String author) {
            com.google.common.base.Preconditions.checkArgument(author != null && !author.isEmpty(),
                    "Author Name cannot be null nor empty");
            put("author", author);
        }

        public void setAuthor(org.bukkit.entity.LivingEntity entity) {
            com.google.common.base.Preconditions.checkArgument(entity != null, "Structure Block author entity cannot be null");
            put("author", entity.getName());
        }

        public BlockVector getRelativePosition() {
            return new BlockVector(number("posX", 0), number("posY", 1), number("posZ", 0));
        }

        private static boolean within(int v, int min) { return v >= min && v <= REACH; }

        public void setRelativePosition(BlockVector vector) {
            com.google.common.base.Preconditions.checkArgument(within(vector.getBlockX(), -REACH)
                    && within(vector.getBlockY(), -REACH) && within(vector.getBlockZ(), -REACH),
                    "Structure Size (X, Y, Z) must be between -48 and 48 but got (%s)", vector);
            put("posX", vector.getBlockX());
            put("posY", vector.getBlockY());
            put("posZ", vector.getBlockZ());
        }

        public BlockVector getStructureSize() {
            return new BlockVector(number("sizeX", 0), number("sizeY", 0), number("sizeZ", 0));
        }

        public void setStructureSize(BlockVector vector) {
            com.google.common.base.Preconditions.checkArgument(within(vector.getBlockX(), 0)
                    && within(vector.getBlockY(), 0) && within(vector.getBlockZ(), 0),
                    "Structure Size (X, Y, Z) must be between 0 and 48 but got (%s)", vector);
            put("sizeX", vector.getBlockX());
            put("sizeY", vector.getBlockY());
            put("sizeZ", vector.getBlockZ());
        }

        private <E extends Enum<E>> E constant(String key, Class<E> type, E fallback) {
            String value = text(key);
            for (E e : type.getEnumConstants()) {
                String name = e == StructureRotation.CLOCKWISE_180 ? "180" : e.name();
                if (name.equalsIgnoreCase(value)) {
                    return e;
                }
            }
            return fallback;
        }

        public Mirror getMirror() { return constant("mirror", Mirror.class, Mirror.NONE); }
        public void setMirror(Mirror mirror) { put("mirror", mirror.name().toLowerCase(Locale.ROOT)); }

        public StructureRotation getRotation() {
            return constant("rotation", StructureRotation.class, StructureRotation.NONE);
        }

        public void setRotation(StructureRotation rotation) { put("rotation", rotationName(rotation)); }

        public UsageMode getUsageMode() { return constant("mode", UsageMode.class, UsageMode.DATA); }

        /** Режим хранится и в блок-сущности, и в состоянии блока. */
        public void setUsageMode(UsageMode mode) {
            put("mode", mode.name().toLowerCase(Locale.ROOT));
            if (data() instanceof org.bukkit.block.data.type.StructureBlock block) {
                block.setMode(org.bukkit.block.data.type.StructureBlock.Mode.valueOf(mode.name()));
            }
        }

        public boolean isIgnoreEntities() { return flag("ignoreEntities", true); }
        public void setIgnoreEntities(boolean value) { mark("ignoreEntities", value); }
        public boolean isShowAir() { return flag("showair", false); }
        public void setShowAir(boolean value) { mark("showair", value); }
        public boolean isBoundingBoxVisible() { return flag("showboundingbox", true); }
        public void setBoundingBoxVisible(boolean value) { mark("showboundingbox", value); }

        public float getIntegrity() { return nbt().get("integrity") instanceof Number n ? n.floatValue() : 1.0F; }

        public void setIntegrity(float integrity) {
            com.google.common.base.Preconditions.checkArgument(integrity >= 0.0F && integrity <= 1.0F,
                    "Integrity must be between 0.0f and 1.0f but got %s", integrity);
            put("integrity", integrity);
        }

        @Override
        public long getSeed() { return nbt().get("seed") instanceof Number n ? n.longValue() : 0L; }
        @Override
        public void setSeed(long seed) { put("seed", seed); }

        public String getMetadata() { return text("metadata"); }

        public void setMetadata(String metadata) {
            com.google.common.base.Preconditions.checkArgument(metadata != null, "Structure metadata cannot be null");
            if (getUsageMode() == UsageMode.DATA) {
                put("metadata", metadata);
            }
        }
    }

    // ----- кровать

    static final class BedState extends BlockSnapshots.Tile {
        BedState() { super(org.bukkit.block.Bed.class); }

        @Override
        BlockSnapshots.State blank() { return new BedState(); }

        public DyeColor getColor() {
            return DyeColor.valueOf(getType().getKey().getKey().replace("_bed", "").toUpperCase(Locale.ROOT));
        }

        public void setColor(DyeColor color) {
            throw new UnsupportedOperationException("Must set block type to appropriate bed colour");
        }
    }

    // ----- колокол

    static final class BellState extends BlockSnapshots.Tile {
        BellState() { super(org.bukkit.block.Bell.class); }

        @Override
        BlockSnapshots.State blank() { return new BellState(); }

        private int[] status() { return numbers(ask(this, "bell", ""), 4); }

        public boolean isShaking() { return status()[0] != 0; }
        public int getShakingTicks() { return status()[1]; }
        public boolean isResonating() { return status()[2] != 0; }
        public int getResonatingTicks() { return status()[3]; }

        /** {@code BellBlock.attemptToRing}; без стороны — та, куда смотрит колокол. */
        public boolean ring(org.bukkit.entity.Entity entity, org.bukkit.block.BlockFace direction) {
            org.bukkit.block.BlockFace face = direction;
            if (face == null) {
                face = data() instanceof org.bukkit.block.data.Directional d ? d.getFacing()
                        : org.bukkit.block.BlockFace.NORTH;
            }
            com.google.common.base.Preconditions.checkArgument(face.isCartesian() && face.getModY() == 0,
                    "Direction must be horizontal: %s", face);
            int id = switch (face) {
                case SOUTH -> 3;
                case WEST -> 4;
                case EAST -> 5;
                default -> 2;
            };
            return ask(this, "bell", "ring " + id).equals("1");
        }
    }

    // ----- проводник

    static final class ConduitState extends BlockSnapshots.Tile {
        ConduitState() { super(org.bukkit.block.Conduit.class); }

        @Override
        BlockSnapshots.State blank() { return new ConduitState(); }

        private String[] report() { return ask(this, "conduit", "").split("\n"); }
        private int[] head() { return numbers(report()[0], 3); }

        public boolean isActive() { return head()[0] != 0; }
        public boolean isHunting() { return head()[1] != 0; }
        public int getRange() { return head()[2]; }
        public int getFrameBlockCount() { return report().length - 1; }

        public java.util.Collection<org.bukkit.block.Block> getFrameBlocks() {
            String[] lines = report();
            List<org.bukkit.block.Block> out = new ArrayList<>();
            for (int i = 1; i < lines.length; i++) {
                int[] p = numbers(lines[i], 3);
                out.add(placed().getWorld().getBlockAt(p[0], p[1], p[2]));
            }
            return out;
        }

        /** Куб 8 блоков вокруг (`ConduitBlockEntity.getDestroyRangeAABB`). */
        public org.bukkit.util.BoundingBox getHuntingArea() {
            org.bukkit.block.Block at = placed();
            return new org.bukkit.util.BoundingBox(at.getX() - 8, at.getY() - 8, at.getZ() - 8,
                    at.getX() + 9, at.getY() + 9, at.getZ() + 9);
        }
    }

    // ----- скалк

    static final class ShriekerState extends BlockSnapshots.Tile {
        ShriekerState() { super(org.bukkit.block.SculkShrieker.class); }

        @Override
        BlockSnapshots.State blank() { return new ShriekerState(); }

        public int getWarningLevel() { return numbers(ask(this, "shrieker", ""), 1)[0]; }
        public void setWarningLevel(int level) { ask(this, "shrieker", Integer.toString(level)); }
        public void tryShriek(org.bukkit.entity.Player player) {
            ask(this, "shrieker", player == null ? "shriek" : "shriek " + player.getUniqueId());
        }
    }

    /** Частота последней вибрации — поле NBT; радиус слуха задан блоком. */
    static class SensorState extends BlockSnapshots.Tile {
        SensorState(Class<? extends org.bukkit.block.BlockState> iface) { super(iface); }

        @Override
        BlockSnapshots.State blank() { return new SensorState(iface); }

        public int getLastVibrationFrequency() {
            return nbt().get("last_vibration_frequency") instanceof Number n ? n.intValue() : 0;
        }

        public void setLastVibrationFrequency(int frequency) {
            com.google.common.base.Preconditions.checkArgument(frequency >= 0 && frequency <= 15,
                    "Vibration frequency must be between 0-15");
            put("last_vibration_frequency", frequency);
        }
    }
}
