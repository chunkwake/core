package dev.chunkwake.bridge;

import com.destroystokyo.paper.Namespaced;
import com.destroystokyo.paper.NamespacedTag;
import com.google.common.base.Preconditions;
import com.google.common.collect.ImmutableMultimap;
import com.google.common.collect.LinkedHashMultimap;
import com.google.common.collect.Multimap;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.registry.set.RegistryKeySet;
import io.papermc.paper.registry.set.RegistrySet;
import io.papermc.paper.registry.tag.TagKey;
import java.util.ArrayList;
import java.util.Collection;
import java.util.EnumSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import net.md_5.bungee.api.chat.BaseComponent;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.Tag;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.block.data.BlockData;
import org.bukkit.configuration.serialization.DelegateDeserialization;
import org.bukkit.damage.DamageType;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.EquipmentSlotGroup;
import org.bukkit.inventory.ItemFlag;
import org.bukkit.inventory.ItemRarity;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.BlockDataMeta;
import org.bukkit.inventory.meta.Damageable;
import org.bukkit.inventory.meta.ItemMeta;
import org.bukkit.inventory.meta.Repairable;
import org.bukkit.inventory.meta.components.CustomModelDataComponent;
import org.bukkit.inventory.meta.components.EquippableComponent;
import org.bukkit.inventory.meta.components.FoodComponent;
import org.bukkit.inventory.meta.components.JukeboxPlayableComponent;
import org.bukkit.inventory.meta.components.ToolComponent;
import org.bukkit.inventory.meta.components.UseCooldownComponent;
import org.bukkit.persistence.PersistentDataContainer;

/**
 * {@link ItemMeta} над копией компонентов стопки (как {@code CraftMetaItem}):
 * изменения попадают в предмет через {@code ItemStack.setItemMeta}. Настоящий
 * класс, а не прокси: компилятор следит, чтобы ни один метод не остался
 * заглушкой. Виды меты по материалу — в {@link ItemKinds}.
 */
@SuppressWarnings("deprecation")
@DelegateDeserialization(ItemMetaSerialization.class)
class ItemMetaImpl implements ItemMeta, Damageable, Repairable, BlockDataMeta {
    final StackImpl.Data data;
    /** Тип стопки, для которой создана мета. */
    final Material type;

    ItemMetaImpl(Material type, StackImpl.Data data) {
        this.type = type;
        this.data = data;
    }

    // ---------------------------------------------------------------- общее

    /** Переносит в {@link #data} то, что вид меты держит отдельно (профиль головы). */
    void flush() {
    }

    static String legacy(Component c) {
        return c == null ? "" : LegacyComponentSerializer.legacySection().serialize(c);
    }

    static Component fromLegacy(String s) {
        return s == null || s.isEmpty() ? null : LegacyComponentSerializer.legacySection().deserialize(s);
    }

    private static BaseComponent[] bungee(Component c) {
        return c == null ? new BaseComponent[0]
                : net.md_5.bungee.chat.ComponentSerializer.parse(GsonComponentSerializer.gson().serialize(c));
    }

    private static Component unbungee(BaseComponent[] parts) {
        return parts == null || parts.length == 0 ? null
                : GsonComponentSerializer.gson().deserialize(net.md_5.bungee.chat.ComponentSerializer.toString(parts));
    }

    final boolean has(String key) {
        return data.extra.has(key);
    }

    final JsonElement get(String key) {
        return data.extra.get(key);
    }

    final void set(String key, Object value) {
        if (value == null) {
            data.extra.remove(key);
        } else if (value instanceof JsonElement json) {
            data.extra.add(key, json);
        } else if (value instanceof Number number) {
            data.extra.addProperty(key, number);
        } else if (value instanceof Boolean flag) {
            data.extra.addProperty(key, flag);
        } else {
            data.extra.addProperty(key, value.toString());
        }
    }

    private void require(boolean present, String what) {
        Preconditions.checkState(present, "We don't have %s! Check has%s first!", what, what);
    }

    // ---------------------------------------------------------------- имена и описание

