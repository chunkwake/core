package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.google.gson.JsonPrimitive;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.minecraft.nbt.ByteArrayTag;
import net.minecraft.nbt.ByteTag;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.DoubleTag;
import net.minecraft.nbt.FloatTag;
import net.minecraft.nbt.IntArrayTag;
import net.minecraft.nbt.IntTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.LongArrayTag;
import net.minecraft.nbt.LongTag;
import net.minecraft.nbt.ShortTag;
import net.minecraft.nbt.StringTag;
import net.minecraft.nbt.Tag;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.enchantments.Enchantment;

/**
 * Преобразование компонентов предмета между JSON-строкой моста ({@code StackImpl.line})
 * и NBT-компонентами ({@code components} в {@code ItemStack.CODEC} / NBT-API).
 */
final class ItemNbtCodec {
    private ItemNbtCodec() {
    }

    /** Компоненты из JSON-меты NMS-стопки (строка {@code id count [json]}). */
    static CompoundTag componentsFromLine(String line) {
        CompoundTag out = new CompoundTag();
        if (line == null || line.isBlank()) {
            return out;
        }
        StackImpl.Data data;
        try {
            org.bukkit.inventory.ItemStack parsed = StackImpl.parse(line);
            data = StackImpl.data(parsed);
        } catch (RuntimeException e) {
            return out;
        }
        if (data == null) {
            return out;
        }
        return ItemWire.write(data);
    }

    /** Строка {@code id count [json]} из NBT-компонентов и/или старого {@code tag}. */
    static String lineFromComponents(String rawId, int count, CompoundTag components, CompoundTag legacy) {
        String id = normalizeId(rawId);
        Material material = Material.matchMaterial(id);
        if (material == null) {
            material = Material.matchMaterial(rawId == null ? "" : rawId.trim());
        }
        StackImpl.Data data = new StackImpl.Data();
        if (legacy != null) {
            applyLegacyTag(data, legacy);
        }
        if (components != null) {
            ItemWire.read(components, data);
        }
        int amount = Math.max(count, 1);
        Material type = material == null ? Material.AIR : material;
        StackImpl stack = new StackImpl(type, amount, data);
        String line = StackImpl.line(stack);
        if (line == null) {
            return "minecraft:air 0";
        }
        return line;
    }

    private static String normalizeId(String rawId) {
        String id = rawId == null ? "" : rawId.trim();
        if (id.isEmpty()) {
            return "minecraft:air";
        }
        return id.indexOf(':') >= 0 ? id : "minecraft:" + id;
    }

    private static void applyLegacyTag(StackImpl.Data data, CompoundTag legacy) {
        Tag enchTag = legacy.get("Enchantments");
        if (enchTag == null) {
            enchTag = legacy.get("ench");
        }
        if (enchTag instanceof ListTag list) {
            for (Tag element : list) {
                if (!(element instanceof CompoundTag entry)) {
                    continue;
                }
                Tag idTag = entry.get("id");
                int level = entry.get("lvl") instanceof IntTag lvl ? lvl.getAsInt()
                        : entry.get("level") instanceof IntTag levelTag ? levelTag.getAsInt() : 0;
                Enchantment ench = enchantmentFromLegacy(idTag);
                if (ench != null && level > 0) {
                    data.enchants.put(ench, level);
                }
            }
        }
        if (legacy.get("display") instanceof CompoundTag display) {
            Tag name = display.get("Name");
            if (name != null) {
                data.name = legacyTextComponent(name);
            }
            Tag loreTag = display.get("Lore");
            if (loreTag instanceof ListTag list) {
                data.lore = new ArrayList<>();
                for (Tag line : list) {
                    data.lore.add(legacyTextComponent(line));
                }
            }
        }
        if (legacy.get("Unbreakable") instanceof ByteTag unbreakable) {
            data.unbreakable = unbreakable.getAsByte() != 0;
        }
        if (legacy.get("CustomModelData") instanceof IntTag cmd) {
            data.extra.addProperty("custom_model_data", cmd.getAsInt());
        }
    }

    private static Component legacyTextComponent(Tag tag) {
        String text = tag instanceof StringTag s ? s.getAsString() : tagToJson(tag).toString();
        if (text.startsWith("{") || text.startsWith("[")) {
            try {
                JsonElement tree = JsonParser.parseString(text);
                Component parsed = GsonComponentSerializer.gson().deserializeFromTree(tree);
                if (parsed != null) {
                    return parsed;
                }
            } catch (RuntimeException ignored) {
                // Ниже — как legacy-строка.
            }
        }
        return LegacyComponentSerializer.legacySection().deserialize(text);
    }

