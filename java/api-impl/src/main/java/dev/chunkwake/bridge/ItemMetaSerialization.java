package dev.chunkwake.bridge;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.minecraft.nbt.CompoundTag;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.configuration.ConfigurationSection;
import org.bukkit.configuration.serialization.ConfigurationSerializable;
import org.bukkit.configuration.serialization.ConfigurationSerialization;
import org.bukkit.configuration.serialization.SerializableAs;
import org.bukkit.inventory.ItemFlag;
import org.bukkit.inventory.ItemStack;

/**
 * {@code ItemMeta} в {@code ConfigurationSerializable} с ключами
 * {@code CraftMetaItem}: YAML плагинов, записанный на Paper, читается здесь и
 * наоборот. То, у чего своего ключа нет, лежит в {@code components} (SNBT).
 */
@SerializableAs("ItemMeta")
@SuppressWarnings("deprecation")
public final class ItemMetaSerialization implements ConfigurationSerializable {
    private ItemMetaSerialization() {
    }

    static {
        register();
    }

    /** Имена {@code ==:} в YAML; вызывать до первой загрузки конфигов плагинами. */
    static void register() {
        ConfigurationSerialization.registerClass(ItemMetaSerialization.class);
        for (Class<? extends ConfigurationSerializable> type : List.of(ItemMetaParts.Food.class,
                ItemMetaParts.ToolPart.class, ItemMetaParts.Rule.class, ItemMetaParts.Equippable.class,
                ItemMetaParts.Jukebox.class, ItemMetaParts.UseCooldown.class, ItemMetaParts.ModelData.class)) {
            ConfigurationSerialization.registerClass(type);
        }
        ConfigurationSerialization.registerClass(ProfileImpl.class);
    }

    @Override
    public Map<String, Object> serialize() {
        return Map.of();
    }

    /** Ключи {@link StackImpl.Data#extra}, у которых есть свой ключ YAML. */
    private static final Set<String> NAMED = Set.of("custom_model_data", "enchantable", "repair_cost",
            "damage_resistant", "max_stack_size", "max_damage", "rarity", "glider", "use_remainder",
            "use_cooldown", "food", "tool", "equippable", "jukebox_playable", "hidden_components");

    /** Компоненты, которые виды меты пишут сами. */
    private static final Set<String> BY_KIND = Set.of("profile", "note_block_sound", "potion_name",
            "suspicious_stew_effects", "recipes", "firework_explosion", "base_color", "bundle", "charged",
            "ominous_bottle_amplifier");

