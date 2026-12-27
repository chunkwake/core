package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonPrimitive;
import com.google.common.base.Preconditions;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.Color;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.Sound;
import org.bukkit.Tag;
import org.bukkit.configuration.serialization.ConfigurationSerializable;
import org.bukkit.configuration.serialization.SerializableAs;
import org.bukkit.entity.EntityType;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.meta.components.CustomModelDataComponent;
import org.bukkit.inventory.meta.components.EquippableComponent;
import org.bukkit.inventory.meta.components.FoodComponent;
import org.bukkit.inventory.meta.components.JukeboxPlayableComponent;
import org.bukkit.inventory.meta.components.ToolComponent;
import org.bukkit.inventory.meta.components.UseCooldownComponent;

/**
 * Компоненты {@code ItemMeta} (еда, инструмент, экипировка…). Как у CraftBukkit,
 * это копии: правки попадают в мету только через сеттер. Хранят тот же JSON,
 * что строка Rust.
 */
public final class ItemMetaParts {
    private ItemMetaParts() {
    }

    /** Базовый компонент над JSON строки. */
    abstract static class Part implements ConfigurationSerializable {
        final JsonObject json;

        Part(JsonObject json) {
            this.json = json;
        }

        @Override public boolean equals(Object o) {
            return o != null && o.getClass() == getClass() && ((Part) o).json.equals(json);
        }

        @Override public int hashCode() {
            return json.hashCode();
        }

        @Override public String toString() {
            return getClass().getSimpleName() + json;
        }
    }

    private static <T> T get(Map<?, ?> map, String key, Class<T> type, boolean required) {
        Object value = map.get(key);
        if (value == null) {
            if (required) {
                throw new java.util.NoSuchElementException(map + " does not contain " + key);
            }
            return null;
        }
        if (type == Float.class && value instanceof Number n) {
            return type.cast(n.floatValue());
        }
        if (type == Integer.class && value instanceof Number n) {
            return type.cast(n.intValue());
        }
        Preconditions.checkArgument(type.isInstance(value), "%s(%s) is not a valid %s", key, value, type);
        return type.cast(value);
    }

    private static boolean bool(Map<?, ?> map, String key, boolean fallback) {
        Boolean value = get(map, key, Boolean.class, false);
        return value == null ? fallback : value;
    }

    private static String text(JsonObject o, String key) {
        return o.has(key) && !o.get(key).isJsonNull() ? o.get(key).getAsString() : null;
    }

    private static NamespacedKey key(JsonObject o, String key) {
        String s = text(o, key);
        return s == null ? null : NamespacedKey.fromString(s);
    }

    private static void put(JsonObject o, String key, Object value) {
        if (value == null) {
            o.remove(key);
        } else {
            o.addProperty(key, value.toString());
        }
    }

    // ---------------------------------------------------------------- еда

    @SerializableAs("Food")
    public static final class Food extends Part implements FoodComponent {
        Food(JsonObject json) {
            super(json);
        }

        static JsonObject empty() {
            JsonObject o = new JsonObject();
            o.addProperty("nutrition", 0);
            o.addProperty("saturation_bits", 0L);
            o.addProperty("can_always_eat", false);
            return o;
        }

        public static Food deserialize(Map<String, Object> map) {
            Food food = new Food(empty());
            food.setNutrition(get(map, "nutrition", Integer.class, true));
            food.setSaturation(get(map, "saturation", Float.class, true));
            food.setCanAlwaysEat(bool(map, "can-always-eat", false));
            return food;
        }

        @Override public Map<String, Object> serialize() {
            Map<String, Object> out = new LinkedHashMap<>();
            out.put("nutrition", getNutrition());
            out.put("saturation", getSaturation());
            out.put("can-always-eat", canAlwaysEat());
            return out;
        }

        @Override public int getNutrition() { return json.get("nutrition").getAsInt(); }

        @Override public void setNutrition(int nutrition) {
            Preconditions.checkArgument(nutrition >= 0, "nutrition cannot be negative");
            json.addProperty("nutrition", nutrition);
        }

        @Override public float getSaturation() { return ItemWire.bits(json, "saturation_bits", 0f); }

        @Override public void setSaturation(float saturation) {
            json.addProperty("saturation_bits", ItemWire.bitsOf(saturation));
        }

        @Override public boolean canAlwaysEat() { return ItemWire.flag(json, "can_always_eat", false); }

        @Override public void setCanAlwaysEat(boolean value) { json.addProperty("can_always_eat", value); }
    }

