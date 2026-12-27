package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonPrimitive;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import net.minecraft.nbt.ByteTag;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.DoubleTag;
import net.minecraft.nbt.FloatTag;
import net.minecraft.nbt.IntArrayTag;
import net.minecraft.nbt.IntTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.LongTag;
import net.minecraft.nbt.ShortTag;
import net.minecraft.nbt.StringTag;
import net.minecraft.nbt.Tag;
import org.bukkit.Material;
import org.bukkit.inventory.ItemStack;

/**
 * Перевод {@link StackImpl.Data} (поля строки Rust) в ванильные компоненты NBT
 * ({@code ItemStack.CODEC}) и обратно. Один источник правды для сериализации
 * Paper, {@code getAsString}, NBT-API и значений по умолчанию.
 */
final class ItemWire {
    /** Компоненты, которые мост не понимает: {@code имя -> SNBT}, переживают копии. */
    static final String UNKNOWN = "nbt_components";
    /** Удалённые компоненты ({@code !minecraft:food}). */
    static final String REMOVED = "removed_components";
    /** Внутренний номер компонентов вложенной стопки у Rust. */
    static final String INTERN = "nested_intern";

    private static final String[] SLOTS = {"mainhand", "feet", "legs", "chest", "head", "offhand", "body", "saddle"};
    private static final String[] ANIMATIONS = {"none", "eat", "drink", "block", "bow", "trident", "crossbow",
        "spyglass", "toot_horn", "brush", "bundle", "spear"};
    private static final String[] SHAPES = {"small_ball", "large_ball", "star", "creeper", "burst"};

    private ItemWire() {
    }

    // ---------------------------------------------------------------- id предметов

    private static final class Ids {
        static final List<String> NAMES = Registries.registryLines("item");
    }

    static String itemName(int id) {
        return id >= 0 && id < Ids.NAMES.size() ? Ids.NAMES.get(id) : null;
    }

    static int itemId(Material type) {
        return Ids.NAMES.indexOf(type.getKey().toString());
    }

    /** Вложенная стопка строки Rust ({@code item,count,damage,extra[,json]}); пустая — {@code null}. */
    static ItemStack nested(JsonElement element) {
        if (element == null || !element.isJsonObject()) {
            return null;
        }
        JsonObject o = element.getAsJsonObject();
        String name = o.has("id") ? o.get("id").getAsString()
                : o.has("item") ? itemName(o.get("item").getAsInt()) : null;
        Material type = name == null ? null : Material.matchMaterial(name);
        int count = o.has("count") ? o.get("count").getAsInt() : 1;
        if (type == null || type == Material.AIR || count <= 0) {
            return null;
        }
        StackImpl.Data data = o.has("json") ? StackImpl.Data.parse(o.get("json").toString()) : new StackImpl.Data();
        if (o.has("damage") && o.get("damage").getAsInt() > 0) {
            data.damage = o.get("damage").getAsInt();
        }
        if (o.has("extra") && o.get("extra").getAsLong() != 0 && !o.has("json")) {
            data.extra.add(INTERN, o.get("extra"));
        }
        return new StackImpl(type, count, data);
    }

    static JsonObject nested(ItemStack stack) {
        JsonObject o = new JsonObject();
        StackImpl.Data data = StackImpl.data(stack).copy();
        int id = itemId(stack.getType());
        o.addProperty("item", id);
        o.addProperty("count", stack.getAmount());
        o.addProperty("damage", data.damage);
        JsonElement intern = data.extra.remove(INTERN);
        o.addProperty("extra", intern == null ? 0L : intern.getAsLong());
        data.damage = 0;
        String json = data.json();
        if (json != null) {
            o.add("json", com.google.gson.JsonParser.parseString(json));
        }
        return o;
    }

    // ---------------------------------------------------------------- типизированные данные

    private static final class Types {
        static final List<String> ENTITIES = Registries.registryLines("entity_type");
        static final List<String> BLOCK_ENTITIES = Registries.registryLines("block_entity_type");
    }

    static String entityName(int id) {
        return typeName("entity_data", id);
    }

    private static String typeName(String key, int id) {
        List<String> names = key.equals("entity_data") ? Types.ENTITIES : Types.BLOCK_ENTITIES;
        return id >= 0 && id < names.size() ? names.get(id) : null;
    }

    /** {@code {kind,tag}} строки Rust для сущности {@code type}. */
    static JsonObject typedData(String type, CompoundTag tag) {
        return typedData("entity_data", type, tag);
    }

    private static JsonObject typedData(String key, String type, CompoundTag tag) {
        int kind = (key.equals("entity_data") ? Types.ENTITIES : Types.BLOCK_ENTITIES).indexOf(type);
        if (kind < 0) {
            return null;
        }
        JsonObject o = new JsonObject();
        o.addProperty("kind", kind);
        o.addProperty("tag", hex(tag));
        return o;
    }

    /** Сетевой NBT (тип корня без имени) в hex. */
    static String hex(CompoundTag tag) {
        try {
            java.io.ByteArrayOutputStream bytes = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream out = new java.io.DataOutputStream(bytes);
            out.writeByte(10);
            writePayload(out, tag);
            return java.util.HexFormat.of().formatHex(bytes.toByteArray());
        } catch (java.io.IOException e) {
            throw new java.io.UncheckedIOException(e);
        }
    }

    static CompoundTag unhex(String hex) {
        try {
            java.io.DataInputStream in = new java.io.DataInputStream(
                    new java.io.ByteArrayInputStream(java.util.HexFormat.of().parseHex(hex)));
            return (CompoundTag) readPayload(in, in.readByte());
        } catch (java.io.IOException e) {
            throw new java.io.UncheckedIOException(e);
        }
    }

    private static int typeId(Tag tag) {
        return switch (tag) {
            case ByteTag t -> 1;
            case ShortTag t -> 2;
            case IntTag t -> 3;
            case LongTag t -> 4;
            case FloatTag t -> 5;
            case DoubleTag t -> 6;
            case net.minecraft.nbt.ByteArrayTag t -> 7;
            case StringTag t -> 8;
            case ListTag t -> 9;
            case CompoundTag t -> 10;
            case IntArrayTag t -> 11;
            case net.minecraft.nbt.LongArrayTag t -> 12;
            default -> throw new IllegalArgumentException("Unsupported tag " + tag);
        };
    }

