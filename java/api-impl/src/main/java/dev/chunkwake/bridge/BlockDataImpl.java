package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Axis;
import org.bukkit.Color;
import org.bukkit.Instrument;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.Note;
import org.bukkit.block.BlockFace;
import org.bukkit.block.BlockSupport;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.structure.Mirror;
import org.bukkit.block.structure.StructureRotation;
import org.bukkit.inventory.ItemStack;

/**
 * {@link BlockData}: блок и значения всех его свойств, как ванильное состояние.
 * Прокси реализует ровно тот интерфейс, что назвал Paper ({@code Stairs},
 * {@code Door}…), так что приведения и {@code instanceof} плагинов честные.
 * Методы с одним именем и разным типом возврата живут в {@link BlockDataTypes}.
 */
public class BlockDataImpl {
    /** {@code parsed}: заданы все свойства (состояние из мира). */
    private static final int[] ALL = new int[0];
    /** Разобранные строки состояний: {@code getBlockData} зовут очень часто. */
    private static final Map<String, BlockDataImpl> PARSED = new ConcurrentHashMap<>();
    private static final int PARSED_LIMIT = 100_000;

    private static final BlockFace[] ROTATION_CYCLE = {
        BlockFace.SOUTH, BlockFace.SOUTH_SOUTH_WEST, BlockFace.SOUTH_WEST, BlockFace.WEST_SOUTH_WEST,
        BlockFace.WEST, BlockFace.WEST_NORTH_WEST, BlockFace.NORTH_WEST, BlockFace.NORTH_NORTH_WEST,
        BlockFace.NORTH, BlockFace.NORTH_NORTH_EAST, BlockFace.NORTH_EAST, BlockFace.EAST_NORTH_EAST,
        BlockFace.EAST, BlockFace.EAST_SOUTH_EAST, BlockFace.SOUTH_EAST, BlockFace.SOUTH_SOUTH_EAST
    };
    /** Порядок {@code Direction}: биты прочных граней и порядок граней Paper. */
    private static final BlockFace[] DIRECTIONS = {
        BlockFace.DOWN, BlockFace.UP, BlockFace.NORTH, BlockFace.SOUTH, BlockFace.WEST, BlockFace.EAST
    };

    BlockDataTable.Def def;
    /** Значения свойств в порядке {@code def.props}. */
    String[] vals;
    /** Заданные свойства в порядке строки; {@code null} — после правки. */
    private int[] parsed;
    /** NMS-состояние, из которого создан объект (CE); сбрасывается правкой. */
    private net.minecraft.world.level.block.state.BlockState nms;

    BlockDataImpl() {}

    // ----- создание

    private static BlockDataImpl create(BlockDataTable.Def def) {
        BlockDataImpl impl = BlockDataTypes.create(def.iface);
        impl.def = def;
        return impl;
    }

    private BlockDataImpl copy() {
        BlockDataImpl c = create(def);
        c.vals = vals.clone();
        c.parsed = parsed;
        c.nms = nms;
        return c;
    }

    BlockData api() {
        Class<?>[] proxy = def.proxy;
        if (proxy == null) {
            proxy = def.iface == null || def.iface == BlockData.class
                    ? new Class<?>[] {BlockData.class, org.bukkit.craftbukkit.block.data.CraftBlockData.class}
                    : new Class<?>[] {def.iface, BlockData.class,
                        org.bukkit.craftbukkit.block.data.CraftBlockData.class};
            def.proxy = proxy;
        }
        return (BlockData) Stub.ofAll(proxy, this);
    }

    /** Блок по умолчанию ({@code Material.createBlockData}); вне таблицы — {@code null}. */
    static BlockData defaults(String name) {
        BlockDataTable.Def def = BlockDataTable.of(name);
        if (def == null) {
            return null;
        }
        BlockDataImpl impl = create(def);
        impl.vals = def.state(def.defaultState);
        impl.parsed = ALL;
        return impl.api();
    }

    /** BlockData поверх реального NMS-состояния (CE BlockStateBase#asBlockData). */
    public static BlockData fromState(net.minecraft.world.level.block.state.BlockState state) {
        if (state == null) {
            return parse("minecraft:air");
        }
        Map<String, String> props = new LinkedHashMap<>();
        for (Map.Entry<net.minecraft.world.level.block.state.properties.Property<?>, Comparable<?>> entry
                : state.getValues().entrySet()) {
            props.put(entry.getKey().getName(),
                    entry.getValue().toString().toLowerCase(Locale.ROOT));
        }
        BlockDataImpl impl = build(state.getBlock().id(), props);
        impl.parsed = ALL;
        impl.nms = state;
        return impl.api();
    }