    // ---------------------------------------------------------------- перезарядка

    @SerializableAs("UseCooldown")
    public static final class UseCooldown extends Part implements UseCooldownComponent {
        UseCooldown(JsonObject json) {
            super(json);
        }

        static JsonObject empty() {
            JsonObject o = new JsonObject();
            o.addProperty("seconds_bits", ItemWire.bitsOf(1f));
            return o;
        }

        public static UseCooldown deserialize(Map<String, Object> map) {
            UseCooldown c = new UseCooldown(empty());
            c.setCooldownSeconds(get(map, "seconds", Float.class, true));
            String group = get(map, "cooldown-group", String.class, false);
            c.setCooldownGroup(group == null ? null : NamespacedKey.fromString(group));
            return c;
        }

        @Override public Map<String, Object> serialize() {
            Map<String, Object> out = new LinkedHashMap<>();
            out.put("seconds", getCooldownSeconds());
            if (getCooldownGroup() != null) {
                out.put("cooldown-group", getCooldownGroup().toString());
            }
            return out;
        }

        @Override public float getCooldownSeconds() { return ItemWire.bits(json, "seconds_bits", 1f); }

        @Override public void setCooldownSeconds(float seconds) {
            Preconditions.checkArgument(seconds > 0, "cooldown must be positive");
            json.addProperty("seconds_bits", ItemWire.bitsOf(seconds));
        }

        @Override public NamespacedKey getCooldownGroup() { return key(json, "group"); }

        @Override public void setCooldownGroup(NamespacedKey group) { put(json, "group", group); }
    }

    // ---------------------------------------------------------------- экипировка

    private static final EquipmentSlot[] SLOTS = {EquipmentSlot.HAND, EquipmentSlot.FEET, EquipmentSlot.LEGS,
        EquipmentSlot.CHEST, EquipmentSlot.HEAD, EquipmentSlot.OFF_HAND, EquipmentSlot.BODY, EquipmentSlot.SADDLE};

    static int slotId(EquipmentSlot slot) {
        return java.util.Arrays.asList(SLOTS).indexOf(slot);
    }

    static EquipmentSlot slot(int id) {
        return SLOTS[id];
    }

    @SerializableAs("Equippable")
    public static final class Equippable extends Part implements EquippableComponent {
        private static final String EQUIP = "minecraft:item.armor.equip_generic";
        private static final String SHEAR = "minecraft:item.shears.snip";

        Equippable(JsonObject json) {
            super(json);
        }

        static JsonObject empty() {
            JsonObject o = new JsonObject();
            o.addProperty("slot", 4);
            o.addProperty("equip_sound", EQUIP);
            o.addProperty("shearing_sound", SHEAR);
            o.addProperty("dispensable", true);
            o.addProperty("swappable", true);
            o.addProperty("damage_on_hurt", true);
            o.addProperty("equip_on_interact", false);
            o.addProperty("can_be_sheared", false);
            return o;
        }

        public static Equippable deserialize(Map<String, Object> map) {
            Equippable e = new Equippable(empty());
            e.setSlot(EquipmentSlot.valueOf(get(map, "slot", String.class, true)));
            for (String[] pair : new String[][] {{"equip-sound", "equip_sound"}, {"model", "asset"},
                {"camera-overlay", "camera_overlay"}, {"shearing-sound", "shearing_sound"}}) {
                String value = get(map, pair[0], String.class, false);
                if (value != null) {
                    e.json.addProperty(pair[1], NamespacedKey.fromString(value).toString());
                }
            }
            Object allowed = map.get("allowed-entities");
            if (allowed instanceof String s && s.startsWith("#")) {
                e.json.add("allowed", tagSet(s.substring(1)));
            } else if (allowed instanceof Collection<?> list) {
                e.json.add("allowed", keySet(list.stream().map(String::valueOf).toList()));
            } else if (allowed instanceof String s) {
                e.json.add("allowed", keySet(List.of(s)));
            }
            e.setDispensable(bool(map, "dispensable", true));
            e.setSwappable(bool(map, "swappable", true));
            e.setDamageOnHurt(bool(map, "damage-on-hurt", true));
            e.setEquipOnInteract(bool(map, "equip-on-interact", false));
            e.setCanBeSheared(bool(map, "can-be-sheared", false));
            return e;
        }