    private static void writePayload(java.io.DataOutputStream out, Tag tag) throws java.io.IOException {
        switch (tag) {
            case ByteTag t -> out.writeByte(t.getAsByte());
            case ShortTag t -> out.writeShort(t.getAsShort());
            case IntTag t -> out.writeInt(t.getAsInt());
            case LongTag t -> out.writeLong(t.getAsLong());
            case FloatTag t -> out.writeFloat(t.getAsFloat());
            case DoubleTag t -> out.writeDouble(t.getAsDouble());
            case StringTag t -> out.writeUTF(t.getAsString());
            case net.minecraft.nbt.ByteArrayTag t -> {
                byte[] a = t.getAsByteArray();
                out.writeInt(a.length);
                out.write(a);
            }
            case IntArrayTag t -> {
                int[] a = t.getAsIntArray();
                out.writeInt(a.length);
                for (int v : a) {
                    out.writeInt(v);
                }
            }
            case net.minecraft.nbt.LongArrayTag t -> {
                long[] a = t.getAsLongArray();
                out.writeInt(a.length);
                for (long v : a) {
                    out.writeLong(v);
                }
            }
            case ListTag list -> {
                out.writeByte(list.isEmpty() ? 0 : typeId(list.get(0)));
                out.writeInt(list.size());
                for (Tag entry : list) {
                    writePayload(out, entry);
                }
            }
            case CompoundTag c -> {
                for (String key : c.keySet()) {
                    Tag entry = c.get(key);
                    out.writeByte(typeId(entry));
                    out.writeUTF(key);
                    writePayload(out, entry);
                }
                out.writeByte(0);
            }
            default -> throw new IllegalArgumentException("Unsupported tag " + tag);
        }
    }

    private static Tag readPayload(java.io.DataInputStream in, int type) throws java.io.IOException {
        switch (type) {
            case 1: return ByteTag.valueOf(in.readByte());
            case 2: return ShortTag.valueOf(in.readShort());
            case 3: return IntTag.valueOf(in.readInt());
            case 4: return LongTag.valueOf(in.readLong());
            case 5: return FloatTag.valueOf(in.readFloat());
            case 6: return DoubleTag.valueOf(in.readDouble());
            case 7: {
                byte[] a = new byte[in.readInt()];
                in.readFully(a);
                return new net.minecraft.nbt.ByteArrayTag(a);
            }
            case 8: return StringTag.valueOf(in.readUTF());
            case 9: {
                int inner = in.readByte();
                int size = in.readInt();
                ListTag list = new ListTag();
                for (int i = 0; i < size; i++) {
                    list.add(readPayload(in, inner));
                }
                return list;
            }
            case 10: {
                CompoundTag c = new CompoundTag();
                for (int t = in.readByte(); t != 0; t = in.readByte()) {
                    String key = in.readUTF();
                    c.put(key, readPayload(in, t));
                }
                return c;
            }
            case 11: {
                int[] a = new int[in.readInt()];
                for (int i = 0; i < a.length; i++) {
                    a[i] = in.readInt();
                }
                return new IntArrayTag(a);
            }
            case 12: {
                long[] a = new long[in.readInt()];
                for (int i = 0; i < a.length; i++) {
                    a[i] = in.readLong();
                }
                return new net.minecraft.nbt.LongArrayTag(a);
            }
            default: throw new java.io.IOException("Unknown NBT type " + type);
        }
    }

    // ---------------------------------------------------------------- запись

