package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.Display;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Interaction;
import org.bukkit.entity.ItemDisplay;
import org.bukkit.entity.TextDisplay;
import org.bukkit.inventory.ItemStack;
import org.bukkit.util.Transformation;
import org.joml.Matrix4f;
import org.joml.Quaternionf;
import org.joml.Vector3f;

/**
 * Немобовая сущность (стрела, трезубец, ТНТ, сфера опыта, облако зелья, глаз
 * Края, лодка/плот, вагонетка) поверх запросов {@code entity …} к миру.
 *
 * <p>Плагины видят только те виды, которые Rust уже симулирует. Состояние не
 * кэшируется: геттеры спрашивают Rust, кроме удалённых сущностей — у них
 * остаётся только признак {@link #removed}.
 *
 * <p>UUID выводится сервером из ID сущности детерминированно. У лодок и
 * вагонеток он не совпадает с UUID, который ушёл клиентам при спавне.
 */
final class NonMobImpl {
    /** Виды, у которых есть серверный хелпер `summon_*` в Rust. */
    private static final EntityType[] DIRECT = {
        EntityType.ARROW,
        EntityType.SPECTRAL_ARROW,
        EntityType.SNOWBALL,
        EntityType.EGG,
        EntityType.ENDER_PEARL,
        EntityType.SPLASH_POTION,
        EntityType.LINGERING_POTION,
        EntityType.EXPERIENCE_BOTTLE,
        EntityType.ARMOR_STAND,
        EntityType.ITEM,
        EntityType.FALLING_BLOCK,
        EntityType.END_CRYSTAL,
        EntityType.LIGHTNING_BOLT,
        EntityType.ITEM_FRAME,
        EntityType.GLOW_ITEM_FRAME,
        EntityType.PAINTING,
        EntityType.VILLAGER,
        EntityType.ITEM_DISPLAY,
        EntityType.BLOCK_DISPLAY,
        EntityType.TEXT_DISPLAY,
        EntityType.INTERACTION,
        EntityType.TRIDENT,
        EntityType.TNT,
        EntityType.EXPERIENCE_ORB,
        EntityType.AREA_EFFECT_CLOUD,
        EntityType.EYE_OF_ENDER,
        EntityType.MINECART,
        EntityType.CHEST_MINECART,
        EntityType.HOPPER_MINECART,
        EntityType.FURNACE_MINECART,
        EntityType.TNT_MINECART,
        EntityType.COMMAND_BLOCK_MINECART,
        EntityType.SPAWNER_MINECART,
    };

    /** Все ключи {@code EntityType} — для разбора строк {@code entity list}. */
    private static final java.util.Map<String, EntityType> BY_KEY = byKey();

    final WorldImpl world;
    final int id;
    final String kind;
    final UUID uuid;
    final EntityType type;
    final Entity api;
    /** Последний снимок {@code entity get}: вид uuid x y z yaw pitch. */
    private volatile String[] last;
    /** Сущность была в последнем ответе Rust (снимок может остаться и после удаления). */
    private volatile boolean present = true;
    private volatile boolean removed;

    private static final java.util.concurrent.ConcurrentHashMap<UUID, PdcImpl> PDCS =
            new java.util.concurrent.ConcurrentHashMap<>();
    private static final java.util.Set<String> PDC_LOADED =
            java.util.concurrent.ConcurrentHashMap.newKeySet();

    private static void loadPdc(WorldImpl world) {
        String uid = world.getUID().toString();
        if (!PDC_LOADED.add(uid)) {
            return;
        }
        java.nio.file.Path file = world.getWorldPath().resolve("chunkwake_entity_pdc.json");
        if (!java.nio.file.Files.isRegularFile(file)) {
            return;
        }
        try {
            var parsed = com.google.gson.JsonParser.parseString(
                    java.nio.file.Files.readString(file, java.nio.charset.StandardCharsets.UTF_8));
            if (!parsed.isJsonObject()) {
                return;
            }
            for (var entry : parsed.getAsJsonObject().entrySet()) {
                UUID id;
                try {
                    id = UUID.fromString(entry.getKey());
                } catch (IllegalArgumentException invalid) {
                    continue;
                }
                var tags = PdcImpl.Nbt.decode(entry.getValue().getAsJsonObject());
                PDCS.put(id, new PdcImpl(tags, ignored -> savePdc(world)));
            }
        } catch (Exception ignored) {
            // битый файл — начинаем с пустых PDC
        }
    }