        @Override public Map<String, Object> serialize() {
            Map<String, Object> out = new LinkedHashMap<>();
            out.put("slot", getSlot().name());
            String sound = text(json, "equip_sound");
            if (sound != null) {
                out.put("equip-sound", sound);
            }
            if (getModel() != null) {
                out.put("model", getModel().toString());
            }
            if (getCameraOverlay() != null) {
                out.put("camera-overlay", getCameraOverlay().toString());
            }
            if (json.has("allowed") && json.get("allowed").isJsonObject()) {
                JsonObject set = json.getAsJsonObject("allowed");
                out.put("allowed-entities", set.has("tag") ? "#" + set.get("tag").getAsString() : names(set));
            }
            out.put("dispensable", isDispensable());
            out.put("swappable", isSwappable());
            out.put("damage-on-hurt", isDamageOnHurt());
            out.put("equip-on-interact", isEquipOnInteract());
            out.put("can-be-sheared", canBeSheared());
            String shear = text(json, "shearing_sound");
            if (shear != null && !shear.equals(SHEAR)) {
                out.put("shearing-sound", shear);
            }
            return out;
        }

        @Override public EquipmentSlot getSlot() { return SLOTS[json.get("slot").getAsInt()]; }

        @Override public void setSlot(EquipmentSlot slot) {
            Preconditions.checkArgument(slot != null, "slot must not be null");
            json.addProperty("slot", slotId(slot));
        }

        private Sound sound(String field) {
            NamespacedKey k = key(json, field);
            return k == null ? null : Registry.SOUNDS.get(k);
        }

        /** {@code null} — вернуть ванильный звук, как {@code CraftEquippableComponent}. */
        private void sound(String field, Sound sound, String fallback) {
            put(json, field, sound == null ? NamespacedKey.fromString(fallback)
                    : Registry.SOUNDS.getKeyOrThrow(sound));
        }

        @Override public Sound getEquipSound() { return sound("equip_sound"); }
        @Override public void setEquipSound(Sound sound) { sound("equip_sound", sound, EQUIP); }
        @Override public NamespacedKey getModel() { return key(json, "asset"); }
        @Override public void setModel(NamespacedKey model) { put(json, "asset", model); }
        @Override public NamespacedKey getCameraOverlay() { return key(json, "camera_overlay"); }
        @Override public void setCameraOverlay(NamespacedKey value) { put(json, "camera_overlay", value); }
        @Override public Sound getShearingSound() { return sound("shearing_sound"); }
        @Override public void setShearingSound(Sound sound) { sound("shearing_sound", sound, SHEAR); }

        @Override public Collection<EntityType> getAllowedEntities() {
            if (!json.has("allowed") || !json.get("allowed").isJsonObject()) {
                return null;
            }
            JsonObject set = json.getAsJsonObject("allowed");
            if (set.has("tag")) {
                Tag<EntityType> tag = org.bukkit.Bukkit.getTag(Tag.REGISTRY_ENTITY_TYPES,
                        NamespacedKey.fromString(set.get("tag").getAsString()), EntityType.class);
                return tag == null ? List.of() : new ArrayList<>(tag.getValues());
            }
            List<EntityType> out = new ArrayList<>();
            for (String name : names(set)) {
                NamespacedKey k = NamespacedKey.fromString(name);
                EntityType type = k == null ? null : Registry.ENTITY_TYPE.get(k);
                if (type != null) {
                    out.add(type);
                }
            }
            return out;
        }

        @Override public void setAllowedEntities(EntityType type) {
            setAllowedEntities(type == null ? null : List.of(type));
        }

        @Override public void setAllowedEntities(Collection<EntityType> types) {
            if (types == null) {
                json.remove("allowed");
            } else {
                json.add("allowed", keySet(types.stream().map(t -> t.getKey().toString()).toList()));
            }
        }

        @Override public void setAllowedEntities(Tag<EntityType> tag) {
            if (tag == null) {
                json.remove("allowed");
            } else {
                json.add("allowed", tagSet(tag.getKey().toString()));
            }
        }

        @Override public boolean isDispensable() { return ItemWire.flag(json, "dispensable", true); }
        @Override public void setDispensable(boolean v) { json.addProperty("dispensable", v); }
        @Override public boolean isSwappable() { return ItemWire.flag(json, "swappable", true); }
        @Override public void setSwappable(boolean v) { json.addProperty("swappable", v); }
        @Override public boolean isDamageOnHurt() { return ItemWire.flag(json, "damage_on_hurt", true); }
        @Override public void setDamageOnHurt(boolean v) { json.addProperty("damage_on_hurt", v); }
        @Override public boolean isEquipOnInteract() { return ItemWire.flag(json, "equip_on_interact", false); }
        @Override public void setEquipOnInteract(boolean v) { json.addProperty("equip_on_interact", v); }
        @Override public boolean canBeSheared() { return ItemWire.flag(json, "can_be_sheared", false); }
        @Override public void setCanBeSheared(boolean v) { json.addProperty("can_be_sheared", v); }
    }