    /** Компоненты стопки в ванильном NBT. */
    static CompoundTag write(StackImpl.Data data) {
        CompoundTag out = new CompoundTag();
        JsonObject x = data.extra;
        if (data.damage > 0) {
            out.putInt("minecraft:damage", data.damage);
        }
        if (!data.enchants.isEmpty()) {
            CompoundTag levels = new CompoundTag();
            data.enchants.forEach((e, v) -> levels.putInt(e.getKey().toString(), v));
            out.put("minecraft:enchantments", levels);
        }
        if (data.stored != null && !data.stored.isEmpty()) {
            CompoundTag levels = new CompoundTag();
            data.stored.entrySet().forEach(e -> levels.putInt(e.getKey(), e.getValue().getAsInt()));
            out.put("minecraft:stored_enchantments", levels);
        }
        if (data.name != null) {
            out.put("minecraft:custom_name", ItemNbtCodec.componentToTag(data.name));
        }
        if (data.itemName != null) {
            out.put("minecraft:item_name", ItemNbtCodec.componentToTag(data.itemName));
        }
        if (!data.lore.isEmpty()) {
            ListTag lore = new ListTag();
            data.lore.forEach(l -> lore.add(ItemNbtCodec.componentToTag(l)));
            out.put("minecraft:lore", lore);
        }
        if (!data.customOut().isEmpty()) {
            out.put("minecraft:custom_data", ItemNbtCodec.mapToCompound(data.customOut()));
        }
        if (data.unbreakable) {
            out.put("minecraft:unbreakable", new CompoundTag());
        }
        if (data.itemModel != null) {
            out.putString("minecraft:item_model", data.itemModel);
        }
        if (data.tooltipStyle != null) {
            out.putString("minecraft:tooltip_style", data.tooltipStyle);
        }
        if (data.hideTooltip || x.has("hidden_components") || x.has("split_lines")) {
            CompoundTag display = new CompoundTag();
            if (x.has("split_lines")) {
                display.putBoolean("split_lines", x.get("split_lines").getAsBoolean());
            }
            if (data.hideTooltip) {
                display.putBoolean("hide_tooltip", true);
            }
            if (x.has("hidden_components")) {
                display.put("hidden_components", strings(x.getAsJsonArray("hidden_components")));
            }
            out.put("minecraft:tooltip_display", display);
        }
        if (data.mapId != null) {
            out.putInt("minecraft:map_id", data.mapId);
        }
        if (data.glintOverride != null) {
            out.putBoolean("minecraft:enchantment_glint_override", data.glintOverride);
        }
        if (data.potion != null || data.potionColor != null || !data.potionEffects.isEmpty()
                || x.has("potion_name")) {
            CompoundTag potion = new CompoundTag();
            if (data.potion != null) {
                potion.putString("potion", data.potion);
            }
            if (data.potionColor != null) {
                potion.putInt("custom_color", data.potionColor);
            }
            if (x.has("potion_name")) {
                potion.putString("custom_name", x.get("potion_name").getAsString());
            }
            if (!data.potionEffects.isEmpty()) {
                ListTag list = new ListTag();
                for (StackImpl.Data.EffectData e : data.potionEffects) {
                    CompoundTag t = new CompoundTag();
                    t.putString("id", e.effect());
                    t.put("amplifier", ByteTag.valueOf((byte) e.amplifier()));
                    t.putInt("duration", e.duration());
                    t.putBoolean("ambient", e.ambient());
                    t.putBoolean("show_particles", e.particles());
                    t.putBoolean("show_icon", e.icon());
                    list.add(t);
                }
                potion.put("custom_effects", list);
            }
            out.put("minecraft:potion_contents", potion);
        }
        if (!data.attributeModifiers.isEmpty()) {
            ListTag list = new ListTag();
            for (StackImpl.Data.AttrData a : data.attributeModifiers) {
                CompoundTag t = new CompoundTag();
                t.putString("type", a.attribute());
                t.putString("id", a.id());
                t.put("amount", DoubleTag.valueOf(a.amount()));
                t.putString("operation", a.operation());
                if (a.slot() != null) {
                    t.putString("slot", a.slot());
                }
                list.add(t);
            }
            out.put("minecraft:attribute_modifiers", list);
        }
        if (data.trimMaterial != null && data.trimPattern != null) {
            CompoundTag trim = new CompoundTag();
            trim.putString("material", data.trimMaterial);
            trim.putString("pattern", data.trimPattern);
            out.put("minecraft:trim", trim);
        }
        if (data.dyedColor != null) {
            out.putInt("minecraft:dyed_color", data.dyedColor);
        }
        if (!data.bannerPatterns.isEmpty()) {
            ListTag list = new ListTag();
            for (org.bukkit.block.banner.Pattern p : data.bannerPatterns) {
                CompoundTag t = new CompoundTag();
                t.putString("pattern", p.getPattern().getKey().toString());
                t.putString("color", p.getColor().name().toLowerCase(java.util.Locale.ROOT));
                list.add(t);
            }
            out.put("minecraft:banner_patterns", list);
        }
        if (data.fireworkFlight != null || !data.fireworkShots.isEmpty()) {
            CompoundTag fw = new CompoundTag();
            fw.put("flight_duration", ByteTag.valueOf((byte) (data.fireworkFlight == null ? 0 : data.fireworkFlight)));
            if (!data.fireworkShots.isEmpty()) {
                ListTag list = new ListTag();
                data.fireworkShots.forEach(s -> list.add(explosion(s.shape, s.colors, s.fade, s.trail, s.twinkle)));
                fw.put("explosions", list);
            }
            out.put("minecraft:fireworks", fw);
        }
        if (data.instrument != null) {
            out.putString("minecraft:instrument", data.instrument);
        }
        if (data.book != null) {
            writeBook(out, data.book);
        }
        writeExtra(out, x);
        return out;
    }

