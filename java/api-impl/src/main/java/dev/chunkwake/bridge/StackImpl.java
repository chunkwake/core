package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.ItemMeta;

/**
 * {@link ItemStack} с компонентами, которые понимает Rust-сервер: износ, чары, имя и
 * описание (плюс непонятые сервером компоненты как есть). В Paper это CraftItemStack;
 * здесь — тот же «делегат», что возвращают {@code ItemStack.of} и {@code ItemType.createItemStack}.
 */
@org.bukkit.configuration.serialization.DelegateDeserialization(ItemStack.class)
final class StackImpl extends org.bukkit.craftbukkit.inventory.CraftItemStack {
    private Material type;
    private int amount;
    private Data data;

    StackImpl(Material type, int amount) {
        this(type, amount, new Data());
    }

    StackImpl(Material type, int amount, Data data) {
        this.type = type == null ? Material.AIR : type;
        this.amount = amount;
        this.data = data == null ? new Data() : data;
        this.refreshHandle();
    }

    /** Пересобрать NMS-образ стопки (handle) из текущих компонентов. */
    void refreshHandle() {
        String id = this.type == null || this.type == Material.AIR
                ? "minecraft:air" : this.type.getKey().toString();
        net.minecraft.world.item.ItemStack nms =
                new net.minecraft.world.item.ItemStack(id, this.amount);
        String json = this.data == null ? null : this.data.json();
        if (json != null && !"minecraft:air".equals(id)) {
            nms.meta = id + " " + this.amount + " " + json;
        }
        if (this.data != null && !this.data.customOut().isEmpty()) {
            nms.set(net.minecraft.core.component.DataComponents.CUSTOM_DATA,
                    net.minecraft.world.item.component.CustomData.of(
                            ItemNbtCodec.mapToCompound(this.data.customOut())));
        }
        this.handle = nms;
        if (this.onChange != null) {
            this.onChange.accept(this);
        }
    }

    /** Кому сообщать о правках: слоту, откуда стопка ({@link SlotMirrors}). У копий его нет. */
    private transient java.util.function.Consumer<StackImpl> onChange;

    void onChange(java.util.function.Consumer<StackImpl> listener) {
        this.onChange = listener;
    }

    /** Подтянуть custom_data, изменённый плагином напрямую в NMS-handle. */
    void syncCustomFromHandle() {
        if (this.handle == null) {
            return;
        }
        net.minecraft.world.item.component.CustomData custom =
                this.handle.get(net.minecraft.core.component.DataComponents.CUSTOM_DATA);
        if (custom == null || custom.isEmpty()) {
            if (!this.data.customOut().isEmpty()) {
                this.data.custom = new LinkedHashMap<>();
            }
        } else {
            this.data.custom = ItemNbtCodec.compoundToMap(custom.copyTag());
        }
    }

    /** Стопка по имени предмета Rust-сервера ({@code minecraft:stone}); неизвестное — пусто. */
    static ItemStack of(String name, int count) {
        Material m = Material.matchMaterial(name);
        return new StackImpl(m == null ? Material.AIR : m, m == null ? 0 : count);
    }

    /** Строка Rust-сервера {@code item count [json]}; {@code -} или неизвестное — пусто. */
    static ItemStack parse(String line) {
        String[] f = line.trim().split(" ", 3);
        if (f.length < 2) {
            return new StackImpl(Material.AIR, 0);
        }
        Material m = Material.matchMaterial(f[0]);
        if (m == null) {
            return new StackImpl(Material.AIR, 0);
        }
        return new StackImpl(m, Integer.parseInt(f[1]), f.length == 3 ? Data.parse(f[2]) : new Data());
    }

    /** Имя для Rust: {@code minecraft:stone}; пустая стопка — {@code null}. */
    static String name(ItemStack s) {
        if (s == null || s.getType() == Material.AIR || s.getAmount() <= 0) {
            return null;
        }
        return s.getType().getKey().toString();
    }

    /** Строка для Rust (см. {@link #parse}); пустая стопка — {@code null}. */
    static String line(ItemStack s) {
        String name = name(s);
        if (name == null) {
            return null;
        }
        // `new ItemStack(...)` в Paper — обёртка над нашим делегатом: компоненты берём из меты.
        String json = data(s).json();
        return name + " " + s.getAmount() + (json == null ? "" : " " + json);
    }

    /** Формат Paper: {@code id,count,components{ключ: SNBT},DataVersion,schema_version}. */
    @Override
    public java.util.Map<String, Object> serialize() {
        java.util.Map<String, Object> out = new LinkedHashMap<>();
        if (isEmpty()) {
            out.put("id", "minecraft:air");
        } else {
            out.put("id", type.getKey().toString());
            out.put("count", amount);
            java.util.Map<String, Object> components = new LinkedHashMap<>();
            syncCustomFromHandle();
            ItemWire.entries(ItemWire.write(data)).forEach((k, v) -> components.put(k, ItemWire.snbt(v)));
            if (!components.isEmpty()) {
                out.put("components", components);
            }
        }
        out.put("DataVersion", ChunkwakeServer.Unsafe.DATA_VERSION);
        out.put("schema_version", 1);
        return out;
    }