    private static Enchantment enchantmentFromLegacy(Tag idTag) {
        if (idTag instanceof StringTag string) {
            String raw = string.getAsString();
            Enchantment ench = enchantment(raw);
            if (ench != null) {
                return ench;
            }
            return null;
        }
        if (idTag instanceof IntTag number) {
            String name = switch (number.getAsInt()) {
                case 0 -> "protection";
                case 1 -> "fire_protection";
                case 2 -> "feather_falling";
                case 3 -> "blast_protection";
                case 4 -> "projectile_protection";
                case 5 -> "respiration";
                case 6 -> "aqua_affinity";
                case 7 -> "thorns";
                case 8 -> "depth_strider";
                case 9 -> "frost_walker";
                case 10 -> "binding_curse";
                case 11 -> "soul_speed";
                case 12 -> "swift_sneak";
                case 16 -> "sharpness";
                case 17 -> "smite";
                case 18 -> "bane_of_arthropods";
                case 19 -> "knockback";
                case 20 -> "fire_aspect";
                case 21 -> "looting";
                case 22 -> "sweeping_edge";
                case 32 -> "efficiency";
                case 33 -> "silk_touch";
                case 34 -> "unbreaking";
                case 35 -> "fortune";
                case 48 -> "power";
                case 49 -> "punch";
                case 50 -> "flame";
                case 51 -> "infinity";
                case 61 -> "luck_of_the_sea";
                case 62 -> "lure";
                case 65 -> "loyalty";
                case 66 -> "impaling";
                case 67 -> "riptide";
                case 68 -> "channeling";
                case 70 -> "mending";
                case 71 -> "vanishing_curse";
                default -> null;
            };
            return name == null ? null : enchantment(name);
        }
        return null;
    }

    private static Enchantment enchantment(String raw) {
        if (raw == null || raw.isBlank()) {
            return null;
        }
        String id = normalizeId(raw);
        NamespacedKey key = NamespacedKey.fromString(id);
        if (key == null) {
            return null;
        }
        Enchantment ench = Registry.ENCHANTMENT.get(key);
        if (ench == null) {
            ench = Enchantment.getByKey(key);
        }
        return ench;
    }

    static CompoundTag mapToCompound(Map<String, Object> map) {
        CompoundTag tag = new CompoundTag();
        if (map == null) {
            return tag;
        }
        for (Map.Entry<String, Object> e : map.entrySet()) {
            if (e.getKey() != null && e.getValue() != null) {
                tag.put(e.getKey(), valueToTag(e.getValue()));
            }
        }
        return tag;
    }

    static Map<String, Object> compoundToMap(CompoundTag compound) {
        Map<String, Object> map = new LinkedHashMap<>();
        if (compound == null) {
            return map;
        }
        for (String key : compound.keySet()) {
            Object value = tagToValue(compound.get(key));
            if (value != null) {
                map.put(key, value);
            }
        }
        return map;
    }

    private static Tag valueToTag(Object value) {
        if (value instanceof Boolean b) {
            return ByteTag.valueOf(b);
        }
        if (value instanceof Byte b) {
            return ByteTag.valueOf(b);
        }
        if (value instanceof Short s) {
            return ShortTag.valueOf(s);
        }
        if (value instanceof Integer i) {
            return IntTag.valueOf(i);
        }
        if (value instanceof Long l) {
            return LongTag.valueOf(l);
        }
        if (value instanceof Float f) {
            return FloatTag.valueOf(f);
        }
        if (value instanceof Double d) {
            return DoubleTag.valueOf(d);
        }
        if (value instanceof String s) {
            return StringTag.valueOf(s);
        }
        if (value instanceof byte[] bytes) {
            return new ByteArrayTag(bytes);
        }
        if (value instanceof int[] ints) {
            return new IntArrayTag(ints);
        }
        if (value instanceof long[] longs) {
            return new LongArrayTag(longs);
        }
        if (value instanceof List<?> list) {
            ListTag out = new ListTag();
            for (Object item : list) {
                if (item != null) {
                    out.add(valueToTag(item));
                }
            }
            return out;
        }
        if (value instanceof Map<?, ?> nested) {
            @SuppressWarnings("unchecked")
            Map<String, Object> cast = (Map<String, Object>) nested;
            return mapToCompound(cast);
        }
        return StringTag.valueOf(String.valueOf(value));
    }

    private static Object tagToValue(Tag tag) {
        if (tag instanceof ByteTag value) {
            return value.getAsByte();
        }
        if (tag instanceof ShortTag value) {
            return value.getAsShort();
        }
        if (tag instanceof IntTag value) {
            return value.getAsInt();
        }
        if (tag instanceof LongTag value) {
            return value.getAsLong();
        }
        if (tag instanceof FloatTag value) {
            return value.getAsFloat();
        }
        if (tag instanceof DoubleTag value) {
            return value.getAsDouble();
        }
        if (tag instanceof StringTag value) {
            return value.getAsString();
        }
        if (tag instanceof ByteArrayTag value) {
            return value.getAsByteArray().clone();
        }
        if (tag instanceof IntArrayTag value) {
            return value.getAsIntArray().clone();
        }
        if (tag instanceof LongArrayTag value) {
            return value.getAsLongArray().clone();
        }
        if (tag instanceof ListTag list) {
            List<Object> out = new ArrayList<>(list.size());
            for (Tag element : list) {
                out.add(tagToValue(element));
            }
            return out;
        }
        if (tag instanceof CompoundTag compound) {
            return compoundToMap(compound);
        }
        return null;
    }