    private static void writeExtra(CompoundTag out, JsonObject x) {
        for (String key : List.of("repair_cost", "max_damage", "max_stack_size", "ominous_bottle_amplifier")) {
            if (x.has(key)) {
                out.putInt("minecraft:" + key, x.get(key).getAsInt());
            }
        }
        for (String key : List.of("rarity", "base_color", "note_block_sound", "jukebox_playable")) {
            if (x.has(key)) {
                out.putString("minecraft:" + key, x.get(key).getAsString());
            }
        }
        for (String key : List.of("block_state", "lock", "container_loot", "bucket_entity_data", "profile",
                "can_place_on", "can_break", "death_protection_nbt")) {
            if (x.has(key)) {
                out.put("minecraft:" + key, plain(key, x.get(key)));
            }
        }
        if (x.has("custom_model_data")) {
            out.put("minecraft:custom_model_data", modelData(x.get("custom_model_data")));
        }
        if (x.has("enchantable")) {
            CompoundTag t = new CompoundTag();
            t.putInt("value", x.get("enchantable").getAsInt());
            out.put("minecraft:enchantable", t);
        }
        if (x.has("glider")) {
            out.put("minecraft:glider", new CompoundTag());
        }
        if (x.has("damage_resistant")) {
            CompoundTag t = new CompoundTag();
            JsonElement v = x.get("damage_resistant");
            t.put("types", v.isJsonArray() ? strings(v.getAsJsonArray()) : StringTag.valueOf(v.getAsString()));
            out.put("minecraft:damage_resistant", t);
        }
        if (x.has("firework_explosion")) {
            JsonObject e = x.getAsJsonObject("firework_explosion");
            out.put("minecraft:firework_explosion", explosion(e.get("shape").getAsInt(), ints(e.get("colors")),
                    ints(e.get("fade")), flag(e, "trail", false), flag(e, "twinkle", false)));
        }
        if (x.has("suspicious_stew_effects")) {
            ListTag list = new ListTag();
            for (JsonElement e : x.getAsJsonArray("suspicious_stew_effects")) {
                CompoundTag t = new CompoundTag();
                t.putString("id", e.getAsJsonObject().get("effect").getAsString());
                t.putInt("duration", e.getAsJsonObject().get("duration").getAsInt());
                list.add(t);
            }
            out.put("minecraft:suspicious_stew_effects", list);
        }
        if (x.has("recipes")) {
            out.put("minecraft:recipes", strings(x.getAsJsonArray("recipes")));
        }
        if (x.has("food")) {
            JsonObject f = x.getAsJsonObject("food");
            CompoundTag t = new CompoundTag();
            t.putInt("nutrition", f.get("nutrition").getAsInt());
            t.put("saturation", FloatTag.valueOf(bits(f, "saturation_bits", 0f)));
            if (flag(f, "can_always_eat", false)) {
                t.putBoolean("can_always_eat", true);
            }
            out.put("minecraft:food", t);
        }
        if (x.has("use_cooldown")) {
            JsonObject c = x.getAsJsonObject("use_cooldown");
            CompoundTag t = new CompoundTag();
            t.put("seconds", FloatTag.valueOf(bits(c, "seconds_bits", 1f)));
            if (c.has("group") && !c.get("group").isJsonNull()) {
                t.putString("cooldown_group", c.get("group").getAsString());
            }
            out.put("minecraft:use_cooldown", t);
        }
        if (x.has("tool")) {
            out.put("minecraft:tool", tool(x.getAsJsonObject("tool")));
        }
        if (x.has("equippable")) {
            out.put("minecraft:equippable", equippable(x.getAsJsonObject("equippable")));
        }
        if (x.has("consumable")) {
            JsonObject c = x.getAsJsonObject("consumable");
            CompoundTag t = new CompoundTag();
            t.put("consume_seconds", FloatTag.valueOf(bits(c, "seconds_bits", 1.6f)));
            int animation = c.has("animation") ? c.get("animation").getAsInt() : 1;
            t.putString("animation", ANIMATIONS[animation]);
            if (c.has("sound") && !c.get("sound").isJsonNull()) {
                t.putString("sound", c.get("sound").getAsString());
            }
            t.putBoolean("has_consume_particles", flag(c, "particles", true));
            out.put("minecraft:consumable", t);
        }
        if (x.has("container")) {
            ListTag list = new ListTag();
            JsonArray slots = x.getAsJsonArray("container");
            for (int i = 0; i < slots.size(); i++) {
                CompoundTag item = stackTag(nested(slots.get(i)));
                if (item != null) {
                    CompoundTag slot = new CompoundTag();
                    slot.putInt("slot", i);
                    slot.put("item", item);
                    list.add(slot);
                }
            }
            out.put("minecraft:container", list);
        }
        if (x.has("sulfur_cube_content")) {
            CompoundTag t = stackTag(nested(x.get("sulfur_cube_content")));
            if (t != null) {
                out.put("minecraft:sulfur_cube_content", t);
            }
        }
        if (x.has("bees")) {
            ListTag list = new ListTag();
            for (JsonElement e : x.getAsJsonArray("bees")) {
                JsonObject bee = e.getAsJsonObject();
                CompoundTag t = new CompoundTag();
                t.put("entity_data", unhex(bee.get("entity").getAsString()));
                t.putInt("ticks_in_hive", bee.get("ticks_in_hive").getAsInt());
                t.putInt("min_ticks_in_hive", bee.get("min_ticks_in_hive").getAsInt());
                list.add(t);
            }
            out.put("minecraft:bees", list);
        }
        for (String key : List.of("use_remainder", "bundle", "charged")) {
            if (!x.has(key)) {
                continue;
            }
            if (key.equals("use_remainder")) {
                CompoundTag t = stackTag(nested(x.get(key)));
                if (t != null) {
                    out.put("minecraft:use_remainder", t);
                }
                continue;
            }
            ListTag list = new ListTag();
            for (JsonElement e : x.getAsJsonArray(key)) {
                CompoundTag t = stackTag(nested(e));
                if (t != null) {
                    list.add(t);
                }
            }
            out.put(key.equals("bundle") ? "minecraft:bundle_contents" : "minecraft:charged_projectiles", list);
        }
        for (String key : List.of("entity_data", "block_entity_data")) {
            if (x.has(key)) {
                CompoundTag t = unhex(x.getAsJsonObject(key).get("tag").getAsString());
                String name = typeName(key, x.getAsJsonObject(key).get("kind").getAsInt());
                if (name != null) {
                    t.putString("id", name);
                    out.put("minecraft:" + key, t);
                }
            }
        }
        if (x.has(UNKNOWN)) {
            x.getAsJsonObject(UNKNOWN).entrySet().forEach(e ->
                    out.put(e.getKey(), value(e.getValue().getAsString())));
        }
        if (x.has(REMOVED)) {
            x.getAsJsonArray(REMOVED).forEach(e -> out.put("!" + e.getAsString(), new CompoundTag()));
        }
    }

    /** {@code {id,count,components}} стопки; пустая — {@code null}. */
    static CompoundTag stackTag(ItemStack stack) {
        if (stack == null || stack.isEmpty()) {
            return null;
        }
        CompoundTag t = new CompoundTag();
        t.putString("id", stack.getType().getKey().toString());
        t.putInt("count", stack.getAmount());
        CompoundTag components = write(StackImpl.data(stack));
        if (!components.keySet().isEmpty()) {
            t.put("components", components);
        }
        return t;
    }

    static ItemStack stack(CompoundTag t) {
        Material type = t.get("id") instanceof StringTag id ? Material.matchMaterial(id.getAsString()) : null;
        if (type == null || type == Material.AIR) {
            return new StackImpl(Material.AIR, 0);
        }
        int count = t.get("count") == null ? 1 : (int) number(t.get("count"));
        StackImpl.Data data = new StackImpl.Data();
        if (t.get("components") instanceof CompoundTag c) {
            read(c, data);
        }
        return new StackImpl(type, count, data);
    }

    private static CompoundTag explosion(int shape, int[] colors, int[] fade, boolean trail, boolean twinkle) {
        CompoundTag t = new CompoundTag();
        t.putString("shape", SHAPES[Math.max(0, Math.min(SHAPES.length - 1, shape))]);
        t.put("colors", new IntArrayTag(colors));
        if (fade.length > 0) {
            t.put("fade_colors", new IntArrayTag(fade));
        }
        if (trail) {
            t.putBoolean("has_trail", true);
        }
        if (twinkle) {
            t.putBoolean("has_twinkle", true);
        }
        return t;
    }

    private static Tag modelData(JsonElement value) {
        CompoundTag t = new CompoundTag();
        ListTag floats = new ListTag();
        if (value.isJsonPrimitive()) {
            floats.add(FloatTag.valueOf(value.getAsFloat()));
            t.put("floats", floats);
            return t;
        }
        JsonObject o = value.getAsJsonObject();
        if (o.has("floats")) {
            o.getAsJsonArray("floats").forEach(e -> floats.add(FloatTag.valueOf(e.getAsFloat())));
            if (!floats.isEmpty()) {
                t.put("floats", floats);
            }
        }
        if (o.has("flags") && !o.getAsJsonArray("flags").isEmpty()) {
            ListTag flags = new ListTag();
            o.getAsJsonArray("flags").forEach(e -> flags.add(ByteTag.valueOf(e.getAsBoolean())));
            t.put("flags", flags);
        }
        if (o.has("strings") && !o.getAsJsonArray("strings").isEmpty()) {
            t.put("strings", strings(o.getAsJsonArray("strings")));
        }
        if (o.has("colors") && !o.getAsJsonArray("colors").isEmpty()) {
            ListTag colors = new ListTag();
            o.getAsJsonArray("colors").forEach(e -> colors.add(IntTag.valueOf(e.getAsInt())));
            t.put("colors", colors);
        }
        return t;
    }