    @Override public boolean hasCustomName() { return data.name != null; }
    @Override public Component customName() { return data.name; }
    @Override public void customName(Component name) { data.name = name; }
    @Override public boolean hasDisplayName() { return data.name != null; }
    @Override public Component displayName() { return data.name; }
    @Override public void displayName(Component name) { data.name = name; }
    @Override public String getDisplayName() { return legacy(data.name); }
    @Override public void setDisplayName(String name) { data.name = fromLegacy(name); }
    @Override public BaseComponent[] getDisplayNameComponent() { return bungee(data.name); }
    @Override public void setDisplayNameComponent(BaseComponent[] c) { data.name = unbungee(c); }
    @Override public boolean hasItemName() { return data.itemName != null; }
    @Override public Component itemName() { return data.itemName; }
    @Override public void itemName(Component name) { data.itemName = name; }
    @Override public String getItemName() { return legacy(data.itemName); }
    @Override public void setItemName(String name) { data.itemName = fromLegacy(name); }
    @Override public boolean hasLocalizedName() { return false; }
    @Override public String getLocalizedName() { return getDisplayName(); }
    @Override public void setLocalizedName(String name) { }

    @Override public boolean hasLore() { return !data.lore.isEmpty(); }
    @Override public List<Component> lore() { return data.lore.isEmpty() ? null : new ArrayList<>(data.lore); }

    @Override public void lore(List<? extends Component> lore) {
        Preconditions.checkArgument(lore == null || lore.size() <= 256, "lore cannot have more than 256 lines");
        data.lore = lore == null ? new ArrayList<>() : new ArrayList<>(lore.stream()
                .map(l -> Objects.requireNonNull(l, "lore contains null entry")).map(Component.class::cast).toList());
    }

    @Override public List<String> getLore() {
        return data.lore.isEmpty() ? null : new ArrayList<>(data.lore.stream().map(ItemMetaImpl::legacy).toList());
    }

    @Override public void setLore(List<String> lore) {
        Preconditions.checkArgument(lore == null || lore.size() <= 256, "lore cannot have more than 256 lines");
        data.lore = new ArrayList<>();
        if (lore != null) {
            lore.forEach(l -> data.lore.add(l == null || l.isEmpty() ? Component.empty() : fromLegacy(l)));
        }
    }

    @Override public List<BaseComponent[]> getLoreComponents() {
        return data.lore.isEmpty() ? null : new ArrayList<>(data.lore.stream().map(ItemMetaImpl::bungee).toList());
    }

    @Override public void setLoreComponents(List<BaseComponent[]> lore) {
        data.lore = new ArrayList<>();
        if (lore != null) {
            lore.forEach(l -> data.lore.add(l == null || l.length == 0 ? Component.empty() : unbungee(l)));
        }
    }

    // ---------------------------------------------------------------- модель

    @Override public boolean hasCustomModelData() {
        JsonElement v = get("custom_model_data");
        return v != null && (v.isJsonPrimitive() || v.getAsJsonObject().has("floats")
                && !v.getAsJsonObject().getAsJsonArray("floats").isEmpty());
    }

    /** Paper бросает без значения; здесь 0 — старые плагины читают без проверки. */
    @Override public int getCustomModelData() {
        if (!hasCustomModelData()) {
            return 0;
        }
        return (int) getCustomModelDataComponent().getFloats().get(0).floatValue();
    }

    @Override public void setCustomModelData(Integer value) { set("custom_model_data", value); }
    @Override public boolean hasCustomModelDataComponent() { return has("custom_model_data"); }

    @Override public CustomModelDataComponent getCustomModelDataComponent() {
        ItemMetaParts.ModelData out = ItemMetaParts.ModelData.of(get("custom_model_data"));
        out.changed = () -> setCustomModelDataComponent(out);
        return out;
    }

    @Override public void setCustomModelDataComponent(CustomModelDataComponent component) {
        if (component == null) {
            data.extra.remove("custom_model_data");
            return;
        }
        ItemMetaParts.ModelData own = component instanceof ItemMetaParts.ModelData m ? m
                : ItemMetaParts.ModelData.deserialize(component.serialize());
        data.extra.add("custom_model_data", StackImpl.Data.modelDataJson(own.json.deepCopy()));
    }

    // ---------------------------------------------------------------- чары

    @Override public boolean hasEnchantable() { return has("enchantable"); }

    @Override public int getEnchantable() {
        require(hasEnchantable(), "Enchantable");
        return get("enchantable").getAsInt();
    }

    @Override public void setEnchantable(Integer value) {
        Preconditions.checkArgument(value == null || value > 0, "enchantable must be positive");
        set("enchantable", value);
    }