    static Map<String, Object> serialize(ItemMetaImpl meta) {
        meta.flush();
        StackImpl.Data data = meta.data;
        Map<String, Object> out = new LinkedHashMap<>();
        out.put("meta-type", meta.metaType());
        if (data.name != null) {
            out.put("display-name", json(data.name));
        }
        if (data.itemName != null) {
            out.put("item-name", json(data.itemName));
        }
        if (!data.lore.isEmpty()) {
            out.put("lore", new ArrayList<>(data.lore.stream().map(ItemMetaSerialization::json).toList()));
        }
        if (meta.hasCustomModelDataComponent()) {
            out.put("custom-model-data", meta.getCustomModelDataComponent());
        }
        if (meta.hasEnchantable()) {
            out.put("enchantable", meta.getEnchantable());
        }
        if (!data.enchants.isEmpty()) {
            Map<String, Object> levels = new LinkedHashMap<>();
            data.enchants.forEach((e, level) -> levels.put(e.getKey().toString(), level));
            out.put("enchants", levels);
        }
        if (meta.hasAttributeModifiers()) {
            Map<String, Object> modifiers = new LinkedHashMap<>();
            meta.getAttributeModifiers().asMap().forEach((attribute, list) ->
                    modifiers.put(attribute.getKey().toString(), new ArrayList<>(list)));
            out.put("attribute-modifiers", modifiers);
        }
        if (meta.hasRepairCost()) {
            out.put("repair-cost", meta.getRepairCost());
        }
        if (!meta.getItemFlags().isEmpty()) {
            out.put("ItemFlags", new ArrayList<>(meta.getItemFlags().stream().map(Enum::name).toList()));
        }
        if (data.hideTooltip) {
            out.put("hide-tooltip", true);
        }
        if (data.tooltipStyle != null) {
            out.put("tool-tip-style", data.tooltipStyle);
        }
        if (data.itemModel != null) {
            out.put("item-model", data.itemModel);
        }
        if (data.unbreakable) {
            out.put("Unbreakable", true);
        }
        if (data.glintOverride != null) {
            out.put("enchantment-glint-override", data.glintOverride);
        }
        if (meta.isGlider()) {
            out.put("glider", true);
        }
        if (meta.has("damage_resistant")) {
            JsonElement v = meta.get("damage_resistant");
            if (v.isJsonPrimitive()) {
                out.put("damage-resistant", v.getAsString());
            } else {
                out.put("damage-resistant", strings(v));
            }
        }
        if (meta.hasMaxStackSize()) {
            out.put("max-stack-size", meta.getMaxStackSize());
        }
        if (meta.hasRarity()) {
            out.put("rarity", meta.getRarity().name());
        }
        if (meta.hasUseRemainder()) {
            out.put("use-remainder", meta.getUseRemainder());
        }
        if (meta.hasUseCooldown()) {
            out.put("use-cooldown", meta.getUseCooldown());
        }
        if (meta.hasFood()) {
            out.put("food", meta.getFood());
        }
        if (meta.hasTool()) {
            out.put("tool", meta.getTool());
        }
        if (meta.hasEquippable()) {
            out.put("equippable", meta.getEquippable());
        }
        if (meta.hasJukeboxPlayable()) {
            out.put("jukebox-playable", meta.getJukeboxPlayable());
        }
        if (data.damage > 0) {
            out.put("Damage", data.damage);
        }
        if (meta.hasMaxDamage()) {
            out.put("max-damage", meta.getMaxDamage());
        }
        meta.serializeKind(out);
        if (data.custom.get(StackImpl.PDC) instanceof Map<?, ?> pdc && !pdc.isEmpty()) {
            @SuppressWarnings("unchecked")
            CompoundTag tag = ItemNbtCodec.mapToCompound((Map<String, Object>) pdc);
            Map<String, Object> values = new LinkedHashMap<>();
            ItemWire.entries(tag).forEach((k, v) -> values.put(k, ItemWire.snbt(v)));
            out.put(StackImpl.PDC, values);
        }
        Map<String, Object> custom = new LinkedHashMap<>(data.customOut());
        custom.remove(StackImpl.PDC);
        if (!custom.isEmpty()) {
            out.put("custom", ItemNbtCodec.mapToCompound(custom).toString());
        }
        StackImpl.Data rest = new StackImpl.Data();
        data.extra.entrySet().forEach(e -> {
            if (!NAMED.contains(e.getKey()) && !BY_KIND.contains(e.getKey())
                    && !e.getKey().equals(ItemWire.INTERN)) {
                rest.extra.add(e.getKey(), e.getValue());
            }
        });
        CompoundTag components = ItemWire.write(rest);
        if (!components.keySet().isEmpty()) {
            out.put("components", components.toString());
        }
        return out;
    }

    private static List<String> strings(JsonElement array) {
        List<String> out = new ArrayList<>();
        array.getAsJsonArray().forEach(e -> out.add(e.getAsString()));
        return out;
    }

    private static String json(Component c) {
        return GsonComponentSerializer.gson().serialize(c);
    }

    /** Новые конфиги держат JSON, старые — текст с {@code §}. */
    private static Component component(Object value) {
        String text = String.valueOf(value);
        if (text.startsWith("{") || text.startsWith("\"") || text.startsWith("[")) {
            try {
                return GsonComponentSerializer.gson().deserialize(text);
            } catch (RuntimeException e) {
                return net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection()
                        .deserialize(text);
            }
        }
        return net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(text);
    }

    static String enchantmentKey(String name) {
        if (name.indexOf(':') >= 0) {
            return name;
        }
        if (name.equals(name.toUpperCase(java.util.Locale.ROOT))) {
            org.bukkit.enchantments.Enchantment old = org.bukkit.enchantments.Enchantment.getByName(name);
            if (old != null) {
                return old.getKey().toString();
            }
        }
        return "minecraft:" + name.toLowerCase(java.util.Locale.ROOT);
    }