    private static void savePdc(WorldImpl world) {
        com.google.gson.JsonObject root = new com.google.gson.JsonObject();
        for (var entry : PDCS.entrySet()) {
            root.add(entry.getKey().toString(), PdcImpl.Nbt.encode(entry.getValue().tags));
        }
        java.nio.file.Path file = world.getWorldPath().resolve("chunkwake_entity_pdc.json");
        try {
            java.nio.file.Files.createDirectories(file.getParent());
            java.nio.file.Files.writeString(file, root.toString(),
                    java.nio.charset.StandardCharsets.UTF_8);
        } catch (Exception ignored) {
            // ошибка записи не ломает вызов плагина
        }
    }

    private NonMobImpl(WorldImpl world, int id, String kind, UUID uuid, EntityType type) {
        this(world, id, kind, uuid, type, apiClass(type, kind));
    }

    /** Java-интерфейс обёртки; у зельевой стрелы нет своего `EntityType`. */
    private static Class<? extends Entity> apiClass(EntityType type, String kind) {
        if ("minecraft:tipped_arrow".equals(kind)) {
            return org.bukkit.entity.TippedArrow.class;
        }
        return type.getEntityClass();
    }

    private NonMobImpl(WorldImpl world, int id, String kind, UUID uuid, EntityType type,
            Class<? extends Entity> cls) {
        this.world = world;
        this.id = id;
        this.kind = kind;
        this.uuid = uuid;
        this.type = type;
        if (cls == null) {
            throw new UnsupportedOperationException("chunkwake: spawn " + type);
        }
        this.api = (Entity) Stub.ofAll(
                new Class<?>[] {cls, org.bukkit.craftbukkit.entity.CraftEntity.class}, this);
    }

    /** {@link EntityType} поддерживается, если Rust умеет его создать. */
    static boolean supported(EntityType type) {
        if (type == null) {
            return false;
        }
        for (EntityType direct : DIRECT) {
            if (direct == type) {
                return true;
            }
        }
        String key = key(type);
        return key != null && (key.endsWith("_boat") || key.endsWith("_raft"));
    }

    /** Имя типа для {@code entity spawn}; {@code null} — вид не поддерживается. */
    static String kind(EntityType type) {
        return supported(type) ? key(type) : null;
    }

    /**
     * Вид по Bukkit-классу. Сначала точное совпадение (включая конкретные
     * интерфейсы вроде {@code OakBoat}), затем общие {@code Boat},
     * {@code ChestBoat} и {@code Minecart} — им соответствует ванильный вид
     * по умолчанию. Для слишком общих классов ({@code Entity}, {@code Vehicle})
     * вид не угадывается.
     */
    static EntityType type(Class<?> cls) {
        if (cls == null) {
            return null;
        }
        if (cls == org.bukkit.entity.Boat.class) {
            return EntityType.OAK_BOAT;
        }
        if (cls == org.bukkit.entity.ChestBoat.class) {
            return EntityType.OAK_CHEST_BOAT;
        }
        if (cls == org.bukkit.entity.Minecart.class) {
            return EntityType.MINECART;
        }
        for (EntityType type : EntityType.values()) {
            if (!supported(type)) {
                continue;
            }
            Class<? extends Entity> candidate = type.getEntityClass();
            if (candidate != null && candidate == cls) {
                return type;
            }
        }
        // Общий Vehicle/Entity не угадываем: для них нужен конкретный вид.
        return null;
    }