    @Override public boolean hasEnchants() { return !data.enchants.isEmpty(); }

    @Override public boolean hasEnchant(Enchantment e) {
        Preconditions.checkArgument(e != null, "Enchantment cannot be null");
        return data.enchants.containsKey(e);
    }

    @Override public int getEnchantLevel(Enchantment e) {
        Preconditions.checkArgument(e != null, "Enchantment cannot be null");
        return data.enchants.getOrDefault(e, 0);
    }

    @Override public Map<Enchantment, Integer> getEnchants() {
        return java.util.Collections.unmodifiableMap(new LinkedHashMap<>(data.enchants));
    }

    @Override public boolean addEnchant(Enchantment e, int level, boolean ignoreLevelRestriction) {
        Preconditions.checkArgument(e != null, "Enchantment cannot be null");
        if (!ignoreLevelRestriction && (level < e.getStartLevel() || level > e.getMaxLevel())) {
            return false;
        }
        Integer old = data.enchants.put(e, level);
        return old == null || old != level;
    }

    @Override public boolean removeEnchant(Enchantment e) {
        Preconditions.checkArgument(e != null, "Enchantment cannot be null");
        return data.enchants.remove(e) != null;
    }

    @Override public void removeEnchantments() { data.enchants.clear(); }

    @Override public boolean hasConflictingEnchant(Enchantment e) {
        return data.enchants.keySet().stream().anyMatch(other -> other.conflictsWith(e));
    }

    // ---------------------------------------------------------------- флаги и подсказка

    /** Какие компоненты скрывает флаг ({@code CraftMetaItem.ITEM_FLAG_EQUIVALENTS}). */
    static List<String> hidden(ItemFlag flag) {
        List<String> names = switch (flag) {
            case HIDE_ATTRIBUTES -> List.of("attribute_modifiers");
            case HIDE_ENCHANTS -> List.of("enchantments");
            case HIDE_STORED_ENCHANTS -> List.of("stored_enchantments");
            case HIDE_UNBREAKABLE -> List.of("unbreakable");
            case HIDE_DYE -> List.of("dyed_color");
            case HIDE_ARMOR_TRIM -> List.of("trim");
            case HIDE_PLACED_ON -> List.of("can_place_on");
            case HIDE_DESTROYS -> List.of("can_break");
            case HIDE_ADDITIONAL_TOOLTIP -> List.of("banner_patterns", "bees", "block_entity_data", "block_state",
                    "bundle_contents", "charged_projectiles", "container", "container_loot", "firework_explosion",
                    "fireworks", "instrument", "jukebox_playable", "map_id", "painting/variant", "pot_decorations",
                    "potion_contents", "tropical_fish/pattern", "written_book_content");
        };
        return names.stream().map(n -> "minecraft:" + n).toList();
    }

    private Set<String> hiddenComponents() {
        Set<String> out = new LinkedHashSet<>();
        if (has("hidden_components")) {
            get("hidden_components").getAsJsonArray().forEach(e -> out.add(e.getAsString()));
        }
        return out;
    }

    private void hiddenComponents(Set<String> values) {
        if (values.isEmpty()) {
            data.extra.remove("hidden_components");
            return;
        }
        JsonArray out = new JsonArray();
        values.forEach(out::add);
        data.extra.add("hidden_components", out);
    }

    @Override public void addItemFlags(ItemFlag... flags) {
        Set<String> set = hiddenComponents();
        for (ItemFlag flag : flags) {
            set.addAll(hidden(flag));
        }
        hiddenComponents(set);
    }

    @Override public void removeItemFlags(ItemFlag... flags) {
        Set<String> set = hiddenComponents();
        for (ItemFlag flag : flags) {
            if (set.containsAll(hidden(flag))) {
                set.removeAll(hidden(flag));
            }
        }
        hiddenComponents(set);
    }

    @Override public Set<ItemFlag> getItemFlags() {
        Set<ItemFlag> out = EnumSet.noneOf(ItemFlag.class);
        for (ItemFlag flag : ItemFlag.values()) {
            if (hasItemFlag(flag)) {
                out.add(flag);
            }
        }
        return out;
    }

    @Override public boolean hasItemFlag(ItemFlag flag) {
        return hiddenComponents().containsAll(hidden(flag));
    }