    private static Map<?, ?> map(Object value) {
        return value instanceof ConfigurationSection s ? s.getValues(false) : value instanceof Map<?, ?> m ? m : null;
    }

    private static Material material(Map<String, Object> map) {
        String type = String.valueOf(map.get("meta-type"));
        return switch (type) {
            case "ARMOR" -> Material.IRON_CHESTPLATE;
            case "COLORABLE_ARMOR" -> Material.LEATHER_CHESTPLATE;
            case "LEATHER_ARMOR" -> Material.LEATHER_HORSE_ARMOR;
            case "ARMOR_STAND" -> Material.ARMOR_STAND;
            case "BANNER" -> Material.WHITE_BANNER;
            case "TILE_ENTITY" -> {
                Material block = Material.matchMaterial(String.valueOf(map.get("blockMaterial")));
                yield block == null ? Material.CHEST : block;
            }
            case "BOOK" -> Material.WRITABLE_BOOK;
            case "BOOK_SIGNED" -> Material.WRITTEN_BOOK;
            case "SKULL" -> Material.PLAYER_HEAD;
            case "MAP" -> Material.FILLED_MAP;
            case "POTION" -> Material.POTION;
            case "SHIELD" -> Material.SHIELD;
            case "SPAWN_EGG" -> Material.PIG_SPAWN_EGG;
            case "ENCHANTED" -> Material.ENCHANTED_BOOK;
            case "FIREWORK" -> Material.FIREWORK_ROCKET;
            case "FIREWORK_EFFECT" -> Material.FIREWORK_STAR;
            case "KNOWLEDGE_BOOK" -> Material.KNOWLEDGE_BOOK;
            case "TROPICAL_FISH_BUCKET" -> Material.TROPICAL_FISH_BUCKET;
            case "AXOLOTL_BUCKET" -> Material.AXOLOTL_BUCKET;
            case "CROSSBOW" -> Material.CROSSBOW;
            case "SUSPICIOUS_STEW" -> Material.SUSPICIOUS_STEW;
            case "COMPASS" -> Material.COMPASS;
            case "BUNDLE" -> Material.BUNDLE;
            case "MUSIC_INSTRUMENT" -> Material.GOAT_HORN;
            case "OMINOUS_BOTTLE" -> Material.OMINOUS_BOTTLE;
            default -> Material.STONE;
        };
    }