    /** Новый вид плагина ({@code World.spawnEntity}/{@code World.spawn}). */
    static Entity spawn(WorldImpl world, Location l, EntityType type) {
        String kind = kind(type);
        if (kind == null) {
            throw new UnsupportedOperationException("chunkwake: spawnEntity " + type);
        }
        String reply = world.request("entity spawn " + kind + " " + l.getX() + " " + l.getY()
                + " " + l.getZ() + " " + l.getYaw()).trim();
        if (reply.isEmpty()) {
            throw new IllegalStateException("chunkwake: spawn " + kind + " failed");
        }
        String[] f = reply.split(" ");
        if (f.length < 2) {
            throw new IllegalStateException("chunkwake: spawn " + kind + " reply: " + reply);
        }
        UUID uuid;
        try {
            uuid = UUID.fromString(f[1]);
        } catch (IllegalArgumentException e) {
            throw new IllegalStateException("chunkwake: spawn " + kind + " uuid: " + f[1], e);
        }
        return new NonMobImpl(world, Integer.parseInt(f[0]), kind, uuid, type).api;
    }

    /** Обёртка уже созданной Rust-сущности (например, стрелы из {@code World.spawnArrow}). */
    static Entity wrap(WorldImpl world, int id, String kind, UUID uuid, EntityType type) {
        return new NonMobImpl(world, id, kind, uuid, type).api;
    }

    /** То же с явным Java-интерфейсом (у `TippedArrow` нет своего `EntityType`). */
    static Entity wrap(WorldImpl world, int id, String kind, UUID uuid, EntityType type,
            Class<? extends Entity> cls) {
        return new NonMobImpl(world, id, kind, uuid, type, cls).api;
    }

    /** Все поддерживаемые немобовые сущности мира, страницами до 7 КБ. */
    static List<Entity> all(WorldImpl world) {
        List<Entity> out = new ArrayList<>();
        String after = String.valueOf(Integer.MIN_VALUE);
        while (true) {
            String page = world.request("entity list " + after);
            if (page.isEmpty()) {
                return out;
            }
            boolean advanced = false;
            for (String line : page.split("\n")) {
                String[] f = line.split(" ");
                if (f.length < 3) {
                    continue;
                }
                int id;
                try {
                    id = Integer.parseInt(f[0]);
                } catch (IllegalArgumentException ignored) {
                    continue;
                }
                after = f[0];
                advanced = true;
                UUID uuid;
                EntityType type;
                try {
                    uuid = UUID.fromString(f[2]);
                    type = byKind(f[1]);
                } catch (IllegalArgumentException ignored) {
                    continue;
                }
                if (type == null || !supported(type)) {
                    // Чужой вид не должен ломать перечисление мира.
                    continue;
                }
                out.add(new NonMobImpl(world, id, f[1], uuid, type).api);
            }
            if (!advanced) {
                return out;
            }
        }
    }

    private static String key(EntityType type) {
        try {
            return type.getKey().toString();
        } catch (RuntimeException e) {
            return null;
        }
    }

    private static java.util.Map<String, EntityType> byKey() {
        java.util.Map<String, EntityType> map = new java.util.HashMap<>();
        for (EntityType type : EntityType.values()) {
            String key = key(type);
            if (key != null) {
                map.putIfAbsent(key, type);
            }
        }
        return map;
    }

    private static EntityType byKind(String kind) {
        // `TippedArrow` — вариант `arrow` без отдельного `EntityType`.
        if ("minecraft:tipped_arrow".equals(kind)) {
            return EntityType.ARROW;
        }
        return BY_KEY.get(kind);
    }

    /** Свежий снимок; {@code null} — сущности уже нет. */
    private String[] refresh() {
        String r = world.request("entity get " + id).trim();
        if (r.isEmpty()) {
            present = false;
            return null;
        }
        last = r.split(" ");
        present = true;
        return last;
    }

    /** Снимок для позиции: после удаления остаётся последний известный. */
    private String[] state() {
        String[] s = refresh();
        return s != null ? s : last;
    }