    @Override public boolean isHideTooltip() { return data.hideTooltip; }
    @Override public void setHideTooltip(boolean hide) { data.hideTooltip = hide; }

    private static NamespacedKey key(String s) {
        return s == null ? null : NamespacedKey.fromString(s);
    }

    @Override public boolean hasTooltipStyle() { return data.tooltipStyle != null; }
    @Override public NamespacedKey getTooltipStyle() { return key(data.tooltipStyle); }
    @Override public void setTooltipStyle(NamespacedKey k) { data.tooltipStyle = k == null ? null : k.toString(); }
    @Override public boolean hasItemModel() { return data.itemModel != null; }
    @Override public NamespacedKey getItemModel() { return key(data.itemModel); }
    @Override public void setItemModel(NamespacedKey k) { data.itemModel = k == null ? null : k.toString(); }
    @Override public boolean isUnbreakable() { return data.unbreakable; }
    @Override public void setUnbreakable(boolean value) { data.unbreakable = value; }
    @Override public boolean hasEnchantmentGlintOverride() { return data.glintOverride != null; }

    @Override public Boolean getEnchantmentGlintOverride() {
        require(hasEnchantmentGlintOverride(), "EnchantmentGlintOverride");
        return data.glintOverride;
    }

    @Override public void setEnchantmentGlintOverride(Boolean value) { data.glintOverride = value; }
    @Override public boolean isGlider() { return has("glider"); }
    @Override public void setGlider(boolean value) { set("glider", value ? Boolean.TRUE : null); }

    // ---------------------------------------------------------------- стойкость к урону

    private static final String FIRE = "#minecraft:is_fire";

    @Override public boolean isFireResistant() {
        return has("damage_resistant") && get("damage_resistant").isJsonPrimitive()
                && get("damage_resistant").getAsString().equals(FIRE);
    }

    @Override public void setFireResistant(boolean value) {
        if (value) {
            set("damage_resistant", FIRE);
        } else if (isFireResistant()) {
            data.extra.remove("damage_resistant");
        }
    }

    @Override public boolean hasDamageResistant() { return has("damage_resistant"); }

    @Override public Tag<DamageType> getDamageResistant() {
        JsonElement v = get("damage_resistant");
        if (v == null || !v.isJsonPrimitive() || !v.getAsString().startsWith("#")) {
            return null;
        }
        return org.bukkit.Bukkit.getTag("damage_types", key(v.getAsString().substring(1)), DamageType.class);
    }

    @Override public void setDamageResistant(Tag<DamageType> tag) {
        set("damage_resistant", tag == null ? null : "#" + tag.getKey());
    }

    @Override public RegistryKeySet<DamageType> getDamageResistantTypes() {
        JsonElement v = get("damage_resistant");
        if (v == null) {
            return null;
        }
        if (v.isJsonPrimitive() && v.getAsString().startsWith("#")) {
            return Registry.DAMAGE_TYPE.getTag(TagKey.create(RegistryKey.DAMAGE_TYPE, v.getAsString().substring(1)));
        }
        List<io.papermc.paper.registry.TypedKey<DamageType>> keys = new ArrayList<>();
        for (JsonElement e : v.isJsonArray() ? v.getAsJsonArray() : singleton(v)) {
            keys.add(io.papermc.paper.registry.TypedKey.create(RegistryKey.DAMAGE_TYPE,
                    net.kyori.adventure.key.Key.key(e.getAsString())));
        }
        return RegistrySet.keySet(RegistryKey.DAMAGE_TYPE, keys);
    }

    private static JsonArray singleton(JsonElement e) {
        JsonArray a = new JsonArray();
        a.add(e);
        return a;
    }

    @Override public void setDamageResistantTypes(RegistryKeySet<DamageType> types) {
        if (types == null) {
            data.extra.remove("damage_resistant");
        } else if (types instanceof io.papermc.paper.registry.tag.Tag<DamageType> tag) {
            set("damage_resistant", "#" + tag.tagKey().key().asString());
        } else {
            JsonArray out = new JsonArray();
            types.values().forEach(k -> out.add(k.key().asString()));
            data.extra.add("damage_resistant", out);
        }
    }

    // ---------------------------------------------------------------- стопка, редкость

    @Override public boolean hasMaxStackSize() { return has("max_stack_size"); }