    /** Из строки моста; пустая строка — воздух. Незнакомые свойства не проверяются. */
    public static BlockData parse(String s) {
        if (s == null || s.isEmpty()) {
            s = "minecraft:air";
        }
        BlockDataImpl known = PARSED.get(s);
        if (known != null) {
            return known.copy().api();
        }
        int open = s.indexOf('[');
        String name = open < 0 ? s : s.substring(0, open);
        Map<String, String> props = new LinkedHashMap<>();
        if (open >= 0) {
            for (String kv : s.substring(open + 1, s.length() - 1).split(",")) {
                int eq = kv.indexOf('=');
                if (eq > 0) {
                    props.put(kv.substring(0, eq).trim(), kv.substring(eq + 1).trim());
                }
            }
        }
        BlockDataImpl impl = build(name, props);
        if (impl.def.rows != null && PARSED.size() < PARSED_LIMIT) {
            PARSED.put(s, impl.copy());
        }
        return impl.api();
    }

    /**
     * Разбор строки плагина ({@code Server.createBlockData}): неизвестный блок,
     * свойство или значение — {@code IllegalArgumentException}, как у Paper.
     */
    static BlockData parseStrict(String data) {
        String s = data.trim();
        int open = s.indexOf('[');
        String name = open < 0 ? s : s.substring(0, open);
        if (name.indexOf(':') < 0) {
            name = "minecraft:" + name;
        }
        BlockDataTable.Def def = BlockDataTable.of(name);
        boolean bad = def == null || open >= 0 && !s.endsWith("]");
        if (!bad && open >= 0 && s.length() > open + 2) {
            Set<String> seen = new LinkedHashSet<>();
            for (String kv : s.substring(open + 1, s.length() - 1).split(",", -1)) {
                int eq = kv.indexOf('=');
                String key = eq < 0 ? "" : kv.substring(0, eq).trim();
                int prop = def.prop(key);
                if (prop < 0 || !def.allows(prop, kv.substring(eq + 1).trim()) || !seen.add(key)) {
                    bad = true;
                    break;
                }
            }
        }
        if (bad) {
            throw new IllegalArgumentException("Could not parse data: " + data);
        }
        return parse(open < 0 || s.length() == open + 2 ? name : name + s.substring(open));
    }

    private static BlockDataImpl build(String name, Map<String, String> props) {
        BlockDataTable.Def def = BlockDataTable.of(name);
        if (def == null) {
            def = BlockDataTable.foreign(name, props.keySet().toArray(String[]::new));
        }
        BlockDataImpl impl = create(def);
        impl.vals = def.state(def.defaultState);
        int[] given = new int[props.size()];
        int n = 0;
        for (Map.Entry<String, String> e : props.entrySet()) {
            int i = def.prop(e.getKey());
            if (i >= 0) {
                impl.vals[i] = e.getValue();
                given[n++] = i;
            }
        }
        impl.parsed = n == def.props.length ? ALL : java.util.Arrays.copyOf(given, n);
        return impl;
    }

    /** Состояние по сетевому ID (`Block.BLOCK_STATE_REGISTRY`). */
    static BlockData fromId(int id) {
        net.minecraft.world.level.block.state.BlockState state =
                net.minecraft.world.level.block.Block.BLOCK_STATE_REGISTRY.byId(id);
        if (state == null) {
            state = net.minecraft.world.level.block.Blocks.AIR.defaultBlockState();
        }
        return fromState(state);
    }

    /** Материал состояния по сетевому ID (для `ChunkData.getType`). */
    static Material material(int id) {
        if (id < 0 || id >= MATERIALS.length) {
            return findMaterial(id);
        }
        Material known = MATERIALS[id];
        if (known == null) {
            known = findMaterial(id);
            MATERIALS[id] = known;
        }
        return known;
    }

    /** Материалы по номеру состояния: популяторы перебирают ими весь чанк. */
    private static final Material[] MATERIALS = new Material[1 << 16];

    private static Material findMaterial(int id) {
        net.minecraft.world.level.block.state.BlockState state =
                net.minecraft.world.level.block.Block.BLOCK_STATE_REGISTRY.byId(id);
        if (state == null) {
            return Material.AIR;
        }
        String name = state.getBlock().id();
        BlockDataTable.Def def = BlockDataTable.of(name);
        return (def == null ? BlockDataTable.foreign(name, new String[0]) : def).material();
    }

    /** Есть ли у состояния блок-сущность (флаг из {@link BlockBootstrap}). */
    static boolean hasBlockEntity(int id) {
        net.minecraft.world.level.block.state.BlockState state =
                net.minecraft.world.level.block.Block.BLOCK_STATE_REGISTRY.byId(id);
        return state != null && state.hasBlockEntity();
    }

    /** Сетевой ID состояния для `BlockDisplay`. */
    static int stateId(BlockData data) {
        if (data == null) {
            return net.minecraft.world.level.block.Block.getId(
                    net.minecraft.world.level.block.Blocks.AIR.defaultBlockState());
        }
        Object impl = Stub.impl(data);
        if (impl instanceof BlockDataImpl block) {
            return net.minecraft.world.level.block.Block.getId(block.getState());
        }
        throw new IllegalArgumentException("chunkwake: foreign BlockData " + data);
    }

    public net.minecraft.world.level.block.state.BlockState getState() {
        if (nms != null) {
            return nms;
        }
        if (def.rows == null) {
            return lookup();
        }
        return def.state(def.index(vals), this::lookup);
    }