    /**
     * `entity get`: `<id> <kind> <uuid> <x> <y> <z> <yaw> <pitch>`.
     * Битая строка не должна ронять вызов плагина — отдаём начало координат.
     */
    static Location location(World world, String[] s) {
        if (s == null || s.length < 8) {
            return new Location(world, 0, 0, 0);
        }
        try {
            return new Location(world, Double.parseDouble(s[3]), Double.parseDouble(s[4]),
                    Double.parseDouble(s[5]), (float) Double.parseDouble(s[6]),
                    (float) Double.parseDouble(s[7]));
        } catch (NumberFormatException e) {
            return new Location(world, 0, 0, 0);
        }
    }

    public int getEntityId() { return id; }

    public UUID getUniqueId() { return uuid; }

    public EntityType getType() { return type; }

    // --- Display / Interaction ------------------------------------------------

    private String display(String field) {
        return world.request("entity display " + id + " " + field).trim();
    }

    private void display(String field, String value) {
        world.request("entity display " + id + " " + field + " " + value);
    }

    private int displayInt(String field, int fallback) {
        String value = display(field);
        try {
            return value.isEmpty() ? fallback : Integer.parseInt(value);
        } catch (NumberFormatException e) {
            return fallback;
        }
    }

    private float displayFloat(String field, float fallback) {
        String value = display(field);
        try {
            return value.isEmpty() ? fallback : Float.parseFloat(value);
        } catch (NumberFormatException e) {
            return fallback;
        }
    }

    private static String floats(float... values) {
        StringBuilder out = new StringBuilder();
        for (float value : values) {
            if (!out.isEmpty()) {
                out.append(' ');
            }
            out.append(value);
        }
        return out.toString();
    }

    public Transformation getTransformation() {
        String[] f = display("transformation").trim().split(" ");
        Vector3f translation = new Vector3f();
        Vector3f scale = new Vector3f(1.0f, 1.0f, 1.0f);
        Quaternionf left = new Quaternionf();
        Quaternionf right = new Quaternionf();
        if (f.length >= 14) {
            try {
                translation.set(Float.parseFloat(f[0]), Float.parseFloat(f[1]),
                        Float.parseFloat(f[2]));
                scale.set(Float.parseFloat(f[3]), Float.parseFloat(f[4]),
                        Float.parseFloat(f[5]));
                left.set(Float.parseFloat(f[6]), Float.parseFloat(f[7]),
                        Float.parseFloat(f[8]), Float.parseFloat(f[9]));
                right.set(Float.parseFloat(f[10]), Float.parseFloat(f[11]),
                        Float.parseFloat(f[12]), Float.parseFloat(f[13]));
            } catch (NumberFormatException ignored) {
                // битый ответ — оставляем тождественное преобразование
            }
        }
        return new Transformation(translation, left, scale, right);
    }

    public void setTransformation(Transformation transformation) {
        if (transformation == null) {
            throw new IllegalArgumentException("Transformation cannot be null");
        }
        Vector3f translation = transformation.getTranslation();
        Vector3f scale = transformation.getScale();
        Quaternionf left = transformation.getLeftRotation();
        Quaternionf right = transformation.getRightRotation();
        display("transformation", floats(translation.x(), translation.y(), translation.z(),
                scale.x(), scale.y(), scale.z(), left.x(), left.y(), left.z(), left.w(),
                right.x(), right.y(), right.z(), right.w()));
    }

    public void setTransformationMatrix(Matrix4f matrix) {
        if (matrix == null) {
            throw new IllegalArgumentException("Matrix cannot be null");
        }
        Vector3f translation = matrix.getTranslation(new Vector3f());
        Vector3f scale = matrix.getScale(new Vector3f());
        Quaternionf rotation = matrix.getUnnormalizedRotation(new Quaternionf());
        setTransformation(new Transformation(translation, rotation, scale, new Quaternionf()));
    }

    public int getInterpolationDuration() { return displayInt("intduration", 0); }

    public void setInterpolationDuration(int duration) {
        display("intduration", Integer.toString(Math.max(0, duration)));
    }