    @Override public int getMaxStackSize() {
        require(hasMaxStackSize(), "MaxStackSize");
        return get("max_stack_size").getAsInt();
    }

    @Override public void setMaxStackSize(Integer max) {
        Preconditions.checkArgument(max == null || max >= 1 && max <= 99, "max must be between 1 and 99");
        set("max_stack_size", max);
    }

    @Override public boolean hasRarity() { return has("rarity"); }

    @Override public ItemRarity getRarity() {
        require(hasRarity(), "Rarity");
        return ItemRarity.valueOf(get("rarity").getAsString().toUpperCase(java.util.Locale.ROOT));
    }

    @Override public void setRarity(ItemRarity rarity) {
        set("rarity", rarity == null ? null : rarity.name().toLowerCase(java.util.Locale.ROOT));
    }

    @Override public boolean hasUseRemainder() { return has("use_remainder"); }
    @Override public ItemStack getUseRemainder() { return ItemWire.nested(get("use_remainder")); }

    @Override public void setUseRemainder(ItemStack stack) {
        Preconditions.checkArgument(stack == null || !stack.isEmpty(), "Item cannot be empty");
        set("use_remainder", stack == null ? null : ItemWire.nested(stack));
    }

    // ---------------------------------------------------------------- компоненты

    private JsonObject part(String key, JsonObject fallback) {
        return has(key) ? get(key).getAsJsonObject().deepCopy() : fallback;
    }

    /** Компонент плагина в наш вид: чужую реализацию читаем через {@code serialize()}. */
    private static <T extends ItemMetaParts.Part> void setPart(StackImpl.Data data, String key,
            Object component, Class<T> own, java.util.function.Function<Map<String, Object>, T> read) {
        if (component == null) {
            data.extra.remove(key);
            return;
        }
        T part = own.isInstance(component) ? own.cast(component) : read.apply(
                ((org.bukkit.configuration.serialization.ConfigurationSerializable) component).serialize());
        data.extra.add(key, part.json.deepCopy());
    }

    @Override public boolean hasUseCooldown() { return has("use_cooldown"); }

    @Override public UseCooldownComponent getUseCooldown() {
        return new ItemMetaParts.UseCooldown(part("use_cooldown", ItemMetaParts.UseCooldown.empty()));
    }

    @Override public void setUseCooldown(UseCooldownComponent c) {
        setPart(data, "use_cooldown", c, ItemMetaParts.UseCooldown.class, ItemMetaParts.UseCooldown::deserialize);
    }

    @Override public boolean hasFood() { return has("food"); }

    @Override public FoodComponent getFood() {
        return new ItemMetaParts.Food(part("food", ItemMetaParts.Food.empty()));
    }

    @Override public void setFood(FoodComponent c) {
        setPart(data, "food", c, ItemMetaParts.Food.class, ItemMetaParts.Food::deserialize);
    }

    @Override public boolean hasTool() { return has("tool"); }

    @Override public ToolComponent getTool() {
        return new ItemMetaParts.ToolPart(part("tool", ItemMetaParts.ToolPart.empty()));
    }

    @Override public void setTool(ToolComponent c) {
        setPart(data, "tool", c, ItemMetaParts.ToolPart.class, ItemMetaParts.ToolPart::deserialize);
    }

    @Override public boolean hasEquippable() { return has("equippable"); }

    @Override public EquippableComponent getEquippable() {
        return new ItemMetaParts.Equippable(part("equippable", ItemMetaParts.Equippable.empty()));
    }

    @Override public void setEquippable(EquippableComponent c) {
        setPart(data, "equippable", c, ItemMetaParts.Equippable.class, ItemMetaParts.Equippable::deserialize);
    }

    @Override public boolean hasJukeboxPlayable() { return has("jukebox_playable"); }

    @Override public JukeboxPlayableComponent getJukeboxPlayable() {
        return ItemMetaParts.Jukebox.of(has("jukebox_playable") ? get("jukebox_playable").getAsString()
                : "minecraft:13");
    }

    @Override public void setJukeboxPlayable(JukeboxPlayableComponent c) {
        set("jukebox_playable", c == null ? null : c.getSongKey().toString());
    }

    // ---------------------------------------------------------------- атрибуты