    private net.minecraft.world.level.block.state.BlockState lookup() {
        net.minecraft.world.level.block.Block block =
                net.minecraft.core.registries.BuiltInRegistries.BLOCK.getValue(
                        net.minecraft.resources.Identifier.parse(def.name));
        if (block == null) {
            block = new net.minecraft.world.level.block.Block(def.name);
        }
        Map<net.minecraft.world.level.block.state.properties.Property<?>, Comparable<?>> values =
                new LinkedHashMap<>();
        for (net.minecraft.world.level.block.state.properties.Property<?> p
                : block.getStateDefinition().getProperties()) {
            int i = def.prop(p.getName());
            if (i >= 0) {
                p.parseValue(vals[i]).ifPresent(v -> values.put(p, (Comparable<?>) v));
            }
        }
        net.minecraft.world.level.block.state.BlockState found = block.stateFor(values);
        return found == null ? block.defaultBlockState() : found;
    }

    // ----- общее BlockData

    public Material getMaterial() { return def.material(); }

    public String getAsString() { return string(ALL); }

    public String getAsString(boolean hideUnspecified) {
        return string(hideUnspecified && parsed != null ? parsed : ALL);
    }

    private String string(int[] only) {
        int count = only == ALL ? def.props.length : only.length;
        if (count == 0) {
            return def.name;
        }
        StringBuilder b = new StringBuilder(def.name).append('[');
        for (int k = 0; k < count; k++) {
            int i = only == ALL ? k : only[k];
            b.append(def.props[i]).append('=').append(vals[i]).append(',');
        }
        b.setCharAt(b.length() - 1, ']');
        return b.toString();
    }

    public BlockData clone() { return copy().api(); }

    private static BlockDataImpl other(BlockData data) {
        if (!(Stub.impl(data) instanceof BlockDataImpl impl)) {
            throw new IllegalArgumentException("chunkwake: foreign BlockData " + data);
        }
        return impl;
    }

    public BlockData merge(BlockData data) {
        BlockDataImpl o = other(data);
        if (o.parsed == null) {
            throw new IllegalArgumentException("Block data not created via string parsing");
        }
        if (!o.def.name.equals(def.name)) {
            throw new IllegalArgumentException(
                    "States have different types (got " + o.def.name + ", expected " + def.name + ")");
        }
        BlockDataImpl c = copy();
        c.parsed = null;
        c.nms = null;
        int count = o.parsed == ALL ? o.def.props.length : o.parsed.length;
        for (int k = 0; k < count; k++) {
            int i = o.parsed == ALL ? k : o.parsed[k];
            int here = def.prop(o.def.props[i]);
            if (here >= 0) {
                c.vals[here] = o.vals[i];
            }
        }
        return c.api();
    }

    public boolean matches(BlockData data) {
        if (!(Stub.impl(data) instanceof BlockDataImpl o) || !o.def.name.equals(def.name)) {
            return false;
        }
        return valueEquals(o) || o.parsed != null && valueEquals(Stub.impl(merge(data)));
    }

    private boolean valueEquals(Object o) {
        return o instanceof BlockDataImpl b && b.def.name.equals(def.name)
                && java.util.Arrays.equals(b.vals, vals);
    }

    @Override
    public boolean equals(Object o) { return this == o || valueEquals(o); }

    @Override
    public int hashCode() { return def.name.hashCode() * 31 + java.util.Arrays.hashCode(vals); }

    @Override
    public String toString() { return "CraftBlockData{" + getAsString() + "}"; }

    // ----- доступ к свойствам

    final String value(String prop) {
        int i = def.prop(prop);
        if (i < 0) {
            throw new IllegalArgumentException("Cannot get property " + prop + " as it does not exist in " + def.name);
        }
        return vals[i];
    }

    final void value(String prop, String value) {
        int i = def.prop(prop);
        if (i < 0 || !def.allows(i, value)) {
            throw new IllegalArgumentException(
                    "Cannot set property " + prop + " to " + value + " on " + def.name);
        }
        vals[i] = value;
        parsed = null;
        nms = null;
    }

    final boolean flag(String prop) { return "true".equals(value(prop)); }
    final void flag(String prop, boolean v) { value(prop, Boolean.toString(v)); }
    final int num(String prop) { return Integer.parseInt(value(prop)); }
    final void num(String prop, int v) { value(prop, Integer.toString(v)); }

    final int min(String prop) { return bound(prop, true); }
    final int max(String prop) { return bound(prop, false); }

    private int bound(String prop, boolean min) {
        int i = def.prop(prop);
        if (i < 0) {
            throw new IllegalArgumentException(def.name + " has no property " + prop);
        }
        int out = min ? Integer.MAX_VALUE : Integer.MIN_VALUE;
        for (String v : def.values[i]) {
            int n = Integer.parseInt(v);
            out = min ? Math.min(out, n) : Math.max(out, n);
        }
        return out;
    }