    public int getTeleportDuration() { return displayInt("teleport", 0); }

    public void setTeleportDuration(int duration) {
        display("teleport", Integer.toString(Math.max(0, duration)));
    }

    public int getInterpolationDelay() { return displayInt("intdelay", 0); }

    public void setInterpolationDelay(int delay) {
        display("intdelay", Integer.toString(Math.max(0, delay)));
    }

    public float getViewRange() { return displayFloat("viewrange", 1.0f); }

    public void setViewRange(float range) { display("viewrange", Float.toString(range)); }

    public float getShadowRadius() { return displayFloat("shadowradius", 0.0f); }

    public void setShadowRadius(float radius) { display("shadowradius", Float.toString(radius)); }

    public float getShadowStrength() { return displayFloat("shadowstrength", 1.0f); }

    public void setShadowStrength(float strength) {
        display("shadowstrength", Float.toString(strength));
    }

    public float getDisplayWidth() { return displayFloat("dwidth", 0.0f); }

    public void setDisplayWidth(float width) { display("dwidth", Float.toString(width)); }

    public float getDisplayHeight() { return displayFloat("dheight", 0.0f); }

    public void setDisplayHeight(float height) { display("dheight", Float.toString(height)); }

    public Display.Billboard getBillboard() {
        Display.Billboard[] values = Display.Billboard.values();
        int index = displayInt("billboard", 0);
        return index >= 0 && index < values.length ? values[index] : Display.Billboard.FIXED;
    }

    public void setBillboard(Display.Billboard billboard) {
        if (billboard == null) {
            throw new IllegalArgumentException("Billboard cannot be null");
        }
        display("billboard", Integer.toString(billboard.ordinal()));
    }

    public org.bukkit.Color getGlowColorOverride() {
        int argb = displayInt("glow", -1);
        return argb == -1 ? null : org.bukkit.Color.fromARGB(argb);
    }

    public void setGlowColorOverride(org.bukkit.Color color) {
        display("glow", Integer.toString(color == null ? -1 : color.asARGB()));
    }

    public Display.Brightness getBrightness() {
        int packed = displayInt("brightness", -1);
        if (packed == -1) {
            return null;
        }
        return new Display.Brightness((packed >> 4) & 15, (packed >> 20) & 15);
    }

    public void setBrightness(Display.Brightness brightness) {
        if (brightness == null) {
            display("brightness", "-1");
            return;
        }
        int packed = (brightness.getBlockLight() & 15) << 4
                | (brightness.getSkyLight() & 15) << 20;
        display("brightness", Integer.toString(packed));
    }

    // ItemDisplay

    public ItemStack getItemStack() {
        String line = display("item");
        ItemStack stack = line.isEmpty() ? null : ItemBridge.parse(line);
        return stack == null ? new ItemStack(org.bukkit.Material.AIR) : stack;
    }

    public void setItemStack(ItemStack item) {
        if (item == null || item.getType() == org.bukkit.Material.AIR) {
            display("item", "-");
            return;
        }
        display("item", ItemBridge.line(item));
    }

    public ItemDisplay.ItemDisplayTransform getItemDisplayTransform() {
        ItemDisplay.ItemDisplayTransform[] values = ItemDisplay.ItemDisplayTransform.values();
        int index = displayInt("itemtransform", 0);
        return index >= 0 && index < values.length
                ? values[index]
                : ItemDisplay.ItemDisplayTransform.NONE;
    }

    public void setItemDisplayTransform(ItemDisplay.ItemDisplayTransform transform) {
        if (transform == null) {
            throw new IllegalArgumentException("ItemDisplayTransform cannot be null");
        }
        display("itemtransform", Integer.toString(transform.ordinal()));
    }

    // BlockDisplay

    public BlockData getBlock() {
        return BlockDataImpl.fromId(displayInt("block", 0));
    }

    public void setBlock(BlockData block) {
        if (block == null) {
            throw new IllegalArgumentException("BlockData cannot be null");
        }
        display("block", Integer.toString(BlockDataImpl.stateId(block)));
    }