    private static String operationName(AttributeModifier.Operation op) {
        return switch (op) {
            case ADD_NUMBER -> "add_value";
            case ADD_SCALAR -> "add_multiplied_base";
            case MULTIPLY_SCALAR_1 -> "add_multiplied_total";
        };
    }

    static AttributeModifier modifier(StackImpl.Data.AttrData stored) {
        AttributeModifier.Operation operation = switch (stored.operation()) {
            case "add_multiplied_base" -> AttributeModifier.Operation.ADD_SCALAR;
            case "add_multiplied_total" -> AttributeModifier.Operation.MULTIPLY_SCALAR_1;
            default -> AttributeModifier.Operation.ADD_NUMBER;
        };
        EquipmentSlotGroup group = stored.slot() == null ? null : EquipmentSlotGroup.getByName(stored.slot());
        if (group == null) {
            group = EquipmentSlotGroup.ANY;
        }
        NamespacedKey k = NamespacedKey.fromString(stored.id());
        if (k == null) {
            k = NamespacedKey.minecraft(stored.id().toLowerCase(java.util.Locale.ROOT)
                    .replaceAll("[^a-z0-9/._-]", "_"));
        }
        return new AttributeModifier(k, stored.amount(), operation, group);
    }

    private static StackImpl.Data.AttrData attrData(Attribute attribute, AttributeModifier modifier) {
        return new StackImpl.Data.AttrData(attribute.getKey().toString(), modifier.getKey().toString(),
                modifier.getAmount(), operationName(modifier.getOperation()),
                modifier.getSlotGroup().toString().toLowerCase(java.util.Locale.ROOT));
    }

    private static Attribute attribute(String k) {
        NamespacedKey name = NamespacedKey.fromString(k);
        return name == null ? null : Registry.ATTRIBUTE.get(name);
    }

    private Multimap<Attribute, AttributeModifier> modifiers(java.util.function.Predicate<AttributeModifier> filter) {
        Multimap<Attribute, AttributeModifier> out = LinkedHashMultimap.create();
        for (StackImpl.Data.AttrData stored : data.attributeModifiers) {
            Attribute attribute = attribute(stored.attribute());
            AttributeModifier modifier = modifier(stored);
            if (attribute != null && filter.test(modifier)) {
                out.put(attribute, modifier);
            }
        }
        return out;
    }

    @Override public boolean hasAttributeModifiers() { return !data.attributeModifiers.isEmpty(); }

    @Override public Multimap<Attribute, AttributeModifier> getAttributeModifiers() {
        return hasAttributeModifiers() ? ImmutableMultimap.copyOf(modifiers(m -> true)) : null;
    }

    @Override public Multimap<Attribute, AttributeModifier> getAttributeModifiers(EquipmentSlot slot) {
        return modifiers(m -> m.getSlotGroup().test(slot));
    }

    @Override public Collection<AttributeModifier> getAttributeModifiers(Attribute attribute) {
        Preconditions.checkArgument(attribute != null, "Attribute cannot be null");
        Collection<AttributeModifier> out = modifiers(m -> true).get(attribute);
        return out.isEmpty() ? null : List.copyOf(out);
    }

    @Override public boolean addAttributeModifier(Attribute attribute, AttributeModifier modifier) {
        Preconditions.checkArgument(attribute != null, "Attribute cannot be null");
        Preconditions.checkArgument(modifier != null, "AttributeModifier cannot be null");
        String a = attribute.getKey().toString(), id = modifier.getKey().toString();
        Preconditions.checkArgument(data.attributeModifiers.stream()
                        .noneMatch(s -> s.attribute().equals(a) && s.id().equals(id)),
                "Cannot register AttributeModifier. Modifier is already applied! %s", modifier);
        return data.attributeModifiers.add(attrData(attribute, modifier));
    }

    @Override public void setAttributeModifiers(Multimap<Attribute, AttributeModifier> values) {
        data.attributeModifiers.clear();
        if (values != null) {
            values.entries().forEach(e -> {
                if (e.getKey() != null && e.getValue() != null) {
                    data.attributeModifiers.add(attrData(e.getKey(), e.getValue()));
                }
            });
        }
    }

    @Override public boolean removeAttributeModifier(Attribute attribute) {
        Preconditions.checkArgument(attribute != null, "Attribute cannot be null");
        return data.attributeModifiers.removeIf(s -> s.attribute().equals(attribute.getKey().toString()));
    }