    private static CompoundTag tool(JsonObject o) {
        CompoundTag t = new CompoundTag();
        ListTag rules = new ListTag();
        for (JsonElement r : o.getAsJsonArray("rules")) {
            JsonObject rule = r.getAsJsonObject();
            CompoundTag one = new CompoundTag();
            one.put("blocks", blockSet(rule.getAsJsonObject("blocks")));
            if (rule.has("speed_bits") && !rule.get("speed_bits").isJsonNull()) {
                one.put("speed", FloatTag.valueOf(bits(rule, "speed_bits", 1f)));
            }
            if (rule.has("correct") && !rule.get("correct").isJsonNull()) {
                one.putBoolean("correct_for_drops", rule.get("correct").getAsBoolean());
            }
            rules.add(one);
        }
        t.put("rules", rules);
        t.put("default_mining_speed", FloatTag.valueOf(bits(o, "default_speed_bits", 1f)));
        t.putInt("damage_per_block", o.get("damage_per_block").getAsInt());
        t.putBoolean("can_destroy_blocks_in_creative", flag(o, "creative", true));
        return t;
    }

    private static Tag blockSet(JsonObject set) {
        if (set.has("tag")) {
            return StringTag.valueOf("#" + set.get("tag").getAsString());
        }
        ListTag list = new ListTag();
        set.getAsJsonArray("blocks").forEach(e -> list.add(StringTag.valueOf(e.getAsJsonArray().get(0).getAsString())));
        return list.size() == 1 ? list.get(0) : list;
    }

    private static CompoundTag equippable(JsonObject o) {
        CompoundTag t = new CompoundTag();
        t.putString("slot", SLOTS[o.get("slot").getAsInt()]);
        text(o, "equip_sound", t, "equip_sound");
        text(o, "asset", t, "asset_id");
        text(o, "camera_overlay", t, "camera_overlay");
        text(o, "shearing_sound", t, "shearing_sound");
        if (o.has("allowed") && o.get("allowed").isJsonObject()) {
            t.put("allowed_entities", blockSet(o.getAsJsonObject("allowed")));
        }
        for (String key : List.of("dispensable", "swappable", "damage_on_hurt")) {
            if (!flag(o, key, true)) {
                t.putBoolean(key, false);
            }
        }
        for (String key : List.of("equip_on_interact", "can_be_sheared")) {
            if (flag(o, key, false)) {
                t.putBoolean(key, true);
            }
        }
        return t;
    }

    private static void writeBook(CompoundTag out, BookData book) {
        CompoundTag t = new CompoundTag();
        ListTag pages = new ListTag();
        for (String page : book.pages) {
            CompoundTag p = new CompoundTag();
            p.put("raw", book.written ? ItemNbtCodec.jsonToTag(com.google.gson.JsonParser.parseString(page))
                    : StringTag.valueOf(page));
            pages.add(p);
        }
        t.put("pages", pages);
        if (book.written) {
            CompoundTag title = new CompoundTag();
            title.putString("raw", book.title == null ? "" : book.title);
            t.put("title", title);
            t.putString("author", book.author == null ? "" : book.author);
            t.putInt("generation", book.generation);
            t.putBoolean("resolved", book.resolved);
        }
        out.put(book.written ? "minecraft:written_book_content" : "minecraft:writable_book_content", t);
    }

    /** JSON строки Rust в NBT: массивы чисел uuid профиля остаются {@code IntArray}. */
    private static Tag plain(String key, JsonElement value) {
        Tag tag = ItemNbtCodec.jsonToTag(value);
        if (key.equals("profile") && tag instanceof CompoundTag c && c.get("id") instanceof ListTag list
                && list.size() == 4) {
            int[] ids = new int[4];
            for (int i = 0; i < 4; i++) {
                ids[i] = (int) number(list.get(i));
            }
            c.put("id", new IntArrayTag(ids));
        }
        return tag;
    }

    // ---------------------------------------------------------------- чтение

    /** Ванильные компоненты NBT в {@code data}; непонятые сохраняются строкой SNBT. */
    static void read(CompoundTag components, StackImpl.Data data) {
        JsonObject x = data.extra;
        for (String raw : components.keySet()) {
            Tag tag = components.get(raw);
            if (raw.startsWith("!")) {
                removed(x, id(raw.substring(1)));
                continue;
            }
            String key = id(raw);
            String name = key.startsWith("minecraft:") ? key.substring("minecraft:".length()) : key;
            try {
                if (!readOne(name, tag, data)) {
                    unknown(x, key, tag);
                }
            } catch (RuntimeException e) {
                unknown(x, key, tag);
            }
        }
    }

    private static String id(String key) {
        return key.indexOf(':') < 0 ? "minecraft:" + key : key;
    }

    private static void removed(JsonObject x, String key) {
        if (!x.has(REMOVED)) {
            x.add(REMOVED, new JsonArray());
        }
        x.getAsJsonArray(REMOVED).add(key);
    }

    private static void unknown(JsonObject x, String key, Tag tag) {
        if (!x.has(UNKNOWN)) {
            x.add(UNKNOWN, new JsonObject());
        }
        CompoundTag wrap = new CompoundTag();
        wrap.put("v", tag);
        String snbt = wrap.toString();
        x.getAsJsonObject(UNKNOWN).addProperty(key, snbt.substring(3, snbt.length() - 1));
    }