    // TextDisplay

    private String textJson() {
        String json = display("text");
        return json.isEmpty() ? "{\"text\":\"\"}" : json;
    }

    private Component textComponent() {
        try {
            return net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson()
                    .deserialize(textJson());
        } catch (RuntimeException e) {
            return Component.empty();
        }
    }

    private void setTextComponent(Component component) {
        Component value = component == null ? Component.empty() : component;
        display("text", net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson()
                .serialize(value));
    }

    public String getText() {
        return net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection()
                .serialize(textComponent());
    }

    public void setText(String text) {
        setTextComponent(text == null
                ? Component.empty()
                : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer
                        .legacySection().deserialize(text));
    }

    public Component text() { return textComponent(); }

    public void text(Component component) { setTextComponent(component); }

    public int getLineWidth() { return displayInt("linewidth", 200); }

    public void setLineWidth(int width) { display("linewidth", Integer.toString(width)); }

    public org.bukkit.Color getBackgroundColor() {
        return org.bukkit.Color.fromARGB(displayInt("background", 0x4000_0000));
    }

    public void setBackgroundColor(org.bukkit.Color color) {
        display("background", Integer.toString(color == null ? 0x4000_0000 : color.asARGB()));
    }

    public byte getTextOpacity() { return (byte) displayInt("opacity", -1); }

    public void setTextOpacity(byte opacity) { display("opacity", Byte.toString(opacity)); }

    private int textFlags() { return displayInt("flags", 0); }

    private void setTextFlag(int bit, boolean on) {
        int flags = textFlags();
        flags = on ? flags | bit : flags & ~bit;
        display("flags", Integer.toString(flags));
    }

    public boolean isShadowed() { return (textFlags() & 1) != 0; }

    public void setShadowed(boolean shadowed) { setTextFlag(1, shadowed); }

    public boolean isSeeThrough() { return (textFlags() & 2) != 0; }

    public void setSeeThrough(boolean seeThrough) { setTextFlag(2, seeThrough); }

    public boolean isDefaultBackground() { return (textFlags() & 4) != 0; }

    public void setDefaultBackground(boolean defaultBackground) {
        setTextFlag(4, defaultBackground);
    }

    public TextDisplay.TextAlignment getAlignment() {
        int flags = textFlags();
        if ((flags & 8) != 0) {
            return TextDisplay.TextAlignment.LEFT;
        }
        return (flags & 16) != 0 ? TextDisplay.TextAlignment.RIGHT : TextDisplay.TextAlignment.CENTER;
    }

    public void setAlignment(TextDisplay.TextAlignment alignment) {
        if (alignment == null) {
            throw new IllegalArgumentException("TextAlignment cannot be null");
        }
        int flags = textFlags() & ~(8 | 16);
        if (alignment == TextDisplay.TextAlignment.LEFT) {
            flags |= 8;
        } else if (alignment == TextDisplay.TextAlignment.RIGHT) {
            flags |= 16;
        }
        display("flags", Integer.toString(flags));
    }

    // Interaction

    public float getInteractionWidth() { return displayFloat("iwidth", 1.0f); }

    public void setInteractionWidth(float width) { display("iwidth", Float.toString(width)); }

    public float getInteractionHeight() { return displayFloat("iheight", 1.0f); }

    public void setInteractionHeight(float height) { display("iheight", Float.toString(height)); }

    public boolean isResponsive() { return displayInt("responsive", 1) != 0; }

    public void setResponsive(boolean responsive) {
        display("responsive", responsive ? "1" : "0");
    }

    public Interaction.PreviousInteraction getLastAttack() { return null; }

    public Interaction.PreviousInteraction getLastInteraction() { return null; }

    public World getWorld() { return world.api; }

    public org.bukkit.Server getServer() { return Bridge.server.api; }

    public Location getLocation() {
        return location(getWorld(), state());
    }