    @Override public boolean removeAttributeModifier(EquipmentSlot slot) {
        return data.attributeModifiers.removeIf(s -> modifier(s).getSlotGroup().test(slot));
    }

    @Override public boolean removeAttributeModifier(Attribute attribute, AttributeModifier modifier) {
        Preconditions.checkArgument(attribute != null, "Attribute cannot be null");
        Preconditions.checkArgument(modifier != null, "AttributeModifier cannot be null");
        String a = attribute.getKey().toString(), id = modifier.getKey().toString();
        return data.attributeModifiers.removeIf(s -> s.attribute().equals(a) && s.id().equals(id));
    }

    // ---------------------------------------------------------------- приключение

    /** Блоки всех условий: ключ или {@code #тег}. */
    private Set<String> blocks(String key) {
        Set<String> out = new LinkedHashSet<>();
        JsonElement list = get(key);
        if (list == null) {
            return out;
        }
        for (JsonElement entry : list.isJsonArray() ? list.getAsJsonArray() : singleton(list)) {
            JsonElement blocks = entry.getAsJsonObject().get("blocks");
            if (blocks == null) {
                continue;
            }
            for (JsonElement b : blocks.isJsonArray() ? blocks.getAsJsonArray() : singleton(blocks)) {
                out.add(b.getAsString());
            }
        }
        return out;
    }

    private void blocks(String key, Collection<String> values) {
        if (values == null || values.isEmpty()) {
            data.extra.remove(key);
            return;
        }
        JsonArray predicates = new JsonArray();
        JsonArray plain = new JsonArray();
        for (String value : values) {
            if (value.startsWith("#")) {
                JsonObject p = new JsonObject();
                p.addProperty("blocks", value);
                predicates.add(p);
            } else {
                plain.add(value);
            }
        }
        if (!plain.isEmpty()) {
            JsonObject p = new JsonObject();
            p.add("blocks", plain.size() == 1 ? plain.get(0) : plain);
            predicates.add(p);
        }
        data.extra.add(key, predicates);
    }

    private Set<Material> materials(String key) {
        Set<Material> out = EnumSet.noneOf(Material.class);
        for (String name : blocks(key)) {
            Material m = name.startsWith("#") ? null : Material.matchMaterial(name);
            if (m != null) {
                out.add(m);
            }
        }
        return out;
    }

    private Set<Namespaced> namespaced(String key) {
        Set<Namespaced> out = new LinkedHashSet<>();
        for (String name : blocks(key)) {
            NamespacedKey k = NamespacedKey.fromString(name.startsWith("#") ? name.substring(1) : name);
            if (k != null) {
                out.add(name.startsWith("#") ? new NamespacedTag(k.getNamespace(), k.getKey()) : k);
            }
        }
        return out;
    }

    private static List<String> spell(Collection<Namespaced> keys) {
        return keys == null ? List.of() : keys.stream()
                .map(k -> (k instanceof NamespacedTag ? "#" : "") + k.getNamespace() + ":" + k.getKey()).toList();
    }

    private static List<String> spellMaterials(Set<Material> values) {
        return values == null ? List.of() : values.stream().map(m -> m.getKey().toString()).toList();
    }

    @Override public Set<Material> getCanDestroy() { return materials("can_break"); }
    @Override public void setCanDestroy(Set<Material> v) { blocks("can_break", spellMaterials(v)); }
    @Override public Set<Material> getCanPlaceOn() { return materials("can_place_on"); }
    @Override public void setCanPlaceOn(Set<Material> v) { blocks("can_place_on", spellMaterials(v)); }
    @Override public Set<Namespaced> getDestroyableKeys() { return namespaced("can_break"); }
    @Override public void setDestroyableKeys(Collection<Namespaced> v) { blocks("can_break", spell(v)); }
    @Override public Set<Namespaced> getPlaceableKeys() { return namespaced("can_place_on"); }
    @Override public void setPlaceableKeys(Collection<Namespaced> v) { blocks("can_place_on", spell(v)); }
    @Override public boolean hasPlaceableKeys() { return has("can_place_on"); }
    @Override public boolean hasDestroyableKeys() { return has("can_break"); }

    // ---------------------------------------------------------------- износ и ремонт

    @Override public boolean hasDamage() { return data.damage > 0; }
    @Override public int getDamage() { return data.damage; }