    private static boolean readOne(String name, Tag tag, StackImpl.Data data) {
        JsonObject x = data.extra;
        CompoundTag c = tag instanceof CompoundTag compound ? compound : null;
        switch (name) {
            case "damage" -> data.damage = (int) number(tag);
            case "unbreakable" -> data.unbreakable = true;
            case "custom_name" -> data.name = ItemNbtCodec.tagToComponent(tag);
            case "item_name" -> data.itemName = ItemNbtCodec.tagToComponent(tag);
            case "lore" -> {
                data.lore = new ArrayList<>();
                for (Tag line : (ListTag) tag) {
                    data.lore.add(ItemNbtCodec.tagToComponent(line));
                }
            }
            case "custom_data" -> data.custom = ItemNbtCodec.compoundToMap(c);
            case "item_model" -> data.itemModel = id(((StringTag) tag).getAsString());
            case "tooltip_style" -> data.tooltipStyle = id(((StringTag) tag).getAsString());
            case "map_id" -> data.mapId = (int) number(tag);
            case "enchantment_glint_override" -> data.glintOverride = number(tag) != 0;
            case "enchantments", "stored_enchantments" -> {
                CompoundTag levels = c.get("levels") instanceof CompoundTag inner ? inner : c;
                for (String key : levels.keySet()) {
                    int level = (int) number(levels.get(key));
                    if (name.equals("enchantments")) {
                        org.bukkit.NamespacedKey k = org.bukkit.NamespacedKey.fromString(id(key));
                        org.bukkit.enchantments.Enchantment e = k == null ? null
                                : org.bukkit.Registry.ENCHANTMENT.get(k);
                        if (e != null && level > 0) {
                            data.enchants.put(e, level);
                        }
                    } else {
                        if (data.stored == null) {
                            data.stored = new JsonObject();
                        }
                        data.stored.addProperty(id(key), level);
                    }
                }
            }
            case "tooltip_display" -> {
                data.hideTooltip = c.get("hide_tooltip") != null && number(c.get("hide_tooltip")) != 0;
                if (c.get("split_lines") != null && number(c.get("split_lines")) == 0) {
                    x.addProperty("split_lines", false);
                }
                if (c.get("hidden_components") instanceof ListTag list && !list.isEmpty()) {
                    x.add("hidden_components", json(list));
                }
            }
            case "potion_contents" -> readPotion(tag, data);
            case "attribute_modifiers" -> {
                ListTag list = tag instanceof ListTag l ? l : (ListTag) c.get("modifiers");
                // Пустой список (снимает атрибуты предмета) и свой показ в подсказке
                // в полях строки не хранятся: такой компонент держим целиком.
                if (list.isEmpty() || list.stream()
                        .anyMatch(a -> a instanceof CompoundTag one && one.get("display") != null)) {
                    return false;
                }
                for (Tag entry : list) {
                    CompoundTag a = (CompoundTag) entry;
                    data.attributeModifiers.add(new StackImpl.Data.AttrData(id(string(a, "type")), string(a, "id"),
                            number(a.get("amount")), string(a, "operation"),
                            a.get("slot") instanceof StringTag s ? s.getAsString() : null));
                }
            }
            case "trim" -> {
                data.trimMaterial = id(string(c, "material"));
                data.trimPattern = id(string(c, "pattern"));
            }
            case "dyed_color" -> data.dyedColor = (int) number(c == null ? tag : c.get("rgb"));
            case "banner_patterns" -> {
                for (Tag entry : (ListTag) tag) {
                    CompoundTag p = (CompoundTag) entry;
                    String pattern = string(p, "pattern");
                    org.bukkit.block.banner.PatternType type = org.bukkit.Registry.BANNER_PATTERN
                            .get(org.bukkit.NamespacedKey.fromString(id(pattern)));
                    org.bukkit.DyeColor color = org.bukkit.DyeColor.valueOf(
                            string(p, "color").toUpperCase(java.util.Locale.ROOT));
                    if (type != null) {
                        data.bannerPatterns.add(new org.bukkit.block.banner.Pattern(color, type));
                    }
                }
            }
            case "fireworks" -> {
                data.fireworkFlight = c.get("flight_duration") == null ? 0 : (int) number(c.get("flight_duration"));
                if (c.get("explosions") instanceof ListTag list) {
                    for (Tag entry : list) {
                        JsonObject e = readExplosion((CompoundTag) entry);
                        data.fireworkShots.add(new StackImpl.Shot(e.get("shape").getAsInt(), ints(e.get("colors")),
                                ints(e.get("fade")), flag(e, "trail", false), flag(e, "twinkle", false)));
                    }
                }
            }
            case "firework_explosion" -> x.add("firework_explosion", readExplosion(c));
            case "instrument" -> data.instrument = id(((StringTag) tag).getAsString());
            case "writable_book_content", "written_book_content" -> data.book =
                    readBook(c, name.startsWith("written"));
            case "repair_cost", "max_damage", "max_stack_size", "ominous_bottle_amplifier" ->
                    x.addProperty(name, (int) number(tag));
            case "rarity", "base_color", "note_block_sound", "jukebox_playable" ->
                    x.addProperty(name, ((StringTag) tag).getAsString());
            case "block_state", "lock", "container_loot", "bucket_entity_data", "can_place_on", "can_break" ->
                    x.add(name, json(tag));
            case "profile" -> x.add(name, tag instanceof StringTag s ? nameOnly(s.getAsString()) : json(tag));
            case "custom_model_data" -> x.add(name, readModelData(tag));
            case "enchantable" -> x.addProperty(name, (int) number(c.get("value")));
            case "glider" -> x.addProperty(name, true);
            case "damage_resistant" -> x.add(name, json(c.get("types")));
            case "suspicious_stew_effects" -> {
                JsonArray out = new JsonArray();
                for (Tag entry : (ListTag) tag) {
                    CompoundTag e = (CompoundTag) entry;
                    JsonObject o = new JsonObject();
                    o.addProperty("effect", id(string(e, "id")));
                    o.addProperty("duration", e.get("duration") == null ? 160 : (int) number(e.get("duration")));
                    out.add(o);
                }
                x.add(name, out);
            }
            case "recipes" -> x.add(name, json(tag));
            case "food" -> {
                JsonObject o = new JsonObject();
                o.addProperty("nutrition", (int) number(c.get("nutrition")));
                o.addProperty("saturation_bits", bitsOf((float) number(c.get("saturation"))));
                o.addProperty("can_always_eat", c.get("can_always_eat") != null && number(c.get("can_always_eat")) != 0);
                x.add(name, o);
            }
            case "use_cooldown" -> {
                JsonObject o = new JsonObject();
                o.addProperty("seconds_bits", bitsOf((float) number(c.get("seconds"))));
                if (c.get("cooldown_group") instanceof StringTag g) {
                    o.addProperty("group", g.getAsString());
                }
                x.add(name, o);
            }
            case "tool" -> x.add(name, readTool(c));
            case "equippable" -> x.add(name, readEquippable(c));
            case "consumable" -> {
                // Эффекты после еды строка Rust держит числовыми id: такой компонент храним целиком.
                if (c.get("on_consume_effects") != null) {
                    return false;
                }
                JsonObject o = new JsonObject();
                o.addProperty("seconds_bits", bitsOf(c.get("consume_seconds") == null ? 1.6f
                        : (float) number(c.get("consume_seconds"))));
                int animation = c.get("animation") instanceof StringTag s
                        ? java.util.Arrays.asList(ANIMATIONS).indexOf(s.getAsString()) : 1;
                o.addProperty("animation", Math.max(0, animation));
                if (c.get("sound") instanceof StringTag s) {
                    o.addProperty("sound", s.getAsString());
                }
                o.addProperty("particles", c.get("has_consume_particles") == null
                        || number(c.get("has_consume_particles")) != 0);
                o.add("effects", new JsonArray());
                x.add(name, o);
            }
            case "use_remainder", "sulfur_cube_content" -> x.add(name, nested(stack(c)));
            case "container" -> {
                JsonArray out = new JsonArray();
                for (Tag entry : (ListTag) tag) {
                    CompoundTag slot = (CompoundTag) entry;
                    int index = (int) number(slot.get("slot"));
                    while (out.size() <= index && index < 256) {
                        out.add(com.google.gson.JsonNull.INSTANCE);
                    }
                    out.set(index, nested(stack((CompoundTag) slot.get("item"))));
                }
                x.add(name, out);
            }
            case "bees" -> {
                JsonArray out = new JsonArray();
                for (Tag entry : (ListTag) tag) {
                    CompoundTag bee = (CompoundTag) entry;
                    JsonObject o = new JsonObject();
                    o.addProperty("entity", hex((CompoundTag) bee.get("entity_data")));
                    o.addProperty("ticks_in_hive", (int) number(bee.get("ticks_in_hive")));
                    o.addProperty("min_ticks_in_hive", (int) number(bee.get("min_ticks_in_hive")));
                    out.add(o);
                }
                x.add(name, out);
            }
            case "bundle_contents", "charged_projectiles" -> {
                JsonArray out = new JsonArray();
                for (Tag entry : (ListTag) tag) {
                    out.add(nested(stack((CompoundTag) entry)));
                }
                x.add(name.equals("bundle_contents") ? "bundle" : "charged", out);
            }
            case "entity_data", "block_entity_data" -> {
                CompoundTag payload = c.copy();
                String type = string(payload, "id");
                payload.remove("id");
                JsonObject typed = typedData(name, id(type), payload);
                if (typed == null) {
                    return false;
                }
                x.add(name, typed);
            }
            default -> {
                return false;
            }
        }
        return true;
    }