    /** Набор ключей в формате строки: {@code {blocks:[[имя,-1]]}}. */
    static JsonObject keySet(List<String> names) {
        JsonArray list = new JsonArray();
        for (String name : names) {
            JsonArray pair = new JsonArray();
            pair.add(name.indexOf(':') < 0 ? "minecraft:" + name : name);
            pair.add(-1);
            list.add(pair);
        }
        JsonObject o = new JsonObject();
        o.add("blocks", list);
        return o;
    }

    static JsonObject tagSet(String tag) {
        JsonObject o = new JsonObject();
        o.addProperty("tag", tag);
        return o;
    }

    static List<String> names(JsonObject set) {
        List<String> out = new ArrayList<>();
        if (set.has("blocks")) {
            for (JsonElement e : set.getAsJsonArray("blocks")) {
                out.add(e.getAsJsonArray().get(0).getAsString());
            }
        }
        return out;
    }

    // ---------------------------------------------------------------- инструмент

    @SerializableAs("Tool")
    public static final class ToolPart extends Part implements ToolComponent {
        ToolPart(JsonObject json) {
            super(json);
        }

        static JsonObject empty() {
            JsonObject o = new JsonObject();
            o.addProperty("default_speed_bits", ItemWire.bitsOf(1f));
            o.addProperty("damage_per_block", 0);
            o.addProperty("creative", true);
            o.add("rules", new JsonArray());
            return o;
        }

        public static ToolPart deserialize(Map<String, Object> map) {
            ToolPart tool = new ToolPart(empty());
            tool.setDefaultMiningSpeed(get(map, "default-mining-speed", Float.class, true));
            tool.setDamagePerBlock(get(map, "damage-per-block", Integer.class, true));
            Object rules = map.get("rules");
            if (rules instanceof Iterable<?> list) {
                List<ToolComponent.ToolRule> out = new ArrayList<>();
                for (Object rule : list) {
                    Preconditions.checkArgument(rule instanceof ToolComponent.ToolRule, "Invalid rule %s", rule);
                    out.add((ToolComponent.ToolRule) rule);
                }
                tool.setRules(out);
            }
            return tool;
        }

        @Override public Map<String, Object> serialize() {
            Map<String, Object> out = new LinkedHashMap<>();
            out.put("default-mining-speed", getDefaultMiningSpeed());
            out.put("damage-per-block", getDamagePerBlock());
            out.put("rules", getRules());
            return out;
        }

        @Override public float getDefaultMiningSpeed() { return ItemWire.bits(json, "default_speed_bits", 1f); }

        @Override public void setDefaultMiningSpeed(float speed) {
            json.addProperty("default_speed_bits", ItemWire.bitsOf(speed));
        }

        @Override public int getDamagePerBlock() { return json.get("damage_per_block").getAsInt(); }

        @Override public void setDamagePerBlock(int damage) {
            Preconditions.checkArgument(damage >= 0, "damage cannot be negative");
            json.addProperty("damage_per_block", damage);
        }

        @Override public List<ToolComponent.ToolRule> getRules() {
            List<ToolComponent.ToolRule> out = new ArrayList<>();
            for (JsonElement e : json.getAsJsonArray("rules")) {
                out.add(new Rule(e.getAsJsonObject().deepCopy()));
            }
            return out;
        }

        @Override public void setRules(List<ToolComponent.ToolRule> rules) {
            Preconditions.checkArgument(rules != null, "rules must not be null");
            JsonArray out = new JsonArray();
            rules.forEach(r -> out.add(((Rule) r).json.deepCopy()));
            json.add("rules", out);
        }

        private ToolComponent.ToolRule add(JsonObject blocks, Float speed, Boolean correct) {
            Rule rule = new Rule(new JsonObject());
            rule.json.add("blocks", blocks);
            rule.setSpeed(speed);
            rule.setCorrectForDrops(correct);
            json.getAsJsonArray("rules").add(rule.json.deepCopy());
            return rule;
        }

        @Override public ToolComponent.ToolRule addRule(Material block, Float speed, Boolean correct) {
            Preconditions.checkArgument(block != null && block.isBlock(), "block must be a block type");
            return add(keySet(List.of(block.getKey().toString())), speed, correct);
        }