    /** Component (Adventure) → NBT по правилам {@code stack_nbt::json_to_tag}. */
    static Tag componentToTag(Component component) {
        if (component == null) {
            return StringTag.valueOf("");
        }
        JsonElement tree = GsonComponentSerializer.gson().serializeToTree(component);
        return jsonToTag(tree);
    }

    static Component tagToComponent(Tag tag) {
        if (tag == null) {
            return Component.empty();
        }
        try {
            Component component = GsonComponentSerializer.gson().deserializeFromTree(tagToJson(tag));
            if (component != null) {
                return component;
            }
        } catch (RuntimeException ignored) {
            // Ниже — простой текст.
        }
        return Component.text(plainText(tag));
    }

    private static String plainText(Tag tag) {
        if (tag instanceof StringTag string) {
            return string.getAsString();
        }
        if (tag instanceof CompoundTag compound) {
            StringBuilder out = new StringBuilder();
            if (compound.get("text") instanceof StringTag text) {
                out.append(text.getAsString());
            } else if (compound.get("translate") instanceof StringTag translate) {
                out.append(translate.getAsString());
            }
            Tag extra = compound.get("extra");
            if (extra != null) {
                out.append(plainText(extra));
            }
            Tag with = compound.get("with");
            if (with != null) {
                out.append(plainText(with));
            }
            return out.toString();
        }
        if (tag instanceof ListTag list) {
            StringBuilder out = new StringBuilder();
            for (Tag element : list) {
                out.append(plainText(element));
            }
            return out.toString();
        }
        return tag == null ? "" : tag.toString();
    }

    static Tag jsonToTag(JsonElement value) {
        if (value == null || value.isJsonNull()) {
            return StringTag.valueOf("");
        }
        if (value.isJsonPrimitive()) {
            JsonPrimitive primitive = value.getAsJsonPrimitive();
            if (primitive.isBoolean()) {
                return ByteTag.valueOf(primitive.getAsBoolean());
            }
            if (primitive.isNumber()) {
                JsonElement number = primitive;
                double asDouble = number.getAsDouble();
                if (number.getAsDouble() == Math.rint(asDouble)
                        && asDouble >= Integer.MIN_VALUE && asDouble <= Integer.MAX_VALUE) {
                    return IntTag.valueOf(number.getAsInt());
                }
                if (number.getAsDouble() == Math.rint(asDouble)
                        && asDouble >= Long.MIN_VALUE && asDouble <= Long.MAX_VALUE) {
                    return LongTag.valueOf(number.getAsLong());
                }
                return DoubleTag.valueOf(asDouble);
            }
            return StringTag.valueOf(primitive.getAsString());
        }
        if (value.isJsonArray()) {
            ListTag list = new ListTag();
            JsonArray array = value.getAsJsonArray();
            for (JsonElement element : array) {
                list.add(jsonToTag(element));
            }
            return list;
        }
        JsonObject object = value.getAsJsonObject();
        CompoundTag compound = new CompoundTag();
        for (Map.Entry<String, JsonElement> e : object.entrySet()) {
            compound.put(e.getKey(), jsonToTag(e.getValue()));
        }
        return compound;
    }

    static JsonElement tagToJson(Tag tag) {
        if (tag == null) {
            return JsonNull.INSTANCE;
        }
        if (tag instanceof ByteTag value) {
            byte b = value.getAsByte();
            if (b == 0) {
                return new JsonPrimitive(false);
            }
            if (b == 1) {
                return new JsonPrimitive(true);
            }
            return new JsonPrimitive(b);
        }
        if (tag instanceof ShortTag value) {
            return new JsonPrimitive(value.getAsShort());
        }
        if (tag instanceof IntTag value) {
            return new JsonPrimitive(value.getAsInt());
        }
        if (tag instanceof LongTag value) {
            return new JsonPrimitive(value.getAsLong());
        }
        if (tag instanceof FloatTag value) {
            return new JsonPrimitive(value.getAsFloat());
        }
        if (tag instanceof DoubleTag value) {
            return new JsonPrimitive(value.getAsDouble());
        }
        if (tag instanceof StringTag value) {
            return new JsonPrimitive(value.getAsString());
        }
        if (tag instanceof ListTag list) {
            JsonArray array = new JsonArray();
            for (Tag element : list) {
                array.add(tagToJson(element));
            }
            return array;
        }
        if (tag instanceof CompoundTag compound) {
            JsonObject object = new JsonObject();
            for (String key : compound.keySet()) {
                object.add(key, tagToJson(compound.get(key)));
            }
            return object;
        }
        if (tag instanceof ByteArrayTag value) {
            JsonArray array = new JsonArray();
            for (byte b : value.getAsByteArray()) {
                array.add(b);
            }
            return array;
        }
        if (tag instanceof IntArrayTag value) {
            JsonArray array = new JsonArray();
            for (int i : value.getAsIntArray()) {
                array.add(i);
            }
            return array;
        }
        if (tag instanceof LongArrayTag value) {
            JsonArray array = new JsonArray();
            for (long l : value.getAsLongArray()) {
                array.add(l);
            }
            return array;
        }
        return new JsonPrimitive(tag.toString());
    }
}