    private static JsonObject nameOnly(String name) {
        JsonObject o = new JsonObject();
        o.addProperty("name", name);
        return o;
    }

    private static void readPotion(Tag tag, StackImpl.Data data) {
        if (tag instanceof StringTag s) {
            data.potion = id(s.getAsString());
            return;
        }
        CompoundTag c = (CompoundTag) tag;
        if (c.get("potion") instanceof StringTag s) {
            data.potion = id(s.getAsString());
        }
        if (c.get("custom_color") != null) {
            data.potionColor = (int) number(c.get("custom_color"));
        }
        if (c.get("custom_name") instanceof StringTag s) {
            data.extra.addProperty("potion_name", s.getAsString());
        }
        if (c.get("custom_effects") instanceof ListTag list) {
            for (Tag entry : list) {
                CompoundTag e = (CompoundTag) entry;
                data.potionEffects.add(new StackImpl.Data.EffectData(id(string(e, "id")),
                        e.get("amplifier") == null ? 0 : (int) number(e.get("amplifier")) & 0xff,
                        e.get("duration") == null ? 0 : (int) number(e.get("duration")),
                        e.get("ambient") != null && number(e.get("ambient")) != 0,
                        e.get("show_particles") == null || number(e.get("show_particles")) != 0,
                        e.get("show_icon") == null || number(e.get("show_icon")) != 0));
            }
        }
    }

    private static JsonObject readExplosion(CompoundTag e) {
        JsonObject o = new JsonObject();
        o.addProperty("shape", Math.max(0, java.util.Arrays.asList(SHAPES).indexOf(string(e, "shape"))));
        o.add("colors", e.get("colors") == null ? new JsonArray() : json(e.get("colors")));
        o.add("fade", e.get("fade_colors") == null ? new JsonArray() : json(e.get("fade_colors")));
        o.addProperty("trail", e.get("has_trail") != null && number(e.get("has_trail")) != 0);
        o.addProperty("twinkle", e.get("has_twinkle") != null && number(e.get("has_twinkle")) != 0);
        return o;
    }

    private static BookData readBook(CompoundTag c, boolean written) {
        BookData book = new BookData(written);
        if (c.get("pages") instanceof ListTag pages) {
            for (Tag entry : pages) {
                Tag raw = entry instanceof CompoundTag p && p.get("raw") != null ? p.get("raw") : entry;
                book.pages.add(written
                        ? net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson()
                                .serialize(ItemNbtCodec.tagToComponent(raw))
                        : ((StringTag) raw).getAsString());
            }
        }
        if (written) {
            Tag title = c.get("title") instanceof CompoundTag t ? t.get("raw") : c.get("title");
            book.title = title instanceof StringTag s ? s.getAsString() : "";
            book.author = c.get("author") instanceof StringTag s ? s.getAsString() : "";
            book.generation = c.get("generation") == null ? 0 : (int) number(c.get("generation"));
            book.resolved = c.get("resolved") != null && number(c.get("resolved")) != 0;
        }
        return book;
    }

    private static JsonElement readModelData(Tag tag) {
        if (!(tag instanceof CompoundTag c)) {
            return new JsonPrimitive((int) number(tag));
        }
        JsonObject o = new JsonObject();
        o.add("floats", c.get("floats") == null ? new JsonArray() : json(c.get("floats")));
        JsonArray flags = new JsonArray();
        if (c.get("flags") instanceof ListTag list) {
            list.forEach(f -> flags.add(number(f) != 0));
        }
        o.add("flags", flags);
        o.add("strings", c.get("strings") == null ? new JsonArray() : json(c.get("strings")));
        o.add("colors", c.get("colors") == null ? new JsonArray() : json(c.get("colors")));
        return StackImpl.Data.modelDataJson(o);
    }