        @Override public ToolComponent.ToolRule addRule(Collection<Material> blocks, Float speed, Boolean correct) {
            blocks.forEach(b -> Preconditions.checkArgument(b.isBlock(), "blocks contains non-block type: %s", b));
            return add(keySet(blocks.stream().map(b -> b.getKey().toString()).toList()), speed, correct);
        }

        @Override public ToolComponent.ToolRule addRule(Tag<Material> tag, Float speed, Boolean correct) {
            Preconditions.checkArgument(tag != null, "tag must not be null");
            return add(tagSet(tag.getKey().toString()), speed, correct);
        }

        @Override public boolean removeRule(ToolComponent.ToolRule rule) {
            Preconditions.checkArgument(rule != null, "rule must not be null");
            JsonArray rules = json.getAsJsonArray("rules");
            return rules.remove(((Rule) rule).json);
        }
    }

    @SerializableAs("ToolRule")
    public static final class Rule extends Part implements ToolComponent.ToolRule {
        Rule(JsonObject json) {
            super(json);
        }

        public static Rule deserialize(Map<String, Object> map) {
            Rule rule = new Rule(new JsonObject());
            Object blocks = map.get("blocks");
            if (blocks instanceof String s && s.startsWith("#")) {
                rule.json.add("blocks", tagSet(s.substring(1)));
            } else if (blocks instanceof Collection<?> list) {
                rule.json.add("blocks", keySet(list.stream().map(String::valueOf).toList()));
            } else {
                Preconditions.checkArgument(blocks instanceof String, "blocks is required");
                rule.json.add("blocks", keySet(List.of((String) blocks)));
            }
            rule.setSpeed(get(map, "speed", Float.class, false));
            rule.setCorrectForDrops(get(map, "correct-for-drops", Boolean.class, false));
            return rule;
        }

        @Override public Map<String, Object> serialize() {
            Map<String, Object> out = new LinkedHashMap<>();
            JsonObject set = json.getAsJsonObject("blocks");
            out.put("blocks", set.has("tag") ? "#" + set.get("tag").getAsString() : names(set));
            if (getSpeed() != null) {
                out.put("speed", getSpeed());
            }
            if (isCorrectForDrops() != null) {
                out.put("correct-for-drops", isCorrectForDrops());
            }
            return out;
        }

        @Override public Collection<Material> getBlocks() {
            JsonObject set = json.getAsJsonObject("blocks");
            if (set.has("tag")) {
                Tag<Material> tag = org.bukkit.Bukkit.getTag(Tag.REGISTRY_BLOCKS,
                        NamespacedKey.fromString(set.get("tag").getAsString()), Material.class);
                return tag == null ? List.of() : new ArrayList<>(tag.getValues());
            }
            return names(set).stream().map(Material::matchMaterial).filter(java.util.Objects::nonNull)
                    .collect(java.util.stream.Collectors.toList());
        }

        @Override public void setBlocks(Material block) {
            Preconditions.checkArgument(block != null && block.isBlock(), "block must be a block type");
            json.add("blocks", keySet(List.of(block.getKey().toString())));
        }

        @Override public void setBlocks(Collection<Material> blocks) {
            blocks.forEach(b -> Preconditions.checkArgument(b.isBlock(), "blocks contains non-block type: %s", b));
            json.add("blocks", keySet(blocks.stream().map(b -> b.getKey().toString()).toList()));
        }

        @Override public void setBlocks(Tag<Material> tag) {
            Preconditions.checkArgument(tag != null, "tag must not be null");
            json.add("blocks", tagSet(tag.getKey().toString()));
        }

        @Override public Float getSpeed() {
            return json.has("speed_bits") && !json.get("speed_bits").isJsonNull()
                    ? ItemWire.bits(json, "speed_bits", 1f) : null;
        }

        @Override public void setSpeed(Float speed) {
            if (speed == null) {
                json.remove("speed_bits");
            } else {
                Preconditions.checkArgument(speed > 0, "speed must be positive");
                json.addProperty("speed_bits", ItemWire.bitsOf(speed));
            }
        }

        @Override public Boolean isCorrectForDrops() {
            return json.has("correct") && !json.get("correct").isJsonNull() ? json.get("correct").getAsBoolean() : null;
        }

        @Override public void setCorrectForDrops(Boolean correct) {
            if (correct == null) {
                json.remove("correct");
            } else {
                json.addProperty("correct", correct);
            }
        }
    }