    final <E extends Enum<E>> E constant(String prop, Class<E> type) {
        return Enum.valueOf(type, value(prop).toUpperCase(Locale.ROOT));
    }

    final void constant(String prop, Enum<?> v) {
        if (v == null) {
            throw new IllegalArgumentException(prop + " cannot be null!");
        }
        value(prop, v.name().toLowerCase(Locale.ROOT));
    }

    final <E extends Enum<E>> Set<E> constants(String prop, Class<E> type) {
        Set<E> out = new LinkedHashSet<>();
        int i = def.prop(prop);
        for (String v : i < 0 ? new String[0] : def.values[i]) {
            out.add(Enum.valueOf(type, v.toUpperCase(Locale.ROOT)));
        }
        return java.util.Collections.unmodifiableSet(out);
    }

    private static String side(BlockFace face) {
        if (face == null) {
            throw new IllegalArgumentException("blockFace cannot be null!");
        }
        return face.name().toLowerCase(Locale.ROOT);
    }

    /** Свойство стороны ({@code north=…}); не та грань — отказ. */
    final String sideProp(BlockFace face) {
        String prop = side(face);
        if (def.prop(prop) < 0) {
            throw new IllegalArgumentException("Invalid blockFace, only " + getAllowedFaces() + " are allowed!");
        }
        return prop;
    }

    // ----- Directional / MultipleFacing

    public BlockFace getFacing() { return constant("facing", BlockFace.class); }

    public void setFacing(BlockFace face) { value("facing", side(face)); }

    public Set<BlockFace> getFaces() {
        if (def.prop("facing") >= 0) {
            return constants("facing", BlockFace.class);
        }
        Set<BlockFace> out = new LinkedHashSet<>();
        for (BlockFace face : DIRECTIONS) {
            int i = def.prop(face.name().toLowerCase(Locale.ROOT));
            if (i >= 0 && "true".equals(vals[i])) {
                out.add(face);
            }
        }
        return java.util.Collections.unmodifiableSet(out);
    }

    public Set<BlockFace> getAllowedFaces() {
        Set<BlockFace> out = new LinkedHashSet<>();
        for (BlockFace face : DIRECTIONS) {
            if (def.prop(face.name().toLowerCase(Locale.ROOT)) >= 0) {
                out.add(face);
            }
        }
        return java.util.Collections.unmodifiableSet(out);
    }

    public boolean hasFace(BlockFace face) { return flag(sideProp(face)); }
    public void setFace(BlockFace face, boolean has) { flag(sideProp(face), has); }

    // ----- простые свойства

    public boolean isPowered() { return flag("powered"); }
    public void setPowered(boolean v) { flag("powered", v); }
    public boolean isOpen() { return flag("open"); }
    public void setOpen(boolean v) { flag("open", v); }
    public boolean isWaterlogged() { return flag("waterlogged"); }
    public void setWaterlogged(boolean v) { flag("waterlogged", v); }
    public boolean isLit() { return flag("lit"); }
    public void setLit(boolean v) { flag("lit", v); }
    public boolean isAttached() { return flag("attached"); }
    public void setAttached(boolean v) { flag("attached", v); }
    public boolean isHanging() { return flag("hanging"); }
    public void setHanging(boolean v) { flag("hanging", v); }
    public boolean isSnowy() { return flag("snowy"); }
    public void setSnowy(boolean v) { flag("snowy", v); }

    public int getAge() { return num("age"); }
    public void setAge(int v) { num("age", v); }
    public int getMaximumAge() { return max("age"); }
    public int getLevel() { return num("level"); }
    public void setLevel(int v) { num("level", v); }
    public int getMaximumLevel() { return max("level"); }
    public int getMinimumLevel() { return min("level"); }
    public int getPower() { return num("power"); }
    public void setPower(int v) { num("power", v); }
    public int getMaximumPower() { return max("power"); }
    public int getStage() { return num("stage"); }
    public void setStage(int v) { num("stage", v); }
    public int getMaximumStage() { return max("stage"); }
    public int getHatch() { return num("hatch"); }
    public void setHatch(int v) { num("hatch", v); }
    public int getMaximumHatch() { return max("hatch"); }
    public int getDusted() { return num("dusted"); }
    public void setDusted(int v) { num("dusted", v); }
    public int getMaximumDusted() { return max("dusted"); }
    public int getSegmentAmount() { return num("segment_amount"); }
    public void setSegmentAmount(int v) { num("segment_amount", v); }
    public int getMinimumSegmentAmount() { return min("segment_amount"); }
    public int getMaximumSegmentAmount() { return max("segment_amount"); }
    public int getDistance() { return num("distance"); }
    public void setDistance(int v) { num("distance", v); }
    public int getMinimumDistance() { return min("distance"); }
    public int getMaximumDistance() { return max("distance"); }

    public org.bukkit.block.data.Bisected.Half getHalf() {
        String half = value("half");
        return half.equals("top") || half.equals("upper")
                ? org.bukkit.block.data.Bisected.Half.TOP : org.bukkit.block.data.Bisected.Half.BOTTOM;
    }