    public org.bukkit.util.Vector getVelocity() {
        String reply = world.request("entity velocity " + id).trim();
        String[] f = reply.split(" ");
        if (f.length < 3) {
            return new org.bukkit.util.Vector();
        }
        try {
            return new org.bukkit.util.Vector(Double.parseDouble(f[0]),
                    Double.parseDouble(f[1]), Double.parseDouble(f[2]));
        } catch (NumberFormatException e) {
            return new org.bukkit.util.Vector();
        }
    }

    public void setVelocity(org.bukkit.util.Vector v) {
        if (v == null) {
            throw new IllegalArgumentException("Velocity cannot be null");
        }
        world.request("entity setvelocity " + id + " "
                + v.getX() + " " + v.getY() + " " + v.getZ());
    }

    private String[] shooter() {
        return world.request("entity shooter " + id).trim().split(" ");
    }

    public org.bukkit.projectiles.ProjectileSource getShooter() {
        String[] f = shooter();
        if (f.length < 1 || f[0].isEmpty()) {
            return null;
        }
        try {
            if (f[0].equals("e") && f.length >= 2) {
                Entity owner = Bridge.server.getEntity(UUID.fromString(f[1]));
                return owner instanceof org.bukkit.projectiles.ProjectileSource source
                        ? source : null;
            }
            if (f[0].equals("b") && f.length >= 4) {
                return blockSource(Integer.parseInt(f[1]), Integer.parseInt(f[2]),
                        Integer.parseInt(f[3]));
            }
        } catch (IllegalArgumentException e) {
            return null;
        }
        return null;
    }

    private org.bukkit.projectiles.BlockProjectileSource blockSource(int x, int y, int z) {
        Object impl = new Object() {
            public org.bukkit.block.Block getBlock() {
                return world.getBlockAt(x, y, z);
            }

            @Override
            public String toString() {
                return "BlockProjectileSource{" + x + "," + y + "," + z + "}";
            }
        };
        return (org.bukkit.projectiles.BlockProjectileSource) Stub.of(
                org.bukkit.projectiles.BlockProjectileSource.class, impl);
    }