    // ---------------------------------------------------------------- проигрыватель

    @SerializableAs("JukeboxPlayable")
    public static final class Jukebox extends Part implements JukeboxPlayableComponent {
        Jukebox(JsonObject json) {
            super(json);
        }

        static Jukebox of(String song) {
            JsonObject o = new JsonObject();
            o.addProperty("song", song);
            return new Jukebox(o);
        }

        public static Jukebox deserialize(Map<String, Object> map) {
            return of(get(map, "song", String.class, true));
        }

        @Override public Map<String, Object> serialize() {
            return new LinkedHashMap<>(Map.of("song", getSongKey().toString()));
        }

        @Override public org.bukkit.JukeboxSong getSong() {
            return Registry.JUKEBOX_SONG.get(getSongKey());
        }

        @Override public NamespacedKey getSongKey() { return key(json, "song"); }

        @Override public void setSong(org.bukkit.JukeboxSong song) {
            Preconditions.checkArgument(song != null, "song cannot be null");
            setSongKey(Registry.JUKEBOX_SONG.getKeyOrThrow(song));
        }

        @Override public void setSongKey(NamespacedKey song) {
            Preconditions.checkArgument(song != null, "song cannot be null");
            json.addProperty("song", song.toString());
        }
    }

    // ---------------------------------------------------------------- модель

    @SerializableAs("CustomModelData")
    public static final class ModelData extends Part implements CustomModelDataComponent {
        /** Мета, из которой взят компонент: правки видны ей сразу. */
        Runnable changed = () -> { };

        ModelData(JsonObject json) {
            super(json);
        }

        /** Из значения строки: целое (legacy) или объект. */
        static ModelData of(JsonElement wire) {
            JsonObject o = new JsonObject();
            JsonObject source = wire != null && wire.isJsonObject() ? wire.getAsJsonObject().deepCopy() : new JsonObject();
            for (String key : List.of("floats", "flags", "strings", "colors")) {
                o.add(key, source.has(key) ? source.get(key) : new JsonArray());
            }
            if (wire != null && wire.isJsonPrimitive()) {
                o.getAsJsonArray("floats").add(wire.getAsFloat());
            }
            return new ModelData(o);
        }

        public static ModelData deserialize(Map<String, Object> map) {
            ModelData data = of(null);
            if (map.get("floats") instanceof List<?> floats) {
                data.setFloats(floats.stream().map(n -> ((Number) n).floatValue()).toList());
            }
            if (map.get("flags") instanceof List<?> flags) {
                data.setFlags(flags.stream().map(Boolean.class::cast).toList());
            }
            if (map.get("strings") instanceof List<?> strings) {
                data.setStrings(strings.stream().map(String::valueOf).toList());
            }
            if (map.get("colors") instanceof List<?> colors) {
                data.setColors(colors.stream().map(Color.class::cast).toList());
            }
            return data;
        }

        @Override public Map<String, Object> serialize() {
            Map<String, Object> out = new LinkedHashMap<>();
            out.put("floats", getFloats());
            out.put("flags", getFlags());
            out.put("strings", getStrings());
            out.put("colors", getColors());
            return out;
        }

        private <T> List<T> list(String key, java.util.function.Function<JsonElement, T> read) {
            List<T> out = new ArrayList<>();
            json.getAsJsonArray(key).forEach(e -> out.add(read.apply(e)));
            return java.util.Collections.unmodifiableList(out);
        }

        private <T> void set(String key, List<T> values, java.util.function.Function<T, JsonPrimitive> write) {
            JsonArray out = new JsonArray();
            values.forEach(v -> out.add(write.apply(v)));
            json.add(key, out);
            changed.run();
        }

        @Override public List<Float> getFloats() { return list("floats", JsonElement::getAsFloat); }
        @Override public void setFloats(List<Float> v) { set("floats", v, f -> new JsonPrimitive((double) f)); }
        @Override public List<Boolean> getFlags() { return list("flags", JsonElement::getAsBoolean); }
        @Override public void setFlags(List<Boolean> v) { set("flags", v, JsonPrimitive::new); }
        @Override public List<String> getStrings() { return list("strings", JsonElement::getAsString); }
        @Override public void setStrings(List<String> v) { set("strings", v, JsonPrimitive::new); }

        @Override public List<Color> getColors() {
            return list("colors", e -> Color.fromRGB(e.getAsInt() & 0xffffff));
        }

        @Override public void setColors(List<Color> v) { set("colors", v, c -> new JsonPrimitive(c.asRGB())); }
    }
}