    public void setHalf(org.bukkit.block.data.Bisected.Half half) {
        if (half == null) {
            throw new IllegalArgumentException("half cannot be null!");
        }
        boolean top = half == org.bukkit.block.data.Bisected.Half.TOP;
        int i = def.prop("half");
        boolean doorLike = i >= 0 && def.allows(i, "upper");
        value("half", doorLike ? top ? "upper" : "lower" : top ? "top" : "bottom");
    }

    public Axis getAxis() { return constant("axis", Axis.class); }
    public void setAxis(Axis axis) { constant("axis", axis); }
    public Set<Axis> getAxes() { return constants("axis", Axis.class); }

    public org.bukkit.block.data.FaceAttachable.AttachedFace getAttachedFace() {
        return constant("face", org.bukkit.block.data.FaceAttachable.AttachedFace.class);
    }

    public void setAttachedFace(org.bukkit.block.data.FaceAttachable.AttachedFace face) { constant("face", face); }

    public org.bukkit.block.data.SideChaining.ChainPart getSideChain() {
        return constant("side_chain", org.bukkit.block.data.SideChaining.ChainPart.class);
    }

    public void setSideChain(org.bukkit.block.data.SideChaining.ChainPart part) { constant("side_chain", part); }

    public BlockFace getRotation() { return ROTATION_CYCLE[num("rotation")]; }

    public void setRotation(BlockFace face) {
        if (face == null) {
            throw new IllegalArgumentException("blockFace cannot be null!");
        }
        if (face == BlockFace.SELF || face.getModY() != 0) {
            throw new IllegalArgumentException("Invalid face, only horizontal face are allowed for this property!");
        }
        org.bukkit.util.Vector dir = face.getDirection();
        float angle = (float) -Math.toDegrees(Math.atan2(dir.getX(), dir.getZ()));
        num("rotation", (int) Math.floor(angle * 16.0F / 360.0F + 0.5) & 15);
    }

    // ----- свойства отдельных типов

    public boolean isOccupied() { return flag("occupied"); }
    public void setOccupied(boolean v) { flag("occupied", v); }
    public org.bukkit.block.data.type.Bed.Part getPart() {
        return constant("part", org.bukkit.block.data.type.Bed.Part.class);
    }
    public void setPart(org.bukkit.block.data.type.Bed.Part part) { constant("part", part); }
    public org.bukkit.block.data.type.Bamboo.Leaves getLeaves() {
        return constant("leaves", org.bukkit.block.data.type.Bamboo.Leaves.class);
    }
    public void setLeaves(org.bukkit.block.data.type.Bamboo.Leaves leaves) { constant("leaves", leaves); }
    public int getHoneyLevel() { return num("honey_level"); }
    public void setHoneyLevel(int v) { num("honey_level", v); }
    public int getMaximumHoneyLevel() { return max("honey_level"); }
    public org.bukkit.block.data.type.Bell.Attachment getAttachment() {
        return constant("attachment", org.bukkit.block.data.type.Bell.Attachment.class);
    }
    public void setAttachment(org.bukkit.block.data.type.Bell.Attachment a) { constant("attachment", a); }
    public org.bukkit.block.data.type.BigDripleaf.Tilt getTilt() {
        return constant("tilt", org.bukkit.block.data.type.BigDripleaf.Tilt.class);
    }
    public void setTilt(org.bukkit.block.data.type.BigDripleaf.Tilt tilt) { constant("tilt", tilt); }

    public boolean hasBottle(int i) { return flag("has_bottle_" + i); }
    public void setBottle(int i, boolean has) { flag("has_bottle_" + i, has); }
    public Set<Integer> getBottles() { return slots("has_bottle_", "", getMaximumBottles()); }
    public int getMaximumBottles() { return 3; }
    public boolean isSlotOccupied(int i) { return flag("slot_" + i + "_occupied"); }
    public void setSlotOccupied(int i, boolean has) { flag("slot_" + i + "_occupied", has); }
    public Set<Integer> getOccupiedSlots() { return slots("slot_", "_occupied", getMaximumOccupiedSlots()); }
    public int getMaximumOccupiedSlots() { return 6; }

    private Set<Integer> slots(String before, String after, int count) {
        Set<Integer> out = new LinkedHashSet<>();
        for (int i = 0; i < count; i++) {
            if (flag(before + i + after)) {
                out.add(i);
            }
        }
        return java.util.Collections.unmodifiableSet(out);
    }