    /** Обратно к {@link #serialize}. */
    static ItemStack deserializeStack(java.util.Map<String, Object> map) {
        Material type = Material.matchMaterial(String.valueOf(map.get("id")));
        if (type == null || type == Material.AIR) {
            return new StackImpl(Material.AIR, 0);
        }
        Data data = new Data();
        Object components = map.get("components");
        java.util.Map<?, ?> values = components instanceof org.bukkit.configuration.ConfigurationSection s
                ? s.getValues(false) : components instanceof java.util.Map<?, ?> m ? m : java.util.Map.of();
        net.minecraft.nbt.CompoundTag tag = new net.minecraft.nbt.CompoundTag();
        values.forEach((k, v) -> tag.put(k.toString(), ItemWire.value(v.toString())));
        ItemWire.read(tag, data);
        int count = map.get("count") instanceof Number n ? n.intValue() : 1;
        return new StackImpl(type, count, data);
    }

    /** `ItemStack.serializeAsBytes`: gzip-NBT `ItemStack.CODEC` из Rust. */
    @Override
    public byte @org.jetbrains.annotations.NotNull [] serializeAsBytes() {
        String line = line(this);
        if (line == null) {
            throw new IllegalStateException("Empty item cannot be serialized");
        }
        String hex = Registries.world("itemnbt " + line);
        if (hex.isEmpty()) {
            throw new IllegalStateException("cannot serialize " + getType());
        }
        byte[] raw = NbtOrder.reorderRoot(Hex.decode(hex));
        try (var out = new java.io.ByteArrayOutputStream();
                var gz = new java.util.zip.GZIPOutputStream(out)) {
            gz.write(raw);
            gz.finish();
            return out.toByteArray();
        } catch (java.io.IOException error) {
            throw new IllegalStateException("cannot serialize " + getType(), error);
        }
    }

    // Paper data components: см. ItemData.
    void replaceData(Data next) {
        this.data = next;
        this.refreshHandle();
    }

    @Override public java.util.Set<io.papermc.paper.datacomponent.DataComponentType> getDataTypes() {
        return ItemData.types(this);
    }

    @Override public <T> T getData(
            io.papermc.paper.datacomponent.DataComponentType.Valued<T> component) {
        return ItemData.get(this, component);
    }

    @Override public <T> T getDataOrDefault(
            io.papermc.paper.datacomponent.DataComponentType.Valued<? extends T> component,
            T fallback) {
        T value = ItemData.get(this, component);
        return value == null ? fallback : value;
    }

    @Override public <T> void setData(
            io.papermc.paper.datacomponent.DataComponentType.Valued<T> component,
            io.papermc.paper.datacomponent.DataComponentBuilder<T> builder) {
        ItemData.set(this, component, builder.build());
    }

    @Override public <T> void setData(
            io.papermc.paper.datacomponent.DataComponentType.Valued<T> component, T value) {
        ItemData.set(this, component, value);
    }

    @Override public void setData(io.papermc.paper.datacomponent.DataComponentType.NonValued component) {
        ItemData.setMarker(this, component);
    }

    @Override public void unsetData(io.papermc.paper.datacomponent.DataComponentType component) {
        ItemData.unset(this, component);
    }

    @Override public void resetData(io.papermc.paper.datacomponent.DataComponentType component) {
        ItemData.reset(this, component);
    }

    /**
     * Paper {@code ItemStack.withType}: базовая реализация делегирует в
     * {@code craftDelegate}, которого у нашего стека нет. Возвращаем копию
     * с тем же содержимым и новым типом.
     */
    @Override
    public ItemStack withType(Material type) {
        StackImpl copy = new StackImpl(type, this.amount);
        copy.data = this.data.copy();
        return copy;
    }

    @Override public boolean hasData(io.papermc.paper.datacomponent.DataComponentType component) {
        return ItemData.has(this, component);
    }

    @Override public void copyDataFrom(ItemStack other,
            java.util.function.Predicate<io.papermc.paper.datacomponent.DataComponentType> filter) {
        ItemData.copyFrom(this, other, filter);
    }

    @Override public boolean isDataOverridden(io.papermc.paper.datacomponent.DataComponentType component) {
        return ItemData.overridden(this, component);
    }

    @Override public boolean matchesWithoutData(ItemStack other,
            java.util.Set<io.papermc.paper.datacomponent.DataComponentType> types, boolean ignoreCount) {
        return ItemData.matchesWithout(this, other, types, ignoreCount);
    }