    /** Точка входа {@code ConfigurationSerialization}. */
    public static org.bukkit.inventory.meta.ItemMeta deserialize(Map<String, Object> map) {
        ItemMetaImpl meta = ItemKinds.create(material(map), new StackImpl.Data());
        StackImpl.Data data = meta.data;
        if (map.get("components") instanceof String snbt) {
            ItemWire.read(ItemWire.compound(snbt), data);
        }
        if (map.get("display-name") != null) {
            data.name = component(map.get("display-name"));
        }
        if (map.get("item-name") != null) {
            data.itemName = component(map.get("item-name"));
        }
        if (map.get("lore") instanceof Iterable<?> lore) {
            lore.forEach(l -> data.lore.add(component(l)));
        }
        Object model = map.get("custom-model-data");
        if (model instanceof Number n) {
            meta.setCustomModelData(n.intValue());
        } else if (model instanceof org.bukkit.inventory.meta.components.CustomModelDataComponent c) {
            meta.setCustomModelDataComponent(c);
        }
        if (map.get("enchantable") instanceof Number n) {
            meta.setEnchantable(n.intValue());
        }
        Map<?, ?> enchants = map(map.get("enchants"));
        if (enchants != null) {
            enchants.forEach((k, v) -> {
                org.bukkit.enchantments.Enchantment e = org.bukkit.Registry.ENCHANTMENT.get(
                        NamespacedKey.fromString(enchantmentKey(k.toString())));
                if (e != null) {
                    data.enchants.put(e, ((Number) v).intValue());
                }
            });
        }
        Map<?, ?> modifiers = map(map.get("attribute-modifiers"));
        if (modifiers != null) {
            modifiers.forEach((k, list) -> {
                NamespacedKey key = NamespacedKey.fromString(k.toString().toLowerCase(java.util.Locale.ROOT)
                        .replaceFirst("^(generic|player|zombie|horse)_", ""));
                Attribute attribute = key == null ? null : org.bukkit.Registry.ATTRIBUTE.get(key);
                if (attribute != null && list instanceof Iterable<?> entries) {
                    entries.forEach(m -> meta.addAttributeModifier(attribute, (AttributeModifier) m));
                }
            });
        }
        if (map.get("repair-cost") instanceof Number n) {
            meta.setRepairCost(n.intValue());
        }
        if (map.get("ItemFlags") instanceof Iterable<?> flags) {
            for (Object flag : flags) {
                for (ItemFlag known : ItemFlag.values()) {
                    if (known.name().equals(String.valueOf(flag))) {
                        meta.addItemFlags(known);
                    }
                }
            }
        }
        data.hideTooltip |= Boolean.TRUE.equals(map.get("hide-tooltip"));
        if (map.get("tool-tip-style") instanceof String s) {
            data.tooltipStyle = s;
        }
        if (map.get("item-model") instanceof String s) {
            data.itemModel = s;
        }
        data.unbreakable |= Boolean.TRUE.equals(map.get("Unbreakable"));
        if (map.get("enchantment-glint-override") instanceof Boolean b) {
            data.glintOverride = b;
        }
        if (Boolean.TRUE.equals(map.get("glider"))) {
            meta.setGlider(true);
        }
        Object resistant = map.get("damage-resistant");
        if (resistant instanceof String s) {
            meta.set("damage_resistant", s);
        } else if (resistant instanceof Iterable<?> list) {
            com.google.gson.JsonArray a = new com.google.gson.JsonArray();
            list.forEach(e -> a.add(String.valueOf(e)));
            meta.set("damage_resistant", a);
        }
        if (map.get("max-stack-size") instanceof Number n) {
            meta.setMaxStackSize(n.intValue());
        }
        if (map.get("rarity") instanceof String s) {
            meta.setRarity(org.bukkit.inventory.ItemRarity.valueOf(s));
        }
        if (map.get("use-remainder") instanceof ItemStack stack) {
            meta.setUseRemainder(stack);
        }
        if (map.get("use-cooldown") instanceof org.bukkit.inventory.meta.components.UseCooldownComponent c) {
            meta.setUseCooldown(c);
        }
        if (map.get("food") instanceof org.bukkit.inventory.meta.components.FoodComponent c) {
            meta.setFood(c);
        }
        if (map.get("tool") instanceof org.bukkit.inventory.meta.components.ToolComponent c) {
            meta.setTool(c);
        }
        if (map.get("equippable") instanceof org.bukkit.inventory.meta.components.EquippableComponent c) {
            meta.setEquippable(c);
        }
        if (map.get("jukebox-playable") instanceof org.bukkit.inventory.meta.components.JukeboxPlayableComponent c) {
            meta.setJukeboxPlayable(c);
        }
        if (map.get("Damage") instanceof Number n) {
            data.damage = n.intValue();
        }
        if (map.get("max-damage") instanceof Number n) {
            meta.setMaxDamage(n.intValue());
        }
        if (map.get("custom") instanceof String s) {
            data.custom = new LinkedHashMap<String, Object>(ItemNbtCodec.compoundToMap(ItemWire.compound(s)));
        }
        Object pdc = map.get(StackImpl.PDC);
        if (pdc instanceof String s) {
            data.custom.put(StackImpl.PDC, ItemNbtCodec.compoundToMap(ItemWire.compound(s)));
        } else if (map(pdc) != null) {
            CompoundTag tag = new CompoundTag();
            map(pdc).forEach((k, v) -> tag.put(k.toString(),
                    ItemWire.value(v.toString())));
            data.custom.put(StackImpl.PDC, ItemNbtCodec.compoundToMap(tag));
        }
        meta.deserializeKind(map);
        return meta;
    }
}