    public boolean isDrag() { return flag("drag"); }
    public void setDrag(boolean v) { flag("drag", v); }
    public int getBites() { return num("bites"); }
    public void setBites(int v) { num("bites", v); }
    public int getMaximumBites() { return max("bites"); }
    public boolean isSignalFire() { return flag("signal_fire"); }
    public void setSignalFire(boolean v) { flag("signal_fire", v); }
    public int getCandles() { return num("candles"); }
    public void setCandles(int v) { num("candles", v); }
    public int getMinimumCandles() { return min("candles"); }
    public int getMaximumCandles() { return max("candles"); }
    public boolean hasBerries() { return flag("berries"); }
    public void setBerries(boolean v) { flag("berries", v); }
    public boolean isConditional() { return flag("conditional"); }
    public void setConditional(boolean v) { flag("conditional", v); }
    public org.bukkit.block.data.type.CopperGolemStatue.Pose getCopperGolemPose() {
        return constant("copper_golem_pose", org.bukkit.block.data.type.CopperGolemStatue.Pose.class);
    }
    public void setCopperGolemPose(org.bukkit.block.data.type.CopperGolemStatue.Pose pose) {
        constant("copper_golem_pose", pose);
    }
    public boolean isCrafting() { return flag("crafting"); }
    public void setCrafting(boolean v) { flag("crafting", v); }
    public boolean isTriggered() { return flag("triggered"); }
    public void setTriggered(boolean v) { flag("triggered", v); }
    public org.bukkit.block.Orientation getOrientation() {
        return constant("orientation", org.bukkit.block.Orientation.class);
    }
    public void setOrientation(org.bukkit.block.Orientation o) { constant("orientation", o); }
    public org.bukkit.block.data.type.CreakingHeart.State getCreakingHeartState() {
        return constant("creaking_heart_state", org.bukkit.block.data.type.CreakingHeart.State.class);
    }
    public void setCreakingHeartState(org.bukkit.block.data.type.CreakingHeart.State s) {
        constant("creaking_heart_state", s);
    }
    public boolean isNatural() { return flag("natural"); }
    public void setNatural(boolean v) { flag("natural", v); }
    public boolean isInverted() { return flag("inverted"); }
    public void setInverted(boolean v) { flag("inverted", v); }
    public boolean isCracked() { return flag("cracked"); }
    public void setCracked(boolean v) { flag("cracked", v); }
    public org.bukkit.block.data.type.Door.Hinge getHinge() {
        return constant("hinge", org.bukkit.block.data.type.Door.Hinge.class);
    }
    public void setHinge(org.bukkit.block.data.type.Door.Hinge hinge) { constant("hinge", hinge); }
    public int getHydration() { return num("hydration"); }
    public void setHydration(int v) { num("hydration", v); }
    public int getMaximumHydration() { return max("hydration"); }
    public boolean hasEye() { return flag("eye"); }
    public void setEye(boolean v) { flag("eye", v); }
    public int getMoisture() { return num("moisture"); }
    public void setMoisture(int v) { num("moisture", v); }
    public int getMaximumMoisture() { return max("moisture"); }
    public int getFlowerAmount() { return num("flower_amount"); }
    public void setFlowerAmount(int v) { num("flower_amount", v); }
    public int getMinimumFlowerAmount() { return min("flower_amount"); }
    public int getMaximumFlowerAmount() { return max("flower_amount"); }
    public boolean isInWall() { return flag("in_wall"); }
    public void setInWall(boolean v) { flag("in_wall", v); }
    public boolean isTip() { return flag("tip"); }
    public void setTip(boolean v) { flag("tip", v); }
    public boolean isEnabled() { return flag("enabled"); }
    public void setEnabled(boolean v) { flag("enabled", v); }
    public boolean hasRecord() { return flag("has_record"); }
    public void setHasRecord(boolean v) { flag("has_record", v); }
    public boolean isPersistent() { return flag("persistent"); }
    public void setPersistent(boolean v) { flag("persistent", v); }
    public boolean hasBook() { return flag("has_book"); }
    public void setHasBook(boolean v) { flag("has_book", v); }
    public boolean isBottom() { return flag("bottom"); }
    public void setBottom(boolean v) { flag("bottom", v); }
    public org.bukkit.block.data.type.Wall.Height getHeight(BlockFace face) {
        return constant(sideProp(face), org.bukkit.block.data.type.Wall.Height.class);
    }
    public void setHeight(BlockFace face, org.bukkit.block.data.type.Wall.Height height) {
        constant(sideProp(face), height);
    }
    public boolean isUp() { return flag("up"); }
    public void setUp(boolean v) { flag("up", v); }
    public Instrument getInstrument() {
        // Имена ванили и Bukkit расходятся (harp — PIANO); порядок общий.
        String now = value("instrument");
        return Instrument.values()[List.of(def.values[def.prop("instrument")]).indexOf(now)];
    }
    public void setInstrument(Instrument instrument) {
        if (instrument == null) {
            throw new IllegalArgumentException("instrument cannot be null!");
        }
        value("instrument", def.values[def.prop("instrument")][instrument.ordinal()]);
    }
    @SuppressWarnings("deprecation")
    public Note getNote() { return new Note(num("note")); }
    @SuppressWarnings("deprecation")
    public void setNote(Note note) {
        if (note == null) {
            throw new IllegalArgumentException("note cannot be null!");
        }
        num("note", note.getId());
    }
    public boolean isExtended() { return flag("extended"); }
    public void setExtended(boolean v) { flag("extended", v); }
    public boolean isShort() { return flag("short"); }
    public void setShort(boolean v) { flag("short", v); }
    public org.bukkit.block.data.type.PotentSulfur.State getPotentSulfurState() {
        return constant("potent_sulfur_state", org.bukkit.block.data.type.PotentSulfur.State.class);
    }
    public void setPotentSulfurState(org.bukkit.block.data.type.PotentSulfur.State s) {
        constant("potent_sulfur_state", s);
    }
    public int getDelay() { return num("delay"); }
    public void setDelay(int v) { num("delay", v); }
    public int getMinimumDelay() { return min("delay"); }
    public int getMaximumDelay() { return max("delay"); }
    public boolean isLocked() { return flag("locked"); }
    public void setLocked(boolean v) { flag("locked", v); }
    public int getCharges() { return num("charges"); }
    public void setCharges(int v) { num("charges", v); }
    public int getMaximumCharges() { return max("charges"); }
    public boolean isBloom() { return flag("bloom"); }
    public void setBloom(boolean v) { flag("bloom", v); }
    public org.bukkit.block.data.type.SculkSensor.Phase getSculkSensorPhase() {
        return constant("sculk_sensor_phase", org.bukkit.block.data.type.SculkSensor.Phase.class);
    }
    public void setSculkSensorPhase(org.bukkit.block.data.type.SculkSensor.Phase p) {
        constant("sculk_sensor_phase", p);
    }
    public boolean isCanSummon() { return flag("can_summon"); }
    public void setCanSummon(boolean v) { flag("can_summon", v); }
    public boolean isShrieking() { return flag("shrieking"); }
    public void setShrieking(boolean v) { flag("shrieking", v); }
    public int getPickles() { return num("pickles"); }
    public void setPickles(int v) { num("pickles", v); }
    public int getMinimumPickles() { return min("pickles"); }
    public int getMaximumPickles() { return max("pickles"); }
    public int getLayers() { return num("layers"); }
    public void setLayers(int v) { num("layers", v); }
    public int getMinimumLayers() { return min("layers"); }
    public int getMaximumLayers() { return max("layers"); }
    public BlockFace getVerticalDirection() { return constant("vertical_direction", BlockFace.class); }
    public void setVerticalDirection(BlockFace face) {
        if (face == null || face.getModY() == 0) {
            throw new IllegalArgumentException("Invalid face, only vertical face are allowed for this property!");
        }
        value("vertical_direction", side(face));
    }
    public Set<BlockFace> getVerticalDirections() { return constants("vertical_direction", BlockFace.class); }
    public org.bukkit.block.data.type.Speleothem.Thickness getThickness() {
        return constant("thickness", org.bukkit.block.data.type.Speleothem.Thickness.class);
    }
    public void setThickness(org.bukkit.block.data.type.Speleothem.Thickness t) { constant("thickness", t); }
    public boolean isUnstable() { return flag("unstable"); }
    public void setUnstable(boolean v) { flag("unstable", v); }
    public boolean isOminous() { return flag("ominous"); }
    public void setOminous(boolean v) { flag("ominous", v); }
    public boolean isDisarmed() { return flag("disarmed"); }
    public void setDisarmed(boolean v) { flag("disarmed", v); }
    public int getEggs() { return num("eggs"); }
    public void setEggs(int v) { num("eggs", v); }
    public int getMinimumEggs() { return min("eggs"); }
    public int getMaximumEggs() { return max("eggs"); }