    @Override public net.kyori.adventure.text.Component effectiveName() {
        syncCustomFromHandle();
        return ItemData.styledName(this);
    }

    @Override public String translationKey() {
        return ItemData.descriptionId(this.type);
    }

    @Override public boolean isRepairableBy(ItemStack other) {
        return ItemData.repairableBy(this, other);
    }

    @Override public int getMaxItemUseDuration(org.bukkit.entity.LivingEntity entity) {
        return ItemData.useDuration(this);
    }

    @Override public java.util.List<net.kyori.adventure.text.Component> computeTooltipLines(
            io.papermc.paper.inventory.tooltip.TooltipContext context, org.bukkit.entity.Player player) {
        return java.util.List.of();
    }

    @Override public boolean editPersistentDataContainer(
            java.util.function.Consumer<org.bukkit.persistence.PersistentDataContainer> consumer) {
        if (isEmpty()) {
            return false;
        }
        syncCustomFromHandle();
        @SuppressWarnings("unchecked")
        Map<String, Object> tags = (Map<String, Object>) PdcImpl.copy(pdcTags());
        consumer.accept(new PdcImpl(tags).api);
        Map<String, Object> custom = new LinkedHashMap<>(this.data.custom);
        if (tags.isEmpty()) {
            custom.remove(PDC);
        } else {
            custom.put(PDC, tags);
        }
        this.data.custom = custom;
        this.refreshHandle();
        return true;
    }

    @SuppressWarnings("unchecked")
    private Map<String, Object> pdcTags() {
        return this.data.custom.get(PDC) instanceof Map<?, ?> m ? (Map<String, Object>) m : new LinkedHashMap<>();
    }

    /** Только чтение: править — {@link #editPersistentDataContainer} или через мету. */
    @Override public io.papermc.paper.persistence.PersistentDataContainerView getPersistentDataContainer() {
        syncCustomFromHandle();
        return new PdcImpl(java.util.Collections.unmodifiableMap(pdcTags()));
    }

    @Override public Material getType() { return type; }
    @Override public void setType(Material type) { this.type = Objects.requireNonNull(type, "type"); this.refreshHandle(); }
    @Override public int getAmount() { return amount; }
    @Override public void setAmount(int amount) { this.amount = amount; this.refreshHandle(); }
    @Override public int getMaxStackSize() {
        return data.extra.has("max_stack_size") ? data.extra.get("max_stack_size").getAsInt() : Registries.maxStack(type);
    }
    @Override public boolean isEmpty() { return type == Material.AIR || amount <= 0; }
    @Override public boolean hasItemMeta() { syncCustomFromHandle(); return !isEmpty() && !data.isEmpty(); }
    @Override public ItemMeta getItemMeta() { syncCustomFromHandle(); return isEmpty() ? null : ItemKinds.create(type, data.copy()); }
    @Override public short getDurability() { return (short) data.damage; }
    @Override public void setDurability(short d) { data.damage = Math.max(0, d); this.refreshHandle(); }

    @Override
    public boolean setItemMeta(ItemMeta meta) {
        if (meta == null) {
            data = new Data();
            this.refreshHandle();
            return true;
        }
        if (meta instanceof ItemMetaImpl m) {
            m.flush();
            data = m.data.copy();
            this.refreshHandle();
            return true;
        }
        return false;
    }

    @Override public Map<Enchantment, Integer> getEnchantments() { return Map.copyOf(data.enchants); }
    @Override public boolean containsEnchantment(Enchantment e) { return data.enchants.containsKey(e); }
    @Override public int getEnchantmentLevel(Enchantment e) { return data.enchants.getOrDefault(e, 0); }
    @Override public void addUnsafeEnchantment(Enchantment e, int level) { data.enchants.put(e, level); this.refreshHandle(); }
    @Override public void addUnsafeEnchantments(Map<Enchantment, Integer> all) { data.enchants.putAll(all); this.refreshHandle(); }
    @Override public void addEnchantments(Map<Enchantment, Integer> all) { all.forEach(this::addEnchantment); }
    @Override public void removeEnchantments() { data.enchants.clear(); this.refreshHandle(); }

    @Override
    public void addEnchantment(Enchantment e, int level) {
        Objects.requireNonNull(e, "Enchantment cannot be null");
        if (level < e.getStartLevel() || level > e.getMaxLevel()) {
            throw new IllegalArgumentException("Enchantment level is either too low or too high (given " + level
                    + ", bounds are " + e.getStartLevel() + " to " + e.getMaxLevel() + ")");
        }
        data.enchants.put(e, level);
        this.refreshHandle();
    }

    @Override
    public int removeEnchantment(Enchantment e) {
        Integer old = data.enchants.remove(e);
        this.refreshHandle();
        return old == null ? 0 : old;
    }