    public java.util.UUID getOwnerUniqueId() {
        String[] f = shooter();
        if (f.length < 2 || !f[0].equals("e")) {
            return null;
        }
        try {
            return UUID.fromString(f[1]);
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    public void setShooter(org.bukkit.projectiles.ProjectileSource source) {
        if (source == null) {
            world.request("entity setshooter " + id + " -");
            return;
        }
        if (source instanceof org.bukkit.projectiles.BlockProjectileSource block) {
            org.bukkit.block.Block at = block.getBlock();
            world.request("entity setshooterblock " + id + " "
                    + at.getX() + " " + at.getY() + " " + at.getZ());
            return;
        }
        if (source instanceof org.bukkit.entity.Entity entity) {
            world.request("entity setshooter " + id + " " + entity.getUniqueId());
            return;
        }
        throw new IllegalArgumentException("chunkwake: unsupported shooter " + source);
    }

    public boolean hasLeftShooter() {
        String[] f = shooter();
        return f.length >= 3 && f[0].equals("e") && f[2].equals("1")
                || f.length >= 1 && f[0].equals("b");
    }

    public void setHasLeftShooter(boolean left) {
        world.request("entity setleftshooter " + id + " " + (left ? "1" : "0"));
    }

    public boolean doesBounce() { return false; }
    public void setBounce(boolean bounce) {}
    public boolean hasBeenShot() {
        return "1".equals(world.request("entity shot " + id).trim());
    }
    public void setHasBeenShot(boolean shot) {
        world.request("entity setshot " + id + " " + (shot ? "1" : "0"));
    }
    public boolean canHitEntity(Entity entity) { return true; }
    public void hitEntity(Entity entity) {}
    public void hitEntity(Entity entity, org.bukkit.util.Vector velocity) {}

    public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() {
        loadPdc(this.world);
        return PDCS.computeIfAbsent(this.uuid,
                ignored -> new PdcImpl(new java.util.LinkedHashMap<>(), tags -> savePdc(this.world))).api;
    }

    private String[] xpFields() {
        return world.request("entity xp " + id).trim().split(" ");
    }

    public int getExperience() {
        String[] f = xpFields();
        try {
            return f.length > 0 ? Integer.parseInt(f[0]) : 0;
        } catch (NumberFormatException e) {
            return 0;
        }
    }

    public void setExperience(int experience) {
        world.request("entity setxp " + id + " " + Math.max(0, experience) + " "
                + Math.max(1, getCount()));
    }

    public int getCount() {
        String[] f = xpFields();
        try {
            return f.length > 1 ? Integer.parseInt(f[1]) : 1;
        } catch (NumberFormatException e) {
            return 1;
        }
    }

    public void setCount(int count) {
        world.request("entity setxp " + id + " " + getExperience() + " "
                + Math.max(1, count));
    }

    private java.util.UUID xpId(int index) {
        String[] f = xpFields();
        if (f.length <= index || f[index].isBlank() || f[index].equals("-")) {
            return null;
        }
        try {
            return java.util.UUID.fromString(f[index]);
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    public java.util.UUID getTriggerEntityId() { return xpId(3); }
    public java.util.UUID getSourceEntityId() { return xpId(4); }
    public org.bukkit.entity.ExperienceOrb.SpawnReason getSpawnReason() {
        String[] f = xpFields();
        try {
            int index = f.length > 2 ? Integer.parseInt(f[2]) : -1;
            var values = org.bukkit.entity.ExperienceOrb.SpawnReason.values();
            return index >= 0 && index < values.length
                    ? values[index]
                    : org.bukkit.entity.ExperienceOrb.SpawnReason.UNKNOWN;
        } catch (NumberFormatException e) {
            return org.bukkit.entity.ExperienceOrb.SpawnReason.UNKNOWN;
        }
    }

    public Location getLocation(Location into) {
        Location l = getLocation();
        if (into != null) {
            into.setWorld(l.getWorld());
            into.setX(l.getX());
            into.setY(l.getY());
            into.setZ(l.getZ());
            into.setYaw(l.getYaw());
            into.setPitch(l.getPitch());
        }
        return into;
    }

    public boolean isDead() {
        if (removed) {
            return true;
        }
        refresh();
        return !present;
    }

    public boolean isValid() { return !isDead(); }

    public void remove() {
        if (removed) {
            return;
        }
        removed = true;
        world.request("entity remove " + id);
    }

    public String getName() { return type.getName(); }

    /** NMS-представление сущности для CraftBukkit-прокси, как у мобов. */
    private net.minecraft.world.entity.Entity handle;

    public net.minecraft.world.entity.Entity getHandle() {
        if (this.handle == null) {
            net.minecraft.resources.Identifier id =
                    net.minecraft.resources.Identifier.parse(this.kind);
            Object registered = net.minecraft.core.registries.BuiltInRegistries.ENTITY_TYPE.getValue(id);
            net.minecraft.world.entity.EntityType<?> nms;
            if (registered instanceof net.minecraft.world.entity.EntityType<?> existing) {
                nms = existing;
            } else {
                nms = new net.minecraft.world.entity.EntityType<>(id.toString());
                net.minecraft.core.registries.BuiltInRegistries.ENTITY_TYPE.register(id, nms);
            }
            this.handle = new net.minecraft.world.entity.Entity(nms, null, getUniqueId());
        }
        return this.handle;
    }

    public void setHandle(Object value) {
        this.handle = value instanceof net.minecraft.world.entity.Entity entity ? entity : null;
    }

    @Override
    public boolean equals(Object o) {
        return (o instanceof NonMobImpl e ? e : Stub.impl(o)) instanceof NonMobImpl e && e.id == id;
    }

    @Override
    public int hashCode() { return id; }

    @Override
    public String toString() {
        return "Craft" + type.name().toLowerCase(Locale.ROOT) + "{id=" + id + "}";
    }
}