    // ----- ванильные данные состояния

    private BlockDataTable.Row row() {
        BlockDataTable.Row row = def.rows == null ? null : def.row(def.index(vals));
        if (row == null) {
            throw new UnsupportedOperationException("chunkwake: no vanilla data for " + def.name);
        }
        return row;
    }

    public org.bukkit.SoundGroup getSoundGroup() {
        row();
        return Stub.of(org.bukkit.SoundGroup.class, new Sounds(def));
    }

    /** {@code CraftSoundGroup}: звуки берутся из реестра при обращении. */
    public record Sounds(BlockDataTable.Def def) {
        public float getVolume() { return def.soundVolume; }
        public float getPitch() { return def.soundPitch; }
        public org.bukkit.Sound getBreakSound() { return sound(0); }
        public org.bukkit.Sound getStepSound() { return sound(1); }
        public org.bukkit.Sound getPlaceSound() { return sound(2); }
        public org.bukkit.Sound getHitSound() { return sound(3); }
        public org.bukkit.Sound getFallSound() { return sound(4); }

        private org.bukkit.Sound sound(int i) {
            return org.bukkit.Registry.SOUNDS.get(org.bukkit.NamespacedKey.fromString(def.sounds[i]));
        }
    }

    public int getLightEmission() { return row().emission; }
    public boolean isOccluding() { return row().occludes(); }
    public boolean requiresCorrectToolForDrops() { return row().requiresTool(); }
    public boolean isRandomlyTicked() { return row().randomlyTicked(); }
    public boolean isReplaceable() { return row().replaceable(); }
    float hardness() { return row().hardness; }