    @Override
    public boolean isSimilar(ItemStack other) {
        if (other == this) return true;
        if (other instanceof StackImpl i) i.syncCustomFromHandle();
        this.syncCustomFromHandle();
        if (other == null || other.getType() != type) return false;
        return data(other).equals(data);
    }

    /** Компоненты любой стопки: наша, обёртка Paper над нашей или чужая без меты. */
    static Data data(ItemStack s) {
        if (s instanceof StackImpl i) {
            i.syncCustomFromHandle();
            return i.data;
        }
        return s.hasItemMeta() && s.getItemMeta() instanceof ItemMetaImpl m ? m.data : new Data();
    }

    @Override
    public boolean equals(Object o) {
        return o instanceof ItemStack s && isSimilar(s) && s.getAmount() == amount;
    }

    @Override
    public int hashCode() {
        return Objects.hash(type, amount, data);
    }

    @Override
    public StackImpl clone() {
        this.syncCustomFromHandle();
        return new StackImpl(type, amount, data.copy());
    }

    @Override
    public String toString() {
        return "ItemStack{" + type + " x " + amount + (data.isEmpty() ? "" : ", " + data) + "}";
    }

    /** Компоненты стопки. */
    /** Один взрыв фейерверка: shape 0..4, цвета, trail/twinkle. */
    static final class Shot {
        final int shape;
        final int[] colors;
        final int[] fade;
        final boolean trail;
        final boolean twinkle;

        Shot(int shape, int[] colors, int[] fade, boolean trail, boolean twinkle) {
            this.shape = shape;
            this.colors = colors;
            this.fade = fade;
            this.trail = trail;
            this.twinkle = twinkle;
        }

        static Shot of(org.bukkit.FireworkEffect effect) {
            int shape = switch (effect.getType()) {
                case BALL -> 0;
                case BALL_LARGE -> 1;
                case STAR -> 2;
                case CREEPER -> 3;
                case BURST -> 4;
            };
            return new Shot(shape,
                    effect.getColors().stream().mapToInt(org.bukkit.Color::asRGB).toArray(),
                    effect.getFadeColors().stream().mapToInt(org.bukkit.Color::asRGB).toArray(),
                    effect.hasTrail(), effect.hasFlicker());
        }

        org.bukkit.FireworkEffect effect() {
            org.bukkit.FireworkEffect.Type type = switch (shape) {
                case 1 -> org.bukkit.FireworkEffect.Type.BALL_LARGE;
                case 2 -> org.bukkit.FireworkEffect.Type.STAR;
                case 3 -> org.bukkit.FireworkEffect.Type.CREEPER;
                case 4 -> org.bukkit.FireworkEffect.Type.BURST;
                default -> org.bukkit.FireworkEffect.Type.BALL;
            };
            org.bukkit.FireworkEffect.Builder builder = org.bukkit.FireworkEffect.builder()
                    .with(type)
                    .trail(trail)
                    .flicker(twinkle);
            for (int c : colors) {
                builder.withColor(org.bukkit.Color.fromRGB(c));
            }
            for (int c : fade) {
                builder.withFade(org.bukkit.Color.fromRGB(c));
            }
            return builder.build();
        }

        @Override
        public boolean equals(Object o) {
            return o instanceof Shot s && s.shape == shape && s.trail == trail
                    && s.twinkle == twinkle && java.util.Arrays.equals(s.colors, colors)
                    && java.util.Arrays.equals(s.fade, fade);
        }

        @Override
        public int hashCode() {
            return Objects.hash(shape, java.util.Arrays.hashCode(colors),
                    java.util.Arrays.hashCode(fade), trail, twinkle);
        }
    }

    /** Данные стека. */
    static final class Data {
        int damage;
        final Map<Enchantment, Integer> enchants = new LinkedHashMap<>();
        Component name;
        List<Component> lore = new ArrayList<>();
        /** Непонятые сервером компоненты (hex), возвращаются как есть. */
        String raw;
        /** Чары зачарованной книги — как пришли от сервера. */
        JsonObject stored;
        /** {@code custom_data}: compound NBT, в нём {@code PublicBukkitValues}. */
        Map<String, Object> custom = new LinkedHashMap<>();
        /** {@code writable_book_content} / {@code written_book_content}; нет книги — {@code null}. */
        BookData book;
        /** item_name: отдельно от custom_name (Paper). */
        Component itemName;
        /** item_model и tooltip_style: ключи. */
        String itemModel;
        String tooltipStyle;
        /** hide_tooltip. */
        boolean hideTooltip;
        /** enchantment_glint_override: null - по умолчанию. */
        Boolean glintOverride;
        /** potion_contents.potion: ключ зелья. */
        String potion;
        /** potion_contents.custom_effects: свои эффекты. */
        final List<EffectData> potionEffects = new ArrayList<>();
        /** potion_contents.custom_color: RGB. */
        Integer potionColor;
        /** attribute_modifiers: модификаторы атрибутов предмета. */
        final List<AttrData> attributeModifiers = new ArrayList<>();
        /** trim: материал и узор брони. */
        String trimMaterial;
        String trimPattern;
        /** dyed_color: цвет кожи/брони. */
        Integer dyedColor;