    @Override public void setDamage(int damage) {
        Preconditions.checkArgument(damage >= 0, "Damage cannot be negative");
        data.damage = damage;
    }

    @Override public boolean hasDamageValue() { return hasDamage(); }
    @Override public void resetDamage() { data.damage = 0; }
    @Override public boolean hasMaxDamage() { return has("max_damage"); }

    @Override public int getMaxDamage() {
        require(hasMaxDamage(), "MaxDamage");
        return get("max_damage").getAsInt();
    }

    @Override public void setMaxDamage(Integer max) {
        Preconditions.checkArgument(max == null || max > 0, "maxDamage must be positive");
        set("max_damage", max);
    }

    @Override public boolean hasRepairCost() { return getRepairCost() > 0; }
    @Override public int getRepairCost() { return has("repair_cost") ? get("repair_cost").getAsInt() : 0; }
    @Override public void setRepairCost(int cost) { set("repair_cost", cost <= 0 ? null : cost); }

    // ---------------------------------------------------------------- состояние блока

    @Override public boolean hasBlockData() { return has("block_state"); }

    @Override public BlockData getBlockData(Material material) {
        StringBuilder states = new StringBuilder();
        if (hasBlockData()) {
            get("block_state").getAsJsonObject().entrySet().forEach(e -> states.append(states.isEmpty() ? "" : ",")
                    .append(e.getKey()).append('=').append(e.getValue().getAsString()));
        }
        return states.isEmpty() ? material.createBlockData() : material.createBlockData("[" + states + "]");
    }

    @Override public void setBlockData(BlockData blockData) {
        if (blockData == null) {
            data.extra.remove("block_state");
            return;
        }
        String text = blockData.getAsString();
        int open = text.indexOf('[');
        JsonObject states = new JsonObject();
        if (open >= 0) {
            for (String pair : text.substring(open + 1, text.length() - 1).split(",")) {
                int eq = pair.indexOf('=');
                states.addProperty(pair.substring(0, eq), pair.substring(eq + 1));
            }
        }
        set("block_state", states.size() == 0 ? null : states);
    }

    // ---------------------------------------------------------------- прочее

    @Override public PersistentDataContainer getPersistentDataContainer() {
        if (!(data.custom.get(StackImpl.PDC) instanceof Map<?, ?>)) {
            data.custom.put(StackImpl.PDC, new LinkedHashMap<String, Object>());
        }
        @SuppressWarnings("unchecked")
        Map<String, Object> tags = (Map<String, Object>) data.custom.get(StackImpl.PDC);
        return new PdcImpl(tags).api;
    }

    @Override public org.bukkit.inventory.meta.tags.CustomItemTagContainer getCustomTagContainer() {
        return new CustomTags(getPersistentDataContainer());
    }

    @Override public String getAsString() { return ItemWire.write(data).toString(); }

    @Override public String getAsComponentString() {
        StringBuilder out = new StringBuilder("[");
        ItemWire.entries(ItemWire.write(data)).forEach((key, tag) -> {
            if (out.length() > 1) {
                out.append(',');
            }
            out.append(key);
            if (!key.startsWith("!")) {
                out.append('=').append(ItemWire.snbt(tag));
            }
        });
        return out.append(']').toString();
    }

    @Override public void setVersion(int version) { }

    /** Значение {@code meta-type} в YAML. */
    String metaType() {
        return "UNSPECIFIC";
    }

    @Override public Map<String, Object> serialize() {
        return ItemMetaSerialization.serialize(this);
    }

    /** Поля своего вида меты. */
    void serializeKind(Map<String, Object> out) {
    }

    /** Обратно к {@link #serializeKind}. */
    void deserializeKind(Map<String, Object> map) {
    }

    @Override public ItemMetaImpl clone() {
        flush();
        return ItemKinds.create(type, data.copy());
    }

    @Override public boolean equals(Object o) {
        if (!(o instanceof ItemMetaImpl other)) {
            return false;
        }
        flush();
        other.flush();
        return other.data.equals(data);
    }

    @Override public int hashCode() {
        flush();
        return data.hashCode();
    }

    @Override public String toString() {
        return metaType() + "_META:" + data;
    }

    static String plain(Component c) {
        return PlainTextComponentSerializer.plainText().serialize(c);
    }
}