    @SuppressWarnings("deprecation")
    public org.bukkit.block.PistonMoveReaction getPistonMoveReaction() {
        // Порядок `PushReaction`: NORMAL, DESTROY, BLOCK, IGNORE, PUSH_ONLY.
        return org.bukkit.block.PistonMoveReaction.getById(row().push);
    }

    public Color getMapColor() { return Color.fromRGB(row().color & 0xFFFFFF); }

    public Material getPlacementMaterial() {
        row();
        Material m = Material.matchMaterial(def.item);
        return m == null ? Material.AIR : m;
    }

    public boolean isFaceSturdy(BlockFace face, BlockSupport support) {
        if (face == null || support == null) {
            throw new IllegalArgumentException(face == null ? "face must not be null" : "support must not be null");
        }
        for (int i = 0; i < DIRECTIONS.length; i++) {
            if (DIRECTIONS[i] == face) {
                return (row().sturdy[support.ordinal()] & 1 << i) != 0;
            }
        }
        throw new IllegalArgumentException("face must be a cartesian direction: " + face);
    }

    boolean suffocating() { return BlockInfo.of(getAsString()).is(BlockInfo.SUFFOCATING); }

    /** Коробки коллизии в координатах блока (без позиционного сдвига бамбука и капельника). */
    List<org.bukkit.util.BoundingBox> boxes() {
        float[] b = row().boxes;
        List<org.bukkit.util.BoundingBox> out = new ArrayList<>(b.length / 6);
        for (int i = 0; i < b.length; i += 6) {
            out.add(new org.bukkit.util.BoundingBox(b[i], b[i + 1], b[i + 2], b[i + 3], b[i + 4], b[i + 5]));
        }
        return out;
    }

    /** {@code BlockState.canSurvive}: держится ли блок на этом месте. */
    public boolean isSupported(org.bukkit.block.Block block) {
        com.google.common.base.Preconditions.checkArgument(block != null, "Block cannot be null");
        return "1".equals(WorldImpl.request(block.getWorld(), "blk canplace " + block.getX() + " " + block.getY()
                + " " + block.getZ() + " " + getAsString()).trim());
    }

    public boolean isSupported(Location location) {
        com.google.common.base.Preconditions.checkArgument(location != null && location.getWorld() != null,
                "Location and its world cannot be null");
        return isSupported(location.getBlock());
    }

    public org.bukkit.util.VoxelShape getCollisionShape(Location location) {
        if (location == null || location.getWorld() == null) {
            throw new IllegalArgumentException("location and its world must not be null");
        }
        return VoxelShapeImpl.of(boxes());
    }

    public void rotate(StructureRotation rotation) {
        if (rotation != StructureRotation.NONE) {
            transform(rotation.ordinal() - 1);
        }
    }

    public void mirror(Mirror mirror) {
        if (mirror != Mirror.NONE) {
            transform(2 + mirror.ordinal());
        }
    }

    private void transform(int op) {
        short[] shift = def.transforms == null ? null : def.transforms[op];
        if (shift == null) {
            return;
        }
        int index = def.index(vals);
        if (shift[index] != 0) {
            vals = def.state(index + shift[index]);
            parsed = null;
            nms = null;
        }
    }

    public void copyTo(BlockData target) {
        BlockDataImpl o = other(target);
        for (int i = 0; i < def.props.length; i++) {
            int there = o.def.prop(def.props[i]);
            if (there >= 0 && o.def.allows(there, vals[i])) {
                o.vals[there] = vals[i];
                o.parsed = null;
                o.nms = null;
            }
        }
    }

    public org.bukkit.block.BlockState createBlockState() {
        return BlockSnapshots.unplaced(copy());
    }

    // ----- инструменты

    private static String itemKey(ItemStack tool) {
        if (tool == null) {
            throw new IllegalArgumentException("tool must not be null");
        }
        return tool.getType().getKey().toString();
    }

    public boolean isPreferredTool(ItemStack item) {
        String key = itemKey(item);
        if (!row().requiresTool()) {
            return true;
        }
        BlockDataTable.Tool tool = BlockDataTable.tool(key);
        if (tool != null) {
            for (BlockDataTable.Rule rule : tool.rules()) {
                if (rule.correct() != 2 && BlockDataTable.matches(rule.blocks(), def.name)) {
                    return rule.correct() == 1;
                }
            }
        }
        return false;
    }

    public float getDestroySpeed(ItemStack item, boolean considerEnchants) {
        BlockDataTable.Tool tool = BlockDataTable.tool(itemKey(item));
        float speed = 1.0F;
        if (tool != null) {
            speed = tool.speed();
            for (BlockDataTable.Rule rule : tool.rules()) {
                if (rule.speed() >= 0 && BlockDataTable.matches(rule.blocks(), def.name)) {
                    speed = rule.speed();
                    break;
                }
            }
        }
        if (speed > 1.0F && considerEnchants) {
            int level = item.getEnchantmentLevel(org.bukkit.enchantments.Enchantment.EFFICIENCY);
            if (level > 0) {
                speed += level * level + 1;
            }
        }
        return speed;
    }
}