        record AttrData(String attribute, String id, double amount,
                String operation, String slot) {
        }

        record EffectData(String effect, int amplifier, int duration,
                boolean ambient, boolean particles, boolean icon) {
        }
        /** fireworks: длительность полёта и взрывы. */
        Integer fireworkFlight;
        final List<Shot> fireworkShots = new ArrayList<>();
        /** instrument: ключ инструмента (козий рог). */
        String instrument;
        /** Остальные компоненты в формате строки Rust (еда, инструмент, голова…). */
        final JsonObject extra = new JsonObject();

        /** {@code custom_model_data} в строке: целое для legacy-вида, иначе объект. */
        static JsonElement modelDataJson(JsonObject o) {
            JsonArray floats = o.has("floats") ? o.getAsJsonArray("floats") : new JsonArray();
            boolean rest = o.has("flags") && !o.getAsJsonArray("flags").isEmpty()
                    || o.has("strings") && !o.getAsJsonArray("strings").isEmpty()
                    || o.has("colors") && !o.getAsJsonArray("colors").isEmpty();
            if (!rest && floats.size() == 1 && floats.get(0).getAsDouble() == Math.rint(floats.get(0).getAsDouble())
                    && Math.abs(floats.get(0).getAsDouble()) <= 1 << 24) {
                return new com.google.gson.JsonPrimitive(floats.get(0).getAsInt());
            }
            return o;
        }

        /** unbreakable: unit-компонент, null-значения нет. */
        boolean unbreakable;
        /** banner_patterns: слои знамени (`minecraft:banner_patterns`). */
        final List<org.bukkit.block.banner.Pattern> bannerPatterns = new ArrayList<>();
        /** map_id: номер карты (`minecraft:map_id`). */
        Integer mapId;

        /** {@code custom_data} без пустого {@code PublicBukkitValues} (пустой PDC не сохраняется). */
        Map<String, Object> customOut() {
            if (custom.get(PDC) instanceof Map<?, ?> m && m.isEmpty()) {
                Map<String, Object> out = new LinkedHashMap<>(custom);
                out.remove(PDC);
                return out;
            }
            return custom;
        }

        boolean isEmpty() {
            return damage == 0 && enchants.isEmpty() && name == null && lore.isEmpty() && raw == null
                    && stored == null && book == null && customOut().isEmpty()
                    && itemName == null && itemModel == null && tooltipStyle == null
                    && !hideTooltip && glintOverride == null
                    && potion == null && fireworkFlight == null && fireworkShots.isEmpty()
                    && instrument == null && extra.isEmpty() && !unbreakable
                    && bannerPatterns.isEmpty() && mapId == null
                    && potionEffects.isEmpty() && potionColor == null
                    && attributeModifiers.isEmpty()
                    && trimMaterial == null && trimPattern == null && dyedColor == null;
        }

        Data copy() {
            Data d = new Data();
            d.damage = damage;
            d.enchants.putAll(enchants);
            d.name = name;
            d.lore = new ArrayList<>(lore);
            d.raw = raw;
            d.stored = stored == null ? null : stored.deepCopy();
            d.book = book == null ? null : book.copy();
            d.itemName = itemName;
            d.itemModel = itemModel;
            d.tooltipStyle = tooltipStyle;
            d.hideTooltip = hideTooltip;
            d.glintOverride = glintOverride;
            d.potion = potion;
            d.potionEffects.addAll(potionEffects);
            d.potionColor = potionColor;
            d.attributeModifiers.addAll(attributeModifiers);
            d.trimMaterial = trimMaterial;
            d.trimPattern = trimPattern;
            d.dyedColor = dyedColor;
            d.fireworkFlight = fireworkFlight;
            d.fireworkShots.addAll(fireworkShots);
            d.instrument = instrument;
            extra.entrySet().forEach(e -> d.extra.add(e.getKey(), e.getValue().deepCopy()));
            d.unbreakable = unbreakable;
            d.bannerPatterns.addAll(bannerPatterns);
            d.mapId = mapId;
            @SuppressWarnings("unchecked")
            Map<String, Object> c = (Map<String, Object>) PdcImpl.copy(custom);
            d.custom = c;
            return d;
        }

        private static int[] ints(JsonElement e) {
            if (e == null || !e.isJsonArray()) {
                return new int[0];
            }
            JsonArray a = e.getAsJsonArray();
            int[] out = new int[a.size()];
            for (int i = 0; i < out.length; i++) {
                out[i] = a.get(i).getAsInt();
            }
            return out;
        }