    private static JsonObject readTool(CompoundTag c) {
        JsonObject o = new JsonObject();
        o.addProperty("default_speed_bits", bitsOf(c.get("default_mining_speed") == null ? 1f
                : (float) number(c.get("default_mining_speed"))));
        o.addProperty("damage_per_block", c.get("damage_per_block") == null ? 1
                : (int) number(c.get("damage_per_block")));
        o.addProperty("creative", c.get("can_destroy_blocks_in_creative") == null
                || number(c.get("can_destroy_blocks_in_creative")) != 0);
        JsonArray rules = new JsonArray();
        if (c.get("rules") instanceof ListTag list) {
            for (Tag entry : list) {
                CompoundTag r = (CompoundTag) entry;
                JsonObject rule = new JsonObject();
                rule.add("blocks", readBlockSet(r.get("blocks")));
                if (r.get("speed") != null) {
                    rule.addProperty("speed_bits", bitsOf((float) number(r.get("speed"))));
                }
                if (r.get("correct_for_drops") != null) {
                    rule.addProperty("correct", number(r.get("correct_for_drops")) != 0);
                }
                rules.add(rule);
            }
        }
        o.add("rules", rules);
        return o;
    }

    private static JsonObject readBlockSet(Tag tag) {
        JsonObject o = new JsonObject();
        if (tag instanceof StringTag s && s.getAsString().startsWith("#")) {
            o.addProperty("tag", id(s.getAsString().substring(1)));
            return o;
        }
        JsonArray blocks = new JsonArray();
        List<Tag> names = tag instanceof ListTag list ? list : List.of(tag);
        for (Tag name : names) {
            JsonArray pair = new JsonArray();
            pair.add(id(((StringTag) name).getAsString()));
            pair.add(-1);
            blocks.add(pair);
        }
        o.add("blocks", blocks);
        return o;
    }

    private static JsonObject readEquippable(CompoundTag c) {
        JsonObject o = new JsonObject();
        o.addProperty("slot", Math.max(0, java.util.Arrays.asList(SLOTS).indexOf(string(c, "slot"))));
        copy(c, "equip_sound", o, "equip_sound");
        copy(c, "asset_id", o, "asset");
        copy(c, "camera_overlay", o, "camera_overlay");
        copy(c, "shearing_sound", o, "shearing_sound");
        if (c.get("allowed_entities") != null) {
            o.add("allowed", readBlockSet(c.get("allowed_entities")));
        }
        for (String key : List.of("dispensable", "swappable", "damage_on_hurt")) {
            o.addProperty(key, c.get(key) == null || number(c.get(key)) != 0);
        }
        for (String key : List.of("equip_on_interact", "can_be_sheared")) {
            o.addProperty(key, c.get(key) != null && number(c.get(key)) != 0);
        }
        return o;
    }

    // ---------------------------------------------------------------- мелочи

    private static void text(JsonObject from, String key, CompoundTag to, String as) {
        if (from.has(key) && !from.get(key).isJsonNull()) {
            to.putString(as, from.get(key).getAsString());
        }
    }

    private static void copy(CompoundTag from, String key, JsonObject to, String as) {
        if (from.get(key) instanceof StringTag s) {
            to.addProperty(as, s.getAsString());
        }
    }

    private static String string(CompoundTag c, String key) {
        return c.get(key) instanceof StringTag s ? s.getAsString() : "";
    }

    static double number(Tag tag) {
        return switch (tag) {
            case ByteTag t -> t.getAsByte();
            case ShortTag t -> t.getAsShort();
            case IntTag t -> t.getAsInt();
            case LongTag t -> t.getAsLong();
            case FloatTag t -> t.getAsFloat();
            case DoubleTag t -> t.getAsDouble();
            case null, default -> throw new IllegalArgumentException("Not a number: " + tag);
        };
    }

    static float bits(JsonObject o, String key, float fallback) {
        return o.has(key) && !o.get(key).isJsonNull() ? Float.intBitsToFloat((int) o.get(key).getAsLong()) : fallback;
    }

    static long bitsOf(float value) {
        return Integer.toUnsignedLong(Float.floatToIntBits(value));
    }

    static boolean flag(JsonObject o, String key, boolean fallback) {
        return o.has(key) && !o.get(key).isJsonNull() ? o.get(key).getAsBoolean() : fallback;
    }

    private static ListTag strings(JsonArray array) {
        ListTag list = new ListTag();
        array.forEach(e -> list.add(StringTag.valueOf(e.getAsString())));
        return list;
    }

    static int[] ints(JsonElement e) {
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

    /** NBT в JSON строки Rust (числа — числами, даже байты). */
    static JsonElement json(Tag tag) {
        if (tag instanceof ByteTag b) {
            return new JsonPrimitive(b.getAsByte());
        }
        if (tag instanceof CompoundTag c) {
            JsonObject o = new JsonObject();
            for (String key : c.keySet()) {
                o.add(key, json(c.get(key)));
            }
            return o;
        }
        if (tag instanceof ListTag list) {
            JsonArray a = new JsonArray();
            list.forEach(e -> a.add(json(e)));
            return a;
        }
        return ItemNbtCodec.tagToJson(tag);
    }

    /** Значение из SNBT. */
    static Tag value(String snbt) {
        return ((CompoundTag) net.minecraft.nbt.TagParser.parseTag("{v:" + snbt + "}")).get("v");
    }

    static CompoundTag compound(String snbt) {
        return (CompoundTag) net.minecraft.nbt.TagParser.parseTag(snbt);
    }

    /** SNBT одного значения. */
    static String snbt(Tag tag) {
        CompoundTag wrap = new CompoundTag();
        wrap.put("v", tag);
        String s = wrap.toString();
        return s.substring(3, s.length() - 1);
    }

    static Map<String, Tag> entries(CompoundTag c) {
        Map<String, Tag> out = new java.util.TreeMap<>();
        for (String key : c.keySet()) {
            out.put(key, c.get(key));
        }
        return out;
    }
}
