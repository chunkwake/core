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
import org.bukkit.inventory.meta.Damageable;
import org.bukkit.inventory.meta.ItemMeta;

/**
 * {@link ItemStack} с компонентами, которые понимает Rust-сервер: износ, чары, имя и
 * описание (плюс непонятые сервером компоненты как есть). В Paper это CraftItemStack;
 * здесь — тот же «делегат», что возвращают {@code ItemStack.of} и {@code ItemType.createItemStack}.
 */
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

    // Paper data-component API: у CraftItemStack-делегата значения хранятся
    // в Rust-модели, поэтому компонентные запросы отвечают пусто, но не
    // падают NPE (nightcore/ExcellentCrates вызывают их у нового ItemStack).
    @Override public java.util.Set<io.papermc.paper.datacomponent.DataComponentType> getDataTypes() {
        return java.util.Set.of();
    }

    @Override public <T> T getData(
            io.papermc.paper.datacomponent.DataComponentType.Valued<T> component) {
        return null;
    }

    @Override public <T> T getDataOrDefault(
            io.papermc.paper.datacomponent.DataComponentType.Valued<? extends T> component,
            T fallback) {
        return fallback;
    }

    @Override public <T> void setData(
            io.papermc.paper.datacomponent.DataComponentType.Valued<T> component,
            io.papermc.paper.datacomponent.DataComponentBuilder<T> builder) {
    }

    @Override public <T> void setData(
            io.papermc.paper.datacomponent.DataComponentType.Valued<T> component, T value) {
    }

    @Override public void setData(io.papermc.paper.datacomponent.DataComponentType.NonValued component) {
    }

    @Override public void unsetData(io.papermc.paper.datacomponent.DataComponentType component) {
    }

    @Override public void resetData(io.papermc.paper.datacomponent.DataComponentType component) {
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
        return false;
    }

    @Override public void copyDataFrom(ItemStack other,
            java.util.function.Predicate<io.papermc.paper.datacomponent.DataComponentType> filter) {
        if (other != null) {
            this.data = data(other).copy();
        }
    }

    @Override public boolean isDataOverridden(io.papermc.paper.datacomponent.DataComponentType component) {
        return false;
    }

    @Override public boolean matchesWithoutData(ItemStack other,
            java.util.Set<io.papermc.paper.datacomponent.DataComponentType> types, boolean ignoreCount) {
        return other != null && isSimilar(other);
    }

    @Override public net.kyori.adventure.text.Component effectiveName() {
        return this.data.name == null ? net.kyori.adventure.text.Component.empty() : this.data.name;
    }

    @Override public String translationKey() {
        return "item." + this.type.getKey().getNamespace() + "." + this.type.getKey().getKey();
    }

    @Override public boolean isRepairableBy(ItemStack other) {
        return other != null && other.getType() == this.type;
    }

    @Override public int getMaxItemUseDuration(org.bukkit.entity.LivingEntity entity) {
        return 0;
    }

    @Override public java.util.List<net.kyori.adventure.text.Component> computeTooltipLines(
            io.papermc.paper.inventory.tooltip.TooltipContext context, org.bukkit.entity.Player player) {
        return java.util.List.of();
    }

    @Override public boolean editPersistentDataContainer(
            java.util.function.Consumer<org.bukkit.persistence.PersistentDataContainer> consumer) {
        return false;
    }

    @Override public Material getType() { return type; }
    @Override public void setType(Material type) { this.type = Objects.requireNonNull(type, "type"); this.refreshHandle(); }
    @Override public int getAmount() { return amount; }
    @Override public void setAmount(int amount) { this.amount = amount; this.refreshHandle(); }
    @Override public int getMaxStackSize() { return Registries.maxStack(type); }
    @Override public boolean isEmpty() { return type == Material.AIR || amount <= 0; }
    @Override public boolean hasItemMeta() { syncCustomFromHandle(); return !isEmpty() && !data.isEmpty(); }
    @Override public ItemMeta getItemMeta() { syncCustomFromHandle(); return isEmpty() ? null : MetaImpl.create(data.copy(), type).api; }
    @Override public short getDurability() { return (short) data.damage; }
    @Override public void setDurability(short d) { data.damage = Math.max(0, d); this.refreshHandle(); }

    @Override
    public boolean setItemMeta(ItemMeta meta) {
        if (meta == null) {
            data = new Data();
            this.refreshHandle();
            return true;
        }
        if (Stub.impl(meta) instanceof MetaImpl m) {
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
        return s.hasItemMeta() && Stub.impl(s.getItemMeta()) instanceof MetaImpl m ? m.data : new Data();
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
        /** legacy custom_model_data: целое, хранится первым float компонента. */
        Integer customModelData;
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
                    && instrument == null && customModelData == null && !unbreakable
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
            d.customModelData = customModelData;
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
            String id = name.contains(":") ? name.substring(name.indexOf(':') + 1) : name;
            return org.bukkit.block.banner.PatternType.getByIdentifier(id);
        }

        private static org.bukkit.DyeColor dyeColor(String name) {
            try {
                return org.bukkit.DyeColor.valueOf(name.toUpperCase(java.util.Locale.ROOT));
            } catch (IllegalArgumentException e) {
                return null;
            }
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
            if (j.has("custom_model_data")) d.customModelData = j.get("custom_model_data").getAsInt();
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
            return d;
        }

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
            if (customModelData != null) j.addProperty("custom_model_data", customModelData);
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
                    && Objects.equals(d.customModelData, customModelData)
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
                    fireworkFlight, fireworkShots, instrument, customModelData, unbreakable,
                    bannerPatterns, mapId, PdcImpl.Nbt.encode(customOut()));
        }

        @Override
        public String toString() {
            String j = json();
            return j == null ? "{}" : j;
        }
    }

    /**
     * {@link ItemMeta} и {@link Damageable} над копией компонентов: изменения попадают в
     * стопку через {@link ItemStack#setItemMeta}, как у CraftMetaItem.
     */
    /** Ключ данных плагинов в {@code custom_data} (как у CraftBukkit). */
    static final String PDC = "PublicBukkitValues";

    /** {@code CustomModelDataComponent} над legacy-целым: floats[0] — CMD.
     * Плагины (nightcore) ждут не-null, даже если данных нет. */
    static final class CmdImpl {
        private final Data data;

        CmdImpl() {
            this(null);
        }

        CmdImpl(Data data) {
            this.data = data;
        }

        public java.util.List<Float> getFloats() {
            return data == null || data.customModelData == null
                    ? java.util.List.of()
                    : java.util.List.of((float) data.customModelData);
        }

        public void setFloats(java.util.List<Float> floats) {
            if (data != null) {
                data.customModelData = floats == null || floats.isEmpty()
                        ? null : floats.get(0).intValue();
            }
        }

        public java.util.List<Boolean> getFlags() {
            return java.util.List.of();
        }

        public void setFlags(java.util.List<Boolean> flags) {
        }

        public java.util.List<String> getStrings() {
            return java.util.List.of();
        }

        public void setStrings(java.util.List<String> strings) {
        }

        public java.util.List<org.bukkit.Color> getColors() {
            return java.util.List.of();
        }

        public void setColors(java.util.List<org.bukkit.Color> colors) {
        }

        public java.util.Map<String, Object> serialize() {
            return java.util.Map.of();
        }
    }

    /** Общий пустой custom-model-data для всех реализаций меты. */
    private static final org.bukkit.inventory.meta.components.CustomModelDataComponent CUSTOM_MODEL_DATA =
            Stub.of(org.bukkit.inventory.meta.components.CustomModelDataComponent.class,
                    new CmdImpl());

    static org.bukkit.inventory.meta.components.CustomModelDataComponent customModelData() {
        return CUSTOM_MODEL_DATA;
    }

    static class MetaImpl {
        final ItemMeta api;
        final Data data;
        /** Тип стопки: у книг мета ещё и {@link org.bukkit.inventory.meta.BookMeta}, как CraftMetaBook. */
        final Material type;

        /** Paper-компонент custom model data: не-null (nightcore), отражает legacy int. */
        public org.bukkit.inventory.meta.components.CustomModelDataComponent
                getCustomModelDataComponent() {
            return Stub.of(org.bukkit.inventory.meta.components.CustomModelDataComponent.class,
                    new CmdImpl(data));
        }

        public void setCustomModelDataComponent(
                org.bukkit.inventory.meta.components.CustomModelDataComponent component) {
            java.util.List<Float> floats = component == null ? null : component.getFloats();
            data.customModelData = floats == null || floats.isEmpty()
                    ? null : floats.get(0).intValue();
        }

        static MetaImpl create(Data data, Material type) {
            if (isLeatherArmor(type)) {
                return new LeatherArmorMetaImpl(data, type);
            }
            if (isArmor(type)) {
                return new ArmorMetaImpl(data, type);
            }
            return new MetaImpl(data, type);
        }

        private static boolean isArmor(Material type) {
            if (type == Material.TURTLE_HELMET || type == Material.WOLF_ARMOR) {
                return true;
            }
            String name = type == null ? "" : type.name();
            return name.endsWith("_HELMET") || name.endsWith("_CHESTPLATE")
                    || name.endsWith("_LEGGINGS") || name.endsWith("_BOOTS");
        }

        private static boolean isLeatherArmor(Material type) {
            return isArmor(type) && type.name().startsWith("LEATHER_");
        }

        MetaImpl(Data data, Material type) {
            this(data, type, false);
        }

        MetaImpl(Data data, Material type, boolean direct) {
            this.data = data;
            this.type = type;
            if (direct) {
                // Конкретный класс (например, ArmorMetaImpl) сам реализует
                // интерфейсы; Proxy здесь не нужен и только мешал бы clone().
                this.api = (ItemMeta) this;
                return;
            }
            // SkullMeta нужен EconomyShopGUI, но его clone() возвращает
            // SkullMeta, а Damageable.clone() — Damageable, поэтому один
            // Proxy с обоими интерфейсами невозможен: выбираем по типу.
            boolean skull = type != null
                    && (type == Material.PLAYER_HEAD || type == Material.PLAYER_WALL_HEAD
                            || type.name().endsWith("_SKULL") || type.name().endsWith("_HEAD"));
            boolean potion = type != null
                    && (type == Material.POTION || type == Material.SPLASH_POTION
                            || type == Material.LINGERING_POTION || type == Material.TIPPED_ARROW);
            boolean enchantedBook = type == Material.ENCHANTED_BOOK;
            boolean map = type == Material.MAP || type == Material.FILLED_MAP;
            boolean leather = type != null && type.name().startsWith("LEATHER_");
            boolean firework = type == Material.FIREWORK_ROCKET || type == Material.FIREWORK_STAR;
            boolean instrument = type == Material.GOAT_HORN;
            this.api = type == Material.WRITABLE_BOOK || type == Material.WRITTEN_BOOK
                    ? (ItemMeta) Stub.ofAll(new Class<?>[] {
                            org.bukkit.inventory.meta.BookMeta.class,
                            ItemMeta.class}, this)
                    : type != null && type.name().endsWith("_BANNER")
                            ? Stub.of(org.bukkit.inventory.meta.BannerMeta.class, this)
                            : type == Material.SHIELD
                                    ? Stub.of(org.bukkit.inventory.meta.BlockStateMeta.class, this)
                                    : skull
                                    ? new SkullMetaImpl(
                                            new net.minecraft.world.item.component.ResolvableProfile())
                                    : potion
                                            ? Stub.of(org.bukkit.inventory.meta.PotionMeta.class, this)
                                            : enchantedBook
                                                    ? Stub.of(
                                                            org.bukkit.inventory.meta
                                                                    .EnchantmentStorageMeta.class, this)
                                                    : map
                                                            ? Stub.of(
                                                                    org.bukkit.inventory.meta
                                                                            .MapMeta.class, this)
                                                            : leather
                                                                    ? Stub.of(
                                                                            org.bukkit.inventory.meta
                                                                                    .LeatherArmorMeta.class,
                                                                            this)
                                                                    : firework
                                                                            ? Stub.of(
                                                                                    org.bukkit.inventory
                                                                                            .meta
                                                                                            .FireworkMeta.class,
                                                                                    this)
                                                                            : instrument
                                                                                    ? Stub.of(
                                                                                            org.bukkit
                                                                                                    .inventory
                                                                                                    .meta
                                                                                                    .MusicInstrumentMeta.class,
                                                                                            this)
                                                                                    : Stub.of(
                                                                                            Damageable.class,
                                                                                            this);
        }

        private static String legacy(Component c) {
            return net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().serialize(c);
        }

        private static Component fromLegacy(String s) {
            return net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(s);
        }

        public org.bukkit.block.BlockState getBlockState() {
            return this.type != null
                    && (this.type == Material.SHIELD || this.type.name().endsWith("_BANNER"))
                    ? BannerStateImpl.api()
                    : BannerStateImpl.generic(this.type);
        }

        public void setBlockState(org.bukkit.block.BlockState state) {
            // состояние баннера хранится в meta-данных; для placeholder-палитры
            // InvSee++ достаточно сохранить базовый цвет и паттерны.
        }

        public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() {
            if (!(data.custom.get(PDC) instanceof Map<?, ?>)) {
                data.custom.put(PDC, new LinkedHashMap<String, Object>());
            }
            @SuppressWarnings("unchecked")
            Map<String, Object> tags = (Map<String, Object>) data.custom.get(PDC);
            return new PdcImpl(tags).api;
        }

        public boolean hasDisplayName() { return data.name != null; }
        public Component displayName() { return data.name; }
        public void displayName(Component name) { data.name = name; }
        public String getDisplayName() { return data.name == null ? "" : legacy(data.name); }
        public void setDisplayName(String name) { data.name = name == null ? null : fromLegacy(name); }
        public boolean hasCustomName() { return hasDisplayName(); }
        public Component customName() { return data.name; }
        public void customName(Component name) { data.name = name; }

        public boolean hasLore() { return !data.lore.isEmpty(); }
        public List<Component> lore() { return data.lore.isEmpty() ? null : List.copyOf(data.lore); }
        public void lore(List<? extends Component> lore) { data.lore = lore == null ? new ArrayList<>() : new ArrayList<>(lore); }
        public List<String> getLore() {
            return data.lore.isEmpty() ? null : new ArrayList<>(data.lore.stream().map(MetaImpl::legacy).toList());
        }
        public void setLore(List<String> lore) {
            data.lore = lore == null ? new ArrayList<>() : new ArrayList<>(lore.stream().map(MetaImpl::fromLegacy).toList());
        }

        public boolean hasEnchants() { return !data.enchants.isEmpty(); }
        public boolean hasEnchant(Enchantment e) { return data.enchants.containsKey(e); }
        public int getEnchantLevel(Enchantment e) { return data.enchants.getOrDefault(e, 0); }
        public Map<Enchantment, Integer> getEnchants() { return Map.copyOf(data.enchants); }
        public void removeEnchantments() {
            data.enchants.clear();
        }
        public boolean removeEnchant(Enchantment e) { return data.enchants.remove(e) != null; }
        public boolean hasConflictingEnchant(Enchantment e) {
            return data.enchants.keySet().stream().anyMatch(o -> !o.equals(e) && o.conflictsWith(e));
        }

        public boolean addEnchant(Enchantment e, int level, boolean ignoreLevelRestriction) {
            if (!ignoreLevelRestriction && (level < e.getStartLevel() || level > e.getMaxLevel())) {
                return false;
            }
            Integer old = data.enchants.put(e, level);
            return old == null || old != level;
        }

        // EnchantmentStorageMeta: компонент minecraft:stored_enchantments.
        private Map<Enchantment, Integer> storedEnchants() {
            Map<Enchantment, Integer> out = new LinkedHashMap<>();
            if (data.stored == null) {
                return out;
            }
            for (Map.Entry<String, JsonElement> e : data.stored.entrySet()) {
                NamespacedKey key = NamespacedKey.fromString(e.getKey());
                Enchantment ench = key == null ? null : Registry.ENCHANTMENT.get(key);
                if (ench != null) {
                    out.put(ench, e.getValue().getAsInt());
                }
            }
            return out;
        }

        private JsonObject storedRaw() {
            if (data.stored == null) {
                data.stored = new JsonObject();
            }
            return data.stored;
        }

        private void pruneStored() {
            if (data.stored != null && data.stored.isEmpty()) {
                data.stored = null;
            }
        }

        public boolean hasStoredEnchants() {
            return data.stored != null && !data.stored.isEmpty();
        }

        public boolean hasStoredEnchant(Enchantment e) {
            return e != null && data.stored != null && data.stored.has(e.getKey().toString());
        }

        public int getStoredEnchantLevel(Enchantment e) {
            JsonElement level = e == null || data.stored == null
                    ? null
                    : data.stored.get(e.getKey().toString());
            return level == null ? 0 : level.getAsInt();
        }

        public Map<Enchantment, Integer> getStoredEnchants() {
            return Map.copyOf(storedEnchants());
        }

        public boolean addStoredEnchant(Enchantment e, int level, boolean ignoreLevelRestriction) {
            Objects.requireNonNull(e, "Enchantment cannot be null");
            if (!ignoreLevelRestriction && (level < e.getStartLevel() || level > e.getMaxLevel())) {
                return false;
            }
            JsonObject raw = storedRaw();
            String key = e.getKey().toString();
            JsonElement old = raw.get(key);
            raw.addProperty(key, level);
            return old == null || old.getAsInt() != level;
        }

        public boolean removeStoredEnchant(Enchantment e) {
            Objects.requireNonNull(e, "Enchantment cannot be null");
            JsonElement old = data.stored == null ? null : data.stored.remove(e.getKey().toString());
            if (old == null) {
                throw new IllegalArgumentException("Enchantment " + e + " not found");
            }
            pruneStored();
            return true;
        }

        public boolean hasConflictingStoredEnchant(Enchantment e) {
            return storedEnchants().keySet().stream()
                    .anyMatch(other -> !other.equals(e) && other.conflictsWith(e));
        }

        // --- компоненты внешнего вида предмета (Paper ItemMeta) ---

        public boolean hasItemName() { return data.itemName != null; }
        public Component itemName() { return data.itemName; }
        public void itemName(Component name) { data.itemName = name; }
        public String getItemName() { return data.itemName == null ? "" : legacy(data.itemName); }
        public void setItemName(String name) {
            data.itemName = name == null ? null : fromLegacy(name);
        }

        public boolean hasItemModel() { return data.itemModel != null; }
        public NamespacedKey getItemModel() {
            return data.itemModel == null ? null : NamespacedKey.fromString(data.itemModel);
        }
        public void setItemModel(NamespacedKey key) {
            data.itemModel = key == null ? null : key.toString();
        }

        public boolean hasTooltipStyle() { return data.tooltipStyle != null; }
        public NamespacedKey getTooltipStyle() {
            return data.tooltipStyle == null ? null : NamespacedKey.fromString(data.tooltipStyle);
        }
        public void setTooltipStyle(NamespacedKey key) {
            data.tooltipStyle = key == null ? null : key.toString();
        }

        public boolean isHideTooltip() { return data.hideTooltip; }
        public void setHideTooltip(boolean hide) { data.hideTooltip = hide; }

        public boolean hasEnchantmentGlintOverride() { return data.glintOverride != null; }
        public Boolean getEnchantmentGlintOverride() { return data.glintOverride; }
        public void setEnchantmentGlintOverride(Boolean value) { data.glintOverride = value; }

        // --- PotionMeta ---

        private static org.bukkit.potion.PotionType potionType(String key) {
            NamespacedKey k = NamespacedKey.fromString(key);
            if (k == null) {
                return null;
            }
            for (org.bukkit.potion.PotionType type : org.bukkit.potion.PotionType.values()) {
                if (type.getKey().equals(k)) {
                    return type;
                }
            }
            return null;
        }

        public boolean hasBasePotionType() { return data.potion != null; }

        public org.bukkit.potion.PotionType getBasePotionType() {
            return data.potion == null ? null : potionType(data.potion);
        }

        public void setBasePotionType(org.bukkit.potion.PotionType type) {
            data.potion = type == null ? null : type.getKey().toString();
        }

        private static org.bukkit.potion.PotionEffectType effectType(String key) {
            NamespacedKey name = NamespacedKey.fromString(key);
            return name == null ? null : Registry.EFFECT.get(name);
        }

        private static String effectKey(org.bukkit.potion.PotionEffectType type) {
            return type == null ? null : type.getKey().toString();
        }

        public boolean hasCustomEffects() {
            return !data.potionEffects.isEmpty();
        }

        public List<org.bukkit.potion.PotionEffect> getCustomEffects() {
            List<org.bukkit.potion.PotionEffect> out = new ArrayList<>();
            for (Data.EffectData effect : data.potionEffects) {
                org.bukkit.potion.PotionEffectType type = effectType(effect.effect());
                if (type != null) {
                    out.add(new org.bukkit.potion.PotionEffect(type, effect.duration(),
                            effect.amplifier(), effect.ambient(), effect.particles(),
                            effect.icon()));
                }
            }
            return out;
        }

        public boolean addCustomEffect(org.bukkit.potion.PotionEffect effect,
                boolean overwrite) {
            Objects.requireNonNull(effect, "effect");
            String key = effectKey(effect.getType());
            if (key == null) {
                return false;
            }
            for (int i = 0; i < data.potionEffects.size(); i++) {
                if (data.potionEffects.get(i).effect().equals(key)) {
                    if (!overwrite) {
                        return false;
                    }
                    data.potionEffects.set(i, new Data.EffectData(key, effect.getAmplifier(),
                            effect.getDuration(), effect.isAmbient(), effect.hasParticles(),
                            effect.hasIcon()));
                    return true;
                }
            }
            data.potionEffects.add(new Data.EffectData(key, effect.getAmplifier(),
                    effect.getDuration(), effect.isAmbient(), effect.hasParticles(),
                    effect.hasIcon()));
            return true;
        }

        public boolean hasCustomEffect(org.bukkit.potion.PotionEffectType type) {
            String key = effectKey(type);
            return key != null && data.potionEffects.stream()
                    .anyMatch(effect -> effect.effect().equals(key));
        }

        public boolean removeCustomEffect(org.bukkit.potion.PotionEffectType type) {
            String key = effectKey(type);
            return key != null && data.potionEffects.removeIf(effect -> effect.effect().equals(key));
        }

        public boolean clearCustomEffects() {
            boolean had = !data.potionEffects.isEmpty();
            data.potionEffects.clear();
            return had;
        }

        public boolean hasColor() {
            return data.potionColor != null;
        }

        public org.bukkit.Color getColor() {
            return data.potionColor == null ? null : org.bukkit.Color.fromRGB(data.potionColor);
        }

        public void setColor(org.bukkit.Color color) {
            data.potionColor = color == null ? null : color.asRGB();
        }

        // --- attribute modifiers ---

        private static String operationName(org.bukkit.attribute.AttributeModifier.Operation op) {
            return switch (op) {
                case ADD_NUMBER -> "add_value";
                case ADD_SCALAR -> "add_multiplied_base";
                case MULTIPLY_SCALAR_1 -> "add_multiplied_total";
            };
        }

        private static org.bukkit.attribute.AttributeModifier.Operation operation(String name) {
            return switch (name) {
                case "add_multiplied_base" -> org.bukkit.attribute.AttributeModifier.Operation.ADD_SCALAR;
                case "add_multiplied_total" ->
                        org.bukkit.attribute.AttributeModifier.Operation.MULTIPLY_SCALAR_1;
                default -> org.bukkit.attribute.AttributeModifier.Operation.ADD_NUMBER;
            };
        }

        private static org.bukkit.inventory.EquipmentSlotGroup slotGroup(String name) {
            if (name == null) {
                return org.bukkit.inventory.EquipmentSlotGroup.ANY;
            }
            org.bukkit.inventory.EquipmentSlotGroup group =
                    org.bukkit.inventory.EquipmentSlotGroup.getByName(name);
            return group == null ? org.bukkit.inventory.EquipmentSlotGroup.ANY : group;
        }

        private static String slotName(org.bukkit.inventory.EquipmentSlotGroup group) {
            return group == null
                    ? "any"
                    : group.toString().toLowerCase(java.util.Locale.ROOT);
        }

        private static org.bukkit.attribute.Attribute attribute(String key) {
            NamespacedKey name = NamespacedKey.fromString(key);
            return name == null ? null : Registry.ATTRIBUTE.get(name);
        }

        private static String modifierId(org.bukkit.attribute.AttributeModifier modifier) {
            String name = modifier.getName();
            return name == null || name.isEmpty()
                    ? modifier.getUniqueId().toString()
                    : name;
        }

        private static Data.AttrData attrData(org.bukkit.attribute.Attribute attribute,
                org.bukkit.attribute.AttributeModifier modifier) {
            return new Data.AttrData(attribute.getKey().toString(), modifierId(modifier),
                    modifier.getAmount(), operationName(modifier.getOperation()),
                    slotName(modifier.getSlotGroup()));
        }

        private org.bukkit.attribute.AttributeModifier modifier(Data.AttrData stored) {
            org.bukkit.attribute.AttributeModifier.Operation operation =
                    operation(stored.operation());
            org.bukkit.inventory.EquipmentSlotGroup group = slotGroup(stored.slot());
            NamespacedKey key = NamespacedKey.fromString(stored.id());
            if (key != null) {
                return new org.bukkit.attribute.AttributeModifier(
                        key, stored.amount(), operation, group);
            }
            java.util.UUID uuid;
            try {
                uuid = java.util.UUID.fromString(stored.id());
            } catch (IllegalArgumentException e) {
                uuid = java.util.UUID.nameUUIDFromBytes(
                        stored.id().getBytes(java.nio.charset.StandardCharsets.UTF_8));
            }
            return new org.bukkit.attribute.AttributeModifier(
                    uuid, stored.id(), stored.amount(), operation, group);
        }

        public boolean hasAttributeModifiers() {
            return !data.attributeModifiers.isEmpty();
        }

        public com.google.common.collect.Multimap<org.bukkit.attribute.Attribute,
                org.bukkit.attribute.AttributeModifier> getAttributeModifiers() {
            com.google.common.collect.Multimap<org.bukkit.attribute.Attribute,
                    org.bukkit.attribute.AttributeModifier> out =
                    com.google.common.collect.ArrayListMultimap.create();
            for (Data.AttrData stored : data.attributeModifiers) {
                org.bukkit.attribute.Attribute attribute = attribute(stored.attribute());
                if (attribute != null) {
                    out.put(attribute, modifier(stored));
                }
            }
            return out;
        }

        public com.google.common.collect.Multimap<org.bukkit.attribute.Attribute,
                org.bukkit.attribute.AttributeModifier> getAttributeModifiers(
                        org.bukkit.inventory.EquipmentSlot slot) {
            com.google.common.collect.Multimap<org.bukkit.attribute.Attribute,
                    org.bukkit.attribute.AttributeModifier> out =
                    com.google.common.collect.ArrayListMultimap.create();
            for (Data.AttrData stored : data.attributeModifiers) {
                if (!slotGroup(stored.slot()).test(slot)) {
                    continue;
                }
                org.bukkit.attribute.Attribute attribute = attribute(stored.attribute());
                if (attribute != null) {
                    out.put(attribute, modifier(stored));
                }
            }
            return out;
        }

        public Collection<org.bukkit.attribute.AttributeModifier> getAttributeModifiers(
                org.bukkit.attribute.Attribute attribute) {
            List<org.bukkit.attribute.AttributeModifier> out = new ArrayList<>();
            String key = attribute.getKey().toString();
            for (Data.AttrData stored : data.attributeModifiers) {
                if (stored.attribute().equals(key)) {
                    out.add(modifier(stored));
                }
            }
            return out;
        }

        public boolean addAttributeModifier(org.bukkit.attribute.Attribute attribute,
                org.bukkit.attribute.AttributeModifier modifier) {
            Objects.requireNonNull(attribute, "attribute");
            Objects.requireNonNull(modifier, "modifier");
            data.attributeModifiers.add(attrData(attribute, modifier));
            return true;
        }

        public boolean removeAttributeModifier(org.bukkit.attribute.Attribute attribute) {
            String key = attribute == null ? null : attribute.getKey().toString();
            return key != null && data.attributeModifiers.removeIf(stored ->
                    stored.attribute().equals(key));
        }

        public boolean removeAttributeModifier(org.bukkit.inventory.EquipmentSlot slot) {
            return data.attributeModifiers.removeIf(stored ->
                    slotGroup(stored.slot()).test(slot));
        }

        public boolean removeAttributeModifier(org.bukkit.attribute.Attribute attribute,
                org.bukkit.attribute.AttributeModifier modifier) {
            Objects.requireNonNull(attribute, "attribute");
            Objects.requireNonNull(modifier, "modifier");
            return data.attributeModifiers.removeIf(stored ->
                    stored.equals(attrData(attribute, modifier)));
        }

        // --- FireworkMeta ---

        public void addEffect(org.bukkit.FireworkEffect effect) {
            if (effect == null) {
                throw new IllegalArgumentException("effect cannot be null");
            }
            data.fireworkShots.add(Shot.of(effect));
        }

        public void addEffects(org.bukkit.FireworkEffect... effects) {
            for (org.bukkit.FireworkEffect effect : effects) {
                addEffect(effect);
            }
        }

        public void addEffects(Iterable<org.bukkit.FireworkEffect> effects) {
            for (org.bukkit.FireworkEffect effect : effects) {
                addEffect(effect);
            }
        }

        public java.util.List<org.bukkit.FireworkEffect> getEffects() {
            java.util.List<org.bukkit.FireworkEffect> out = new ArrayList<>();
            for (Shot shot : data.fireworkShots) {
                out.add(shot.effect());
            }
            return out;
        }

        public int getEffectsSize() { return data.fireworkShots.size(); }

        public void removeEffect(int index) { data.fireworkShots.remove(index); }

        public void clearEffects() { data.fireworkShots.clear(); }

        public boolean hasEffects() { return !data.fireworkShots.isEmpty(); }

        public boolean hasPower() { return data.fireworkFlight != null && data.fireworkFlight > 0; }

        public int getPower() { return data.fireworkFlight == null ? 0 : data.fireworkFlight; }

        public void setPower(int power) {
            if (power < 0 || power > 255) {
                throw new IllegalArgumentException("power must be 0..255, got " + power);
            }
            data.fireworkFlight = power;
        }

        // --- MusicInstrumentMeta ---

        public org.bukkit.MusicInstrument getInstrument() {
            if (data.instrument == null) {
                return null;
            }
            NamespacedKey key = NamespacedKey.fromString(data.instrument);
            return key == null ? null : org.bukkit.MusicInstrument.getByKey(key);
        }

        public void setInstrument(org.bukkit.MusicInstrument instrument) {
            data.instrument = instrument == null ? null : instrument.getKey().toString();
        }

        // --- BannerMeta ---

        public List<org.bukkit.block.banner.Pattern> getPatterns() {
            return List.copyOf(data.bannerPatterns);
        }

        public void setPatterns(List<org.bukkit.block.banner.Pattern> patterns) {
            data.bannerPatterns.clear();
            if (patterns != null) {
                for (org.bukkit.block.banner.Pattern pattern : patterns) {
                    if (pattern != null) {
                        data.bannerPatterns.add(pattern);
                    }
                }
            }
        }

        public void addPattern(org.bukkit.block.banner.Pattern pattern) {
            if (pattern != null) {
                data.bannerPatterns.add(pattern);
            }
        }

        public org.bukkit.block.banner.Pattern getPattern(int index) {
            return data.bannerPatterns.get(index);
        }

        public org.bukkit.block.banner.Pattern removePattern(int index) {
            return data.bannerPatterns.remove(index);
        }

        public void setPattern(int index, org.bukkit.block.banner.Pattern pattern) {
            data.bannerPatterns.set(index, Objects.requireNonNull(pattern, "pattern"));
        }

        public int numberOfPatterns() {
            return data.bannerPatterns.size();
        }

        // --- MapMeta ---

        private org.bukkit.map.MapView mapView() {
            return data.mapId == null ? null : new MapViewImpl(data.mapId);
        }

        public boolean hasMapId() { return data.mapId != null; }
        public int getMapId() { return data.mapId == null ? -1 : data.mapId; }
        public void setMapId(int id) { data.mapId = id; }
        public boolean hasMapView() { return mapView() != null; }
        public org.bukkit.map.MapView getMapView() { return mapView(); }
        public void setMapView(org.bukkit.map.MapView view) {
            data.mapId = view == null ? null : view.getId();
        }

        public boolean isScaling() {
            org.bukkit.map.MapView view = mapView();
            return view != null && view.getScale() != org.bukkit.map.MapView.Scale.CLOSEST;
        }

        public void setScaling(boolean scaling) {
            org.bukkit.map.MapView view = mapView();
            if (view == null) {
                return;
            }
            if (!scaling) {
                view.setScale(org.bukkit.map.MapView.Scale.CLOSEST);
            } else if (view.getScale() == org.bukkit.map.MapView.Scale.CLOSEST) {
                view.setScale(org.bukkit.map.MapView.Scale.NORMAL);
            }
        }

        public boolean hasDamage() { return data.damage > 0; }
        public int getDamage() { return data.damage; }
        public void setDamage(int damage) { data.damage = Math.max(0, damage); }
        public boolean hasDamageValue() { return hasDamage(); }
        public void resetDamage() { data.damage = 0; }

        public boolean hasCustomModelData() { return data.customModelData != null; }

        public int getCustomModelData() {
            return data.customModelData == null ? 0 : data.customModelData;
        }

        public void setCustomModelData(Integer value) { data.customModelData = value; }

        public boolean hasCustomModelDataComponent() { return data.customModelData != null; }

        public boolean isUnbreakable() { return data.unbreakable; }
        public void setUnbreakable(boolean unbreakable) { data.unbreakable = unbreakable; }

        public java.util.Set<org.bukkit.inventory.ItemFlag> getItemFlags() {
            return java.util.Set.copyOf(flags());
        }
        public boolean hasItemFlag(org.bukkit.inventory.ItemFlag flag) {
            return flag != null && flags().contains(flag);
        }
        public void addItemFlags(org.bukkit.inventory.ItemFlag... flags) {
            if (flags != null) {
                for (org.bukkit.inventory.ItemFlag flag : flags) {
                    if (flag != null) {
                        flags().add(flag);
                    }
                }
            }
        }
        public void removeItemFlags(org.bukkit.inventory.ItemFlag... flags) {
            if (flags != null) {
                for (org.bukkit.inventory.ItemFlag flag : flags) {
                    flags().remove(flag);
                }
            }
        }
        @SuppressWarnings("unchecked")
        private java.util.Set<org.bukkit.inventory.ItemFlag> flags() {
            Object stored = data.custom.get("item_flags");
            if (stored instanceof java.util.Set<?> set) {
                return (java.util.Set<org.bukkit.inventory.ItemFlag>) set;
            }
            java.util.Set<org.bukkit.inventory.ItemFlag> created =
                    java.util.EnumSet.noneOf(org.bukkit.inventory.ItemFlag.class);
            data.custom.put("item_flags", created);
            return created;
        }

        public ItemMeta clone() { return MetaImpl.create(data.copy(), type).api; }

        // BookMeta / WritableBookMeta: страницы с 1, как у CraftMetaBook(Signed).
        private boolean written() {
            return data.book != null ? data.book.written : type == Material.WRITTEN_BOOK;
        }

        private BookData book() {
            if (data.book == null) {
                data.book = new BookData(type == Material.WRITTEN_BOOK);
            }
            return data.book;
        }

        private List<String> rawPages() {
            return data.book == null ? List.of() : data.book.pages;
        }

        private void checkPage(int page) {
            if (page < 1 || page > rawPages().size()) {
                throw new IllegalArgumentException("Invalid page number " + page + "/" + rawPages().size());
            }
        }

        private static Component component(String json) {
            return GsonComponentSerializer.gson().deserialize(json);
        }

        /** Страница в хранимый вид: у подписанной — JSON, у черновой — текст до 1024. */
        private String encode(Component c) {
            if (c == null) c = Component.empty();
            if (written()) return GsonComponentSerializer.gson().serialize(c);
            return truncate(legacy(c));
        }

        private String encode(String s) {
            if (s == null) s = "";
            return written() ? GsonComponentSerializer.gson().serialize(fromLegacy(s)) : truncate(s);
        }

        private static String truncate(String s) {
            return s.length() > BookData.WRITABLE_PAGE_LENGTH ? s.substring(0, BookData.WRITABLE_PAGE_LENGTH) : s;
        }

        public boolean hasPages() { return !rawPages().isEmpty(); }
        public int getPageCount() { return rawPages().size(); }

        public String getPage(int page) {
            checkPage(page);
            String p = rawPages().get(page - 1);
            return written() ? legacy(component(p)) : p;
        }

        public void setPage(int page, String text) {
            checkPage(page);
            book().pages.set(page - 1, encode(text));
        }

        public List<String> getPages() {
            List<String> out = new ArrayList<>();
            for (int i = 1; i <= rawPages().size(); i++) out.add(getPage(i));
            return out;
        }

        public void setPages(List<String> pages) {
            book().pages.clear();
            addPage(pages.toArray(String[]::new));
        }

        public void setPages(String... pages) { setPages(java.util.Arrays.asList(pages)); }

        public void addPage(String... pages) {
            for (String p : pages) {
                if (book().pages.size() >= BookData.MAX_PAGES) return;
                book().pages.add(encode(p));
            }
        }

        public Component page(int page) {
            checkPage(page);
            String p = rawPages().get(page - 1);
            return written() ? component(p) : fromLegacy(p);
        }

        public void page(int page, Component c) {
            checkPage(page);
            book().pages.set(page - 1, encode(c));
        }

        public List<Component> pages() {
            List<Component> out = new ArrayList<>();
            for (int i = 1; i <= rawPages().size(); i++) out.add(page(i));
            return out;
        }

        public void addPages(Component... pages) {
            for (Component c : pages) {
                if (book().pages.size() >= BookData.MAX_PAGES) return;
                book().pages.add(encode(c));
            }
        }

        /** {@code Book}-методы Adventure меняют копию, как CraftMetaBook. */
        public org.bukkit.inventory.meta.BookMeta pages(List<Component> pages) {
            MetaImpl m = MetaImpl.create(data.copy(), type);
            m.book().pages.clear();
            m.addPages(pages.toArray(Component[]::new));
            return (org.bukkit.inventory.meta.BookMeta) m.api;
        }

        public boolean hasTitle() { return written() && data.book != null && data.book.title != null; }
        public String getTitle() { return hasTitle() ? data.book.title : null; }

        public boolean setTitle(String title) {
            if (!written()) return false;
            if (title != null && title.length() > BookData.TITLE_LENGTH) return false;
            book().title = title;
            return true;
        }

        public Component title() { return hasTitle() ? fromLegacy(getTitle()) : null; }

        public org.bukkit.inventory.meta.BookMeta title(Component title) {
            MetaImpl m = MetaImpl.create(data.copy(), type);
            m.setTitle(title == null ? null : legacy(title));
            return (org.bukkit.inventory.meta.BookMeta) m.api;
        }

        public boolean hasAuthor() { return written() && data.book != null && data.book.author != null; }
        public String getAuthor() { return hasAuthor() ? data.book.author : null; }

        public void setAuthor(String author) {
            if (written()) book().author = author;
        }

        public Component author() { return hasAuthor() ? fromLegacy(getAuthor()) : null; }

        public org.bukkit.inventory.meta.BookMeta author(Component author) {
            MetaImpl m = MetaImpl.create(data.copy(), type);
            m.setAuthor(author == null ? null : legacy(author));
            return (org.bukkit.inventory.meta.BookMeta) m.api;
        }

        public boolean hasGeneration() { return written() && data.book != null; }

        public org.bukkit.inventory.meta.BookMeta.Generation getGeneration() {
            var all = org.bukkit.inventory.meta.BookMeta.Generation.values();
            return data.book == null ? all[0] : all[Math.max(0, Math.min(all.length - 1, data.book.generation))];
        }

        public void setGeneration(org.bukkit.inventory.meta.BookMeta.Generation g) {
            if (written()) book().generation = g == null ? 0 : g.ordinal();
        }

        public org.bukkit.inventory.meta.BookMeta.Spigot spigot() { return new org.bukkit.inventory.meta.BookMeta.Spigot(); }

        @Override
        public boolean equals(Object o) {
            return o instanceof ItemMeta m && Stub.impl(m) instanceof MetaImpl other && other.data.equals(data);
        }

        @Override
        public int hashCode() {
            return data.hashCode();
        }

        @Override
        public String toString() {
            return "ItemMeta" + data;
        }
    }
}