        private static org.bukkit.block.banner.PatternType patternType(String name) {
            NamespacedKey key = NamespacedKey.fromString(name);
            org.bukkit.block.banner.PatternType type = key == null ? null : org.bukkit.Registry.BANNER_PATTERN.get(key);
            // Короткий код ({@code cr}) — из старых конфигов.
            return type != null ? type : org.bukkit.block.banner.PatternType.getByIdentifier(name);
        }

        private static org.bukkit.DyeColor dyeColor(String name) {
            try {
                return org.bukkit.DyeColor.valueOf(name.toUpperCase(java.util.Locale.ROOT));
            } catch (IllegalArgumentException e) {
                return null;
            }
        }

        /**
         * Rust пишет отсутствующие поля явным {@code null}, а не выбранный
         * слот мешка — {@code -1}: без чистки равные стопки не равны.
         */
        private static JsonElement withoutNulls(JsonElement value) {
            if (value.isJsonObject()) {
                JsonObject out = new JsonObject();
                value.getAsJsonObject().entrySet().forEach(e -> {
                    if (!e.getValue().isJsonNull()) {
                        out.add(e.getKey(), withoutNulls(e.getValue()));
                    }
                });
                return out;
            }
            if (value.isJsonArray()) {
                JsonArray out = new JsonArray();
                value.getAsJsonArray().forEach(e -> out.add(withoutNulls(e)));
                return out;
            }
            return value;
        }

        static Data parse(String json) {
            Data d = new Data();
            JsonObject j = JsonParser.parseString(json).getAsJsonObject();
            GsonComponentSerializer gson = GsonComponentSerializer.gson();
            if (j.has("damage")) d.damage = j.get("damage").getAsInt();
            if (j.has("enchantments")) {
                for (Map.Entry<String, JsonElement> e : j.getAsJsonObject("enchantments").entrySet()) {
                    NamespacedKey k = NamespacedKey.fromString(e.getKey());
                    Enchantment ench = k == null ? null : Registry.ENCHANTMENT.get(k);
                    if (ench != null) d.enchants.put(ench, e.getValue().getAsInt());
                }
            }
            if (j.has("name")) d.name = gson.deserializeFromTree(j.get("name"));
            if (j.has("lore")) {
                for (JsonElement l : j.getAsJsonArray("lore")) d.lore.add(gson.deserializeFromTree(l));
            }
            if (j.has("raw")) d.raw = j.get("raw").getAsString();
            if (j.has("stored")) d.stored = j.getAsJsonObject("stored");
            if (j.has("book")) d.book = BookData.parse(j.getAsJsonObject("book"));
            if (j.has("item_name")) d.itemName = gson.deserializeFromTree(j.get("item_name"));
            if (j.has("item_model")) d.itemModel = j.get("item_model").getAsString();
            if (j.has("tooltip_style")) d.tooltipStyle = j.get("tooltip_style").getAsString();
            if (j.has("hide_tooltip")) d.hideTooltip = j.get("hide_tooltip").getAsBoolean();
            if (j.has("glint_override")) d.glintOverride = j.get("glint_override").getAsBoolean();
            if (j.has("potion")) d.potion = j.get("potion").getAsString();
            if (j.has("potion_color")) d.potionColor = j.get("potion_color").getAsInt();
            if (j.has("potion_effects")) {
                for (JsonElement effect : j.getAsJsonArray("potion_effects")) {
                    JsonObject o = effect.getAsJsonObject();
                    if (o.has("effect")) {
                        d.potionEffects.add(new Data.EffectData(
                                o.get("effect").getAsString(),
                                o.has("amplifier") ? o.get("amplifier").getAsInt() : 0,
                                o.has("duration") ? o.get("duration").getAsInt() : 0,
                                o.has("ambient") && o.get("ambient").getAsBoolean(),
                                !o.has("particles") || o.get("particles").getAsBoolean(),
                                !o.has("icon") || o.get("icon").getAsBoolean()));
                    }
                }
            }
            if (j.has("attribute_modifiers")) {
                for (JsonElement modifier : j.getAsJsonArray("attribute_modifiers")) {
                    JsonObject o = modifier.getAsJsonObject();
                    if (o.has("attribute")) {
                        d.attributeModifiers.add(new Data.AttrData(
                                o.get("attribute").getAsString(),
                                o.has("id") ? o.get("id").getAsString() : "",
                                o.has("amount") ? o.get("amount").getAsDouble() : 0.0,
                                o.has("operation") ? o.get("operation").getAsString() : "add_value",
                                o.has("slot") && !o.get("slot").isJsonNull()
                                        ? o.get("slot").getAsString() : null));
                    }
                }
            }
            if (j.has("instrument")) d.instrument = j.get("instrument").getAsString();
            if (j.has("unbreakable")) d.unbreakable = j.get("unbreakable").getAsBoolean();
            if (j.has("map_id")) d.mapId = j.get("map_id").getAsInt();
            if (j.has("trim")) {
                JsonObject trim = j.getAsJsonObject("trim");
                if (trim.has("material")) d.trimMaterial = trim.get("material").getAsString();
                if (trim.has("pattern")) d.trimPattern = trim.get("pattern").getAsString();
            }
            if (j.has("dyed_color")) d.dyedColor = j.get("dyed_color").getAsInt();
            if (j.has("banner_patterns")) {
                for (JsonElement layer : j.getAsJsonArray("banner_patterns")) {
                    JsonObject o = layer.getAsJsonObject();
                    org.bukkit.block.banner.PatternType type =
                            patternType(o.get("pattern").getAsString());
                    org.bukkit.DyeColor color = dyeColor(o.get("color").getAsString());
                    if (type != null && color != null) {
                        d.bannerPatterns.add(new org.bukkit.block.banner.Pattern(color, type));
                    }
                }
            }
            if (j.has("fireworks")) {
                JsonObject fw = j.getAsJsonObject("fireworks");
                if (fw.has("flight")) d.fireworkFlight = fw.get("flight").getAsInt();
                if (fw.has("explosions")) {
                    for (JsonElement ex : fw.getAsJsonArray("explosions")) {
                        JsonObject o = ex.getAsJsonObject();
                        d.fireworkShots.add(new Shot(o.get("shape").getAsInt(),
                                ints(o.get("colors")), ints(o.get("fade")),
                                o.has("trail") && o.get("trail").getAsBoolean(),
                                o.has("twinkle") && o.get("twinkle").getAsBoolean()));
                    }
                }
            }
            if (j.has("custom")) d.custom = PdcImpl.Nbt.decode(j.getAsJsonObject("custom"));
            for (Map.Entry<String, JsonElement> e : j.entrySet()) {
                if (e.getKey().equals("bundle_selected") && e.getValue().getAsInt() < 0) {
                    continue;
                }
                if (!FIELDS.contains(e.getKey()) && !e.getValue().isJsonNull()) {
                    d.extra.add(e.getKey(), withoutNulls(e.getValue()));
                }
            }
            return d;
        }

        private static final java.util.Set<String> FIELDS = java.util.Set.of("damage", "enchantments", "name",
                "lore", "raw", "stored", "book", "item_name", "item_model", "tooltip_style", "hide_tooltip",
                "glint_override", "potion", "potion_color", "potion_effects", "attribute_modifiers", "instrument",
                "unbreakable", "map_id", "trim", "dyed_color", "banner_patterns", "fireworks", "custom");

        /** JSON для Rust; без компонентов — {@code null}. */
        String json() {
            if (isEmpty()) return null;
            JsonObject j = new JsonObject();
            GsonComponentSerializer gson = GsonComponentSerializer.gson();
            if (damage > 0) j.addProperty("damage", damage);
            if (!enchants.isEmpty()) {
                JsonObject e = new JsonObject();
                enchants.forEach((k, v) -> e.addProperty(k.getKey().toString(), v));
                j.add("enchantments", e);
            }
            if (name != null) j.add("name", gson.serializeToTree(name));
            if (!lore.isEmpty()) {
                JsonArray a = new JsonArray();
                lore.forEach(l -> a.add(gson.serializeToTree(l)));
                j.add("lore", a);
            }
            if (raw != null) j.addProperty("raw", raw);
            if (stored != null) j.add("stored", stored);
            if (book != null) j.add("book", book.json());
            if (itemName != null) j.add("item_name", gson.serializeToTree(itemName));
            if (itemModel != null) j.addProperty("item_model", itemModel);
            if (tooltipStyle != null) j.addProperty("tooltip_style", tooltipStyle);
            if (hideTooltip) j.addProperty("hide_tooltip", true);
            if (glintOverride != null) j.addProperty("glint_override", glintOverride);
            if (potion != null) j.addProperty("potion", potion);
            if (potionColor != null) j.addProperty("potion_color", potionColor);
            if (!potionEffects.isEmpty()) {
                JsonArray effects = new JsonArray();
                for (EffectData effect : potionEffects) {
                    JsonObject o = new JsonObject();
                    o.addProperty("effect", effect.effect());
                    o.addProperty("amplifier", effect.amplifier());
                    o.addProperty("duration", effect.duration());
                    o.addProperty("ambient", effect.ambient());
                    o.addProperty("particles", effect.particles());
                    o.addProperty("icon", effect.icon());
                    effects.add(o);
                }
                j.add("potion_effects", effects);
            }
            if (!attributeModifiers.isEmpty()) {
                JsonArray modifiers = new JsonArray();
                for (AttrData modifier : attributeModifiers) {
                    JsonObject o = new JsonObject();
                    o.addProperty("attribute", modifier.attribute());
                    o.addProperty("id", modifier.id());
                    o.addProperty("amount", modifier.amount());
                    o.addProperty("operation", modifier.operation());
                    if (modifier.slot() != null) {
                        o.addProperty("slot", modifier.slot());
                    }
                    modifiers.add(o);
                }
                j.add("attribute_modifiers", modifiers);
            }
            if (instrument != null) j.addProperty("instrument", instrument);
            if (unbreakable) j.addProperty("unbreakable", true);
            if (mapId != null) j.addProperty("map_id", mapId);
            if (trimMaterial != null && trimPattern != null) {
                JsonObject trim = new JsonObject();
                trim.addProperty("material", trimMaterial);
                trim.addProperty("pattern", trimPattern);
                j.add("trim", trim);
            }
            if (dyedColor != null) j.addProperty("dyed_color", dyedColor);
            if (!bannerPatterns.isEmpty()) {
                JsonArray layers = new JsonArray();
                for (org.bukkit.block.banner.Pattern pattern : bannerPatterns) {
                    JsonObject o = new JsonObject();
                    o.addProperty("pattern", pattern.getPattern().getKey().toString());
                    o.addProperty("color",
                            pattern.getColor().name().toLowerCase(java.util.Locale.ROOT));
                    layers.add(o);
                }
                j.add("banner_patterns", layers);
            }
            if (fireworkFlight != null || !fireworkShots.isEmpty()) {
                JsonObject fw = new JsonObject();
                fw.addProperty("flight", fireworkFlight == null ? 0 : fireworkFlight);
                JsonArray shots = new JsonArray();
                for (Shot shot : fireworkShots) {
                    JsonObject o = new JsonObject();
                    o.addProperty("shape", shot.shape);
                    JsonArray colors = new JsonArray();
                    for (int c : shot.colors) colors.add(c);
                    o.add("colors", colors);
                    JsonArray fade = new JsonArray();
                    for (int c : shot.fade) fade.add(c);
                    o.add("fade", fade);
                    o.addProperty("trail", shot.trail);
                    o.addProperty("twinkle", shot.twinkle);
                    shots.add(o);
                }
                fw.add("explosions", shots);
                j.add("fireworks", fw);
            }
            if (!customOut().isEmpty()) j.add("custom", PdcImpl.Nbt.encode(customOut()));
            extra.entrySet().forEach(e -> j.add(e.getKey(), e.getValue()));
            return j.toString();
        }

        @Override
        public boolean equals(Object o) {
            return o instanceof Data d && d.damage == damage && d.enchants.equals(enchants)
                    && Objects.equals(d.name, name) && d.lore.equals(lore) && Objects.equals(d.raw, raw)
                    && Objects.equals(d.stored, stored)
                    && Objects.equals(d.book, book)
                    && Objects.equals(d.itemName, itemName)
                    && Objects.equals(d.itemModel, itemModel)
                    && Objects.equals(d.tooltipStyle, tooltipStyle)
                    && d.hideTooltip == hideTooltip
                    && Objects.equals(d.glintOverride, glintOverride)
                    && Objects.equals(d.potion, potion)
                    && d.potionEffects.equals(potionEffects)
                    && Objects.equals(d.potionColor, potionColor)
                    && d.attributeModifiers.equals(attributeModifiers)
                    && Objects.equals(d.trimMaterial, trimMaterial)
                    && Objects.equals(d.trimPattern, trimPattern)
                    && Objects.equals(d.dyedColor, dyedColor)
                    && Objects.equals(d.fireworkFlight, fireworkFlight)
                    && d.fireworkShots.equals(fireworkShots)
                    && Objects.equals(d.instrument, instrument)
                    && d.extra.equals(extra)
                    && d.unbreakable == unbreakable
                    && d.bannerPatterns.equals(bannerPatterns)
                    && Objects.equals(d.mapId, mapId)
                    && PdcImpl.Nbt.encode(d.customOut()).equals(PdcImpl.Nbt.encode(customOut()));
        }

        @Override
        public int hashCode() {
            return Objects.hash(damage, enchants, name, lore, raw, stored, book, itemName,
                    itemModel, tooltipStyle, hideTooltip, glintOverride, potion,
                    potionEffects, potionColor, attributeModifiers,
                    trimMaterial, trimPattern, dyedColor,
                    fireworkFlight, fireworkShots, instrument, extra, unbreakable,
                    bannerPatterns, mapId, PdcImpl.Nbt.encode(customOut()));
        }

        @Override
        public String toString() {
            String j = json();
            return j == null ? "{}" : j;
        }
    }

    /** Ключ данных плагинов в {@code custom_data} (как у CraftBukkit). */
    static final String PDC = "PublicBukkitValues";
}
