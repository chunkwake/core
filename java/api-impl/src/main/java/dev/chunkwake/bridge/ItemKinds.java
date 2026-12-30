package dev.chunkwake.bridge;

import com.google.common.base.Preconditions;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.md_5.bungee.api.chat.BaseComponent;
import net.minecraft.nbt.ByteTag;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.IntArrayTag;
import net.minecraft.nbt.IntTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.StringTag;
import net.minecraft.nbt.Tag;
import org.bukkit.Color;
import org.bukkit.DyeColor;
import org.bukkit.FireworkEffect;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.block.banner.Pattern;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.entity.EntityType;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.*;
import org.bukkit.inventory.meta.trim.ArmorTrim;
import org.bukkit.inventory.meta.trim.TrimMaterial;
import org.bukkit.inventory.meta.trim.TrimPattern;
import org.bukkit.potion.PotionData;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.potion.PotionType;

/**
 * Виды меты по материалу — та же таблица, что {@code CraftItemMetas}: плагины
 * приводят {@code getItemMeta()} к подынтерфейсу без проверок.
 */
@SuppressWarnings("deprecation")
final class ItemKinds {
    private ItemKinds() {
    }

    static {
        ItemMetaSerialization.register();
    }

    private static final Set<String> HEADS = Set.of("CREEPER_HEAD", "DRAGON_HEAD", "PIGLIN_HEAD", "PLAYER_HEAD",
            "SKELETON_SKULL", "WITHER_SKELETON_SKULL", "ZOMBIE_HEAD");

    /** Блоки с блок-сущностью ({@code BlockEntityTypes}); головы и знамёна разобраны выше. */
    private static final java.util.regex.Pattern BLOCK_ENTITY = java.util.regex.Pattern.compile(
            "FURNACE|BLAST_FURNACE|SMOKER|CHEST|TRAPPED_CHEST|ENDER_CHEST|.*COPPER_CHEST|JUKEBOX|DISPENSER|DROPPER|"
            + ".*_SIGN|SPAWNER|CREAKING_HEART|BREWING_STAND|ENCHANTING_TABLE|END_PORTAL|BEACON|DAYLIGHT_DETECTOR|HOPPER|"
            + "COMPARATOR|STRUCTURE_BLOCK|END_GATEWAY|(CHAIN_|REPEATING_)?COMMAND_BLOCK|(.*_)?SHULKER_BOX|CONDUIT|BARREL|"
            + "LECTERN|BELL|JIGSAW|(SOUL_)?CAMPFIRE|BEEHIVE|BEE_NEST|(CALIBRATED_)?SCULK_SENSOR|SCULK_CATALYST|"
            + "SCULK_SHRIEKER|CHISELED_BOOKSHELF|.*_SHELF|SUSPICIOUS_SAND|SUSPICIOUS_GRAVEL|DECORATED_POT|CRAFTER|"
            + "TRIAL_SPAWNER|VAULT|TEST_BLOCK|TEST_INSTANCE_BLOCK|.*COPPER_GOLEM_STATUE|POTENT_SULFUR");

    /** Вид меты по предмету: имя разбирается один раз, а не на каждый {@code getItemMeta}. */
    @SuppressWarnings({"unchecked", "rawtypes"})
    private static final java.util.function.BiFunction<Material, StackImpl.Data, ItemMetaImpl>[] KINDS =
            new java.util.function.BiFunction[Material.values().length];

    /** Мета стопки типа {@code type} над {@code data} (без копии); для воздуха — {@code null}. */
    static ItemMetaImpl create(Material type, StackImpl.Data data) {
        if (type == null || type == Material.AIR || type == Material.CAVE_AIR || type == Material.VOID_AIR) {
            return null;
        }
        var kind = KINDS[type.ordinal()];
        if (kind == null) {
            kind = kind(type.name());
            KINDS[type.ordinal()] = kind;
        }
        return kind.apply(type, data);
    }

    private static java.util.function.BiFunction<Material, StackImpl.Data, ItemMetaImpl> kind(String name) {
        if (HEADS.contains(name)) {
            return SkullMetaImpl::new;
        }
        if (name.matches("(CHAINMAIL|DIAMOND|GOLDEN|IRON|NETHERITE|COPPER)_(HELMET|CHESTPLATE|LEGGINGS|BOOTS)")
                || name.equals("TURTLE_HELMET")) {
            return Armor::new;
        }
        if (name.matches("LEATHER_(HELMET|CHESTPLATE|LEGGINGS|BOOTS)") || name.equals("WOLF_ARMOR")) {
            return ColorableArmor::new;
        }
        if (name.endsWith("_BANNER") && !name.startsWith("LEGACY_")) {
            return Banner::new;
        }
        if (name.endsWith("_SPAWN_EGG")) {
            return SpawnEgg::new;
        }
        if (name.equals("BUNDLE") || name.endsWith("_BUNDLE")) {
            return Bundle::new;
        }
        return switch (name) {
            case "WRITTEN_BOOK" -> Book::new;
            case "WRITABLE_BOOK" -> Book::new;
            case "LEATHER_HORSE_ARMOR" -> Leather::new;
            case "POTION", "SPLASH_POTION", "LINGERING_POTION", "TIPPED_ARROW" -> Potion::new;
            case "FILLED_MAP" -> Map_::new;
            case "FIREWORK_ROCKET" -> Firework::new;
            case "FIREWORK_STAR" -> Charge::new;
            case "ENCHANTED_BOOK" -> EnchantedBook::new;
            case "ARMOR_STAND" -> ArmorStand::new;
            case "KNOWLEDGE_BOOK" -> KnowledgeBook::new;
            case "SHIELD" -> Shield::new;
            case "TROPICAL_FISH_BUCKET" -> TropicalFishBucket::new;
            case "AXOLOTL_BUCKET" -> AxolotlBucket::new;
            case "CROSSBOW" -> Crossbow::new;
            case "SUSPICIOUS_STEW" -> Stew::new;
            case "COMPASS" -> Compass::new;
            case "GOAT_HORN" -> Horn::new;
            case "OMINOUS_BOTTLE" -> Ominous::new;
            default -> !name.startsWith("LEGACY_") && BLOCK_ENTITY.matcher(name).matches()
                    ? BlockStateKind::new : ItemMetaImpl::new;
        };
    }

    // ---------------------------------------------------------------- общие помощники

    /** Компонент, который строка Rust не знает: хранится как SNBT. */
    static Tag component(StackImpl.Data data, String key) {
        JsonElement all = data.extra.get(ItemWire.UNKNOWN);
        if (all == null || !all.getAsJsonObject().has(key)) {
            return null;
        }
        return ItemWire.value(all.getAsJsonObject().get(key).getAsString());
    }

    static void component(StackImpl.Data data, String key, Tag value) {
        JsonObject all = data.extra.has(ItemWire.UNKNOWN)
                ? data.extra.getAsJsonObject(ItemWire.UNKNOWN) : new JsonObject();
        if (value == null) {
            all.remove(key);
        } else {
            all.addProperty(key, ItemWire.snbt(value));
        }
        if (all.size() == 0) {
            data.extra.remove(ItemWire.UNKNOWN);
        } else {
            data.extra.add(ItemWire.UNKNOWN, all);
        }
    }

    private static String text(StackImpl.Data data, String key) {
        return component(data, key) instanceof StringTag s ? s.getAsString() : null;
    }

    private static <E extends Enum<E>> E named(Class<E> type, String key) {
        if (key == null) {
            return null;
        }
        String name = key.substring(key.indexOf(':') + 1).toUpperCase(java.util.Locale.ROOT);
        try {
            return Enum.valueOf(type, name);
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    private static StringTag name(Enum<?> value) {
        return value == null ? null : StringTag.valueOf("minecraft:" + value.name().toLowerCase(java.util.Locale.ROOT));
    }

    private static List<ItemStack> stacks(StackImpl.Data data, String key) {
        List<ItemStack> out = new ArrayList<>();
        if (data.extra.has(key)) {
            for (JsonElement e : data.extra.getAsJsonArray(key)) {
                ItemStack stack = ItemWire.nested(e);
                if (stack != null) {
                    out.add(stack);
                }
            }
        }
        return out;
    }

    private static void stacks(StackImpl.Data data, String key, List<ItemStack> items) {
        JsonArray out = new JsonArray();
        if (items != null) {
            items.stream().filter(s -> s != null && !s.isEmpty()).forEach(s -> out.add(ItemWire.nested(s)));
        }
        if (out.isEmpty()) {
            data.extra.remove(key);
        } else {
            data.extra.add(key, out);
        }
    }

    private static PotionEffectType effectType(String key) {
        NamespacedKey k = NamespacedKey.fromString(key);
        return k == null ? null : Registry.MOB_EFFECT.get(k);
    }

    // ---------------------------------------------------------------- броня и цвет

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static class Armor extends ItemMetaImpl implements ArmorMeta {
        Armor(Material type, StackImpl.Data data) { super(type, data); }

        @Override public boolean hasTrim() { return data.trimMaterial != null && data.trimPattern != null; }

        @Override public ArmorTrim getTrim() {
            if (!hasTrim()) {
                return null;
            }
            TrimMaterial material = Registry.TRIM_MATERIAL.get(NamespacedKey.fromString(data.trimMaterial));
            TrimPattern pattern = Registry.TRIM_PATTERN.get(NamespacedKey.fromString(data.trimPattern));
            return material == null || pattern == null ? null : new ArmorTrim(material, pattern);
        }

        @Override public void setTrim(ArmorTrim trim) {
            data.trimMaterial = trim == null ? null : Registry.TRIM_MATERIAL.getKeyOrThrow(trim.getMaterial()).toString();
            data.trimPattern = trim == null ? null : Registry.TRIM_PATTERN.getKeyOrThrow(trim.getPattern()).toString();
        }

        @Override String metaType() { return "ARMOR"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasTrim()) {
                Map<String, Object> trim = new LinkedHashMap<>();
                trim.put("material", data.trimMaterial);
                trim.put("pattern", data.trimPattern);
                out.put("trim", trim);
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            Object value = map.get("trim");
            Map<?, ?> trim = value instanceof org.bukkit.configuration.ConfigurationSection s ? s.getValues(false)
                    : value instanceof Map<?, ?> m ? m : null;
            if (trim != null && trim.get("material") != null && trim.get("pattern") != null) {
                data.trimMaterial = trim.get("material").toString();
                data.trimPattern = trim.get("pattern").toString();
            }
        }

        @Override public Armor clone() { return (Armor) super.clone(); }
    }

    private static final Color DEFAULT_LEATHER = Color.fromRGB(0xA06540);

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static class Leather extends ItemMetaImpl implements LeatherArmorMeta {
        Leather(Material type, StackImpl.Data data) { super(type, data); }

        @Override public Color getColor() {
            return data.dyedColor == null ? DEFAULT_LEATHER : Color.fromRGB(data.dyedColor & 0xffffff);
        }

        @Override public void setColor(Color color) { data.dyedColor = color == null ? null : color.asRGB(); }
        @Override public boolean isDyed() { return data.dyedColor != null; }
        @Override String metaType() { return "LEATHER_ARMOR"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (isDyed()) {
                out.put("color", getColor());
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("color") instanceof Color color) {
                setColor(color);
            }
        }

        @Override public Leather clone() { return (Leather) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class ColorableArmor extends Armor implements ColorableArmorMeta {
        ColorableArmor(Material type, StackImpl.Data data) { super(type, data); }

        @Override public Color getColor() {
            return data.dyedColor == null ? DEFAULT_LEATHER : Color.fromRGB(data.dyedColor & 0xffffff);
        }

        @Override public void setColor(Color color) { data.dyedColor = color == null ? null : color.asRGB(); }
        @Override public boolean isDyed() { return data.dyedColor != null; }
        @Override String metaType() { return "COLORABLE_ARMOR"; }

        @Override void serializeKind(Map<String, Object> out) {
            super.serializeKind(out);
            if (isDyed()) {
                out.put("color", getColor());
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            super.deserializeKind(map);
            if (map.get("color") instanceof Color color) {
                setColor(color);
            }
        }

        @Override public ColorableArmor clone() { return (ColorableArmor) super.clone(); }
    }

    // ---------------------------------------------------------------- зелья

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Potion extends ItemMetaImpl implements PotionMeta {
        Potion(Material type, StackImpl.Data data) { super(type, data); }

        @Override public void setBasePotionData(PotionData value) {
            if (value == null) {
                setBasePotionType(null);
                return;
            }
            String key = value.getType().getKey().getKey();
            String prefix = value.isExtended() ? "long_" : value.isUpgraded() ? "strong_" : "";
            data.potion = "minecraft:" + prefix + key;
        }

        @Override public PotionData getBasePotionData() {
            PotionType type = getBasePotionType();
            if (type == null) {
                return null;
            }
            String key = type.getKey().getKey();
            String base = key.replaceFirst("^(long|strong)_", "");
            PotionType plain = Registry.POTION.get(NamespacedKey.minecraft(base));
            return new PotionData(plain == null ? type : plain, key.startsWith("long_"), key.startsWith("strong_"));
        }

        @Override public void setBasePotionType(PotionType value) {
            data.potion = value == null ? null : value.getKey().toString();
        }

        @Override public PotionType getBasePotionType() {
            return data.potion == null ? null : Registry.POTION.get(NamespacedKey.fromString(data.potion));
        }

        @Override public boolean hasBasePotionType() { return data.potion != null; }
        @Override public boolean hasCustomEffects() { return !data.potionEffects.isEmpty(); }

        @Override public List<PotionEffect> getCustomEffects() {
            List<PotionEffect> out = new ArrayList<>();
            for (StackImpl.Data.EffectData e : data.potionEffects) {
                PotionEffectType type = effectType(e.effect());
                if (type != null) {
                    out.add(new PotionEffect(type, e.duration(), e.amplifier(), e.ambient(), e.particles(), e.icon()));
                }
            }
            return java.util.Collections.unmodifiableList(out);
        }

        @Override public List<PotionEffect> getAllEffects() {
            List<PotionEffect> out = new ArrayList<>();
            PotionType base = getBasePotionType();
            if (base != null) {
                out.addAll(base.getPotionEffects());
            }
            out.addAll(getCustomEffects());
            return java.util.Collections.unmodifiableList(out);
        }

        private int indexOf(PotionEffectType type) {
            String key = type.getKey().toString();
            for (int i = 0; i < data.potionEffects.size(); i++) {
                if (data.potionEffects.get(i).effect().equals(key)) {
                    return i;
                }
            }
            return -1;
        }

        @Override public boolean addCustomEffect(PotionEffect effect, boolean overwrite) {
            Preconditions.checkArgument(effect != null, "Potion effect cannot be null");
            StackImpl.Data.EffectData value = new StackImpl.Data.EffectData(effect.getType().getKey().toString(),
                    effect.getAmplifier(), effect.getDuration(), effect.isAmbient(), effect.hasParticles(),
                    effect.hasIcon());
            int index = indexOf(effect.getType());
            if (index < 0) {
                return data.potionEffects.add(value);
            }
            StackImpl.Data.EffectData old = data.potionEffects.get(index);
            if (!overwrite || old.amplifier() == value.amplifier() && old.duration() == value.duration()
                    && old.ambient() == value.ambient()) {
                return false;
            }
            data.potionEffects.set(index, value);
            return true;
        }

        @Override public boolean removeCustomEffect(PotionEffectType type) {
            Preconditions.checkArgument(type != null, "Potion effect type cannot be null");
            int index = indexOf(type);
            if (index >= 0) {
                data.potionEffects.remove(index);
            }
            return index >= 0;
        }

        @Override public boolean hasCustomEffect(PotionEffectType type) { return indexOf(type) >= 0; }

        @Override public boolean setMainEffect(PotionEffectType type) {
            int index = indexOf(type);
            if (index <= 0) {
                return false;
            }
            java.util.Collections.swap(data.potionEffects, 0, index);
            return true;
        }

        @Override public boolean clearCustomEffects() {
            boolean had = hasCustomEffects();
            data.potionEffects.clear();
            return had;
        }

        @Override public boolean hasColor() { return data.potionColor != null; }

        @Override public Color getColor() {
            return data.potionColor == null ? null : Color.fromRGB(data.potionColor & 0xffffff);
        }

        @Override public void setColor(Color color) { data.potionColor = color == null ? null : color.asRGB(); }

        @Override public Color computeEffectiveColor() {
            if (hasColor()) {
                return getColor();
            }
            int r = 0, g = 0, b = 0, total = 0;
            for (PotionEffect effect : getAllEffects()) {
                if (!effect.hasParticles()) {
                    continue;
                }
                Color c = effect.getType().getColor();
                int weight = effect.getAmplifier() + 1;
                r += weight * c.getRed();
                g += weight * c.getGreen();
                b += weight * c.getBlue();
                total += weight;
            }
            return total == 0 ? Color.fromRGB(0x385DC6) : Color.fromRGB(r / total, g / total, b / total);
        }

        @Override public boolean hasCustomPotionName() { return has("potion_name"); }

        @Override public String getCustomPotionName() {
            return has("potion_name") ? get("potion_name").getAsString() : null;
        }

        @Override public void setCustomPotionName(String name) { set("potion_name", name); }
        @Override String metaType() { return "POTION"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (data.potion != null) {
                out.put("potion-type", data.potion);
            }
            if (hasColor()) {
                out.put("custom-color", getColor());
            }
            if (hasCustomPotionName()) {
                out.put("custom-name", getCustomPotionName());
            }
            if (hasCustomEffects()) {
                out.put("custom-effects", new ArrayList<>(getCustomEffects()));
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("potion-type") instanceof String s) {
                data.potion = s.indexOf(':') < 0 ? "minecraft:" + s : s;
            }
            if (map.get("custom-color") instanceof Color color) {
                setColor(color);
            }
            if (map.get("custom-name") instanceof String s) {
                setCustomPotionName(s);
            }
            if (map.get("custom-effects") instanceof List<?> list) {
                list.forEach(e -> {
                    if (e instanceof PotionEffect effect) {
                        addCustomEffect(effect, true);
                    }
                });
            }
        }

        @Override public Potion clone() { return (Potion) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Stew extends ItemMetaImpl implements SuspiciousStewMeta {
        Stew(Material type, StackImpl.Data data) { super(type, data); }

        private JsonArray effects() {
            return has("suspicious_stew_effects") ? get("suspicious_stew_effects").getAsJsonArray() : new JsonArray();
        }

        private void effects(JsonArray effects) {
            set("suspicious_stew_effects", effects.isEmpty() ? null : effects);
        }

        private int indexOf(PotionEffectType type) {
            JsonArray all = effects();
            for (int i = 0; i < all.size(); i++) {
                if (all.get(i).getAsJsonObject().get("effect").getAsString().equals(type.getKey().toString())) {
                    return i;
                }
            }
            return -1;
        }

        @Override public boolean hasCustomEffects() { return !effects().isEmpty(); }

        @Override public List<PotionEffect> getCustomEffects() {
            List<PotionEffect> out = new ArrayList<>();
            for (JsonElement e : effects()) {
                PotionEffectType type = effectType(e.getAsJsonObject().get("effect").getAsString());
                if (type != null) {
                    out.add(new PotionEffect(type, e.getAsJsonObject().get("duration").getAsInt(), 0));
                }
            }
            return java.util.Collections.unmodifiableList(out);
        }

        private boolean add(PotionEffectType type, int duration, boolean overwrite) {
            JsonObject value = new JsonObject();
            value.addProperty("effect", type.getKey().toString());
            value.addProperty("duration", duration);
            JsonArray all = effects();
            int index = indexOf(type);
            if (index < 0) {
                all.add(value);
            } else if (!overwrite || all.get(index).equals(value)) {
                return false;
            } else {
                all.set(index, value);
            }
            effects(all);
            return true;
        }

        @Override public boolean addCustomEffect(PotionEffect effect, boolean overwrite) {
            Preconditions.checkArgument(effect != null, "Potion effect cannot be null");
            return add(effect.getType(), effect.getDuration(), overwrite);
        }

        @Override public boolean addCustomEffect(io.papermc.paper.potion.SuspiciousEffectEntry entry, boolean overwrite) {
            Preconditions.checkArgument(entry != null, "Suspicious effect entry cannot be null");
            return add(entry.effect(), entry.duration(), overwrite);
        }

        @Override public boolean removeCustomEffect(PotionEffectType type) {
            int index = indexOf(type);
            if (index < 0) {
                return false;
            }
            JsonArray all = effects();
            all.remove(index);
            effects(all);
            return true;
        }

        @Override public boolean hasCustomEffect(PotionEffectType type) { return indexOf(type) >= 0; }

        @Override public boolean clearCustomEffects() {
            boolean had = hasCustomEffects();
            data.extra.remove("suspicious_stew_effects");
            return had;
        }

        @Override String metaType() { return "SUSPICIOUS_STEW"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasCustomEffects()) {
                out.put("effects", new ArrayList<>(getCustomEffects()));
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("effects") instanceof List<?> list) {
                list.forEach(e -> {
                    if (e instanceof PotionEffect effect) {
                        addCustomEffect(effect, true);
                    }
                });
            }
        }

        @Override public Stew clone() { return (Stew) super.clone(); }
    }

    // ---------------------------------------------------------------- фейерверки

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Firework extends ItemMetaImpl implements FireworkMeta {
        Firework(Material type, StackImpl.Data data) { super(type, data); }

        private void touch() {
            if (data.fireworkFlight == null) {
                data.fireworkFlight = 0;
            }
        }

        @Override public void addEffect(FireworkEffect effect) {
            Preconditions.checkArgument(effect != null, "FireworkEffect cannot be null");
            Preconditions.checkArgument(data.fireworkShots.size() < 256, "cannot have more than 256 firework effects");
            touch();
            data.fireworkShots.add(StackImpl.Shot.of(effect));
        }

        @Override public void addEffects(FireworkEffect... effects) {
            for (FireworkEffect effect : effects) {
                addEffect(effect);
            }
        }

        @Override public void addEffects(Iterable<FireworkEffect> effects) { effects.forEach(this::addEffect); }

        @Override public List<FireworkEffect> getEffects() {
            return data.fireworkShots.stream().map(StackImpl.Shot::effect).toList();
        }

        @Override public int getEffectsSize() { return data.fireworkShots.size(); }
        @Override public void removeEffect(int index) { data.fireworkShots.remove(index); }
        @Override public void clearEffects() { data.fireworkShots.clear(); }
        @Override public boolean hasEffects() { return !data.fireworkShots.isEmpty(); }
        @Override public boolean hasPower() { return getPower() > 0; }
        @Override public int getPower() { return data.fireworkFlight == null ? 0 : data.fireworkFlight; }

        @Override public void setPower(int power) {
            Preconditions.checkArgument(power >= 0 && power <= 255, "power must be between 0 and 255: %s", power);
            data.fireworkFlight = power;
        }

        @Override String metaType() { return "FIREWORK"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasEffects()) {
                out.put("firework-effects", new ArrayList<>(getEffects()));
            }
            if (data.fireworkFlight != null) {
                out.put("power", getPower());
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("power") instanceof Number n) {
                setPower(n.intValue());
            }
            if (map.get("firework-effects") instanceof Iterable<?> list) {
                list.forEach(e -> addEffect((FireworkEffect) e));
            }
        }

        @Override public Firework clone() { return (Firework) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Charge extends ItemMetaImpl implements FireworkEffectMeta {
        Charge(Material type, StackImpl.Data data) { super(type, data); }

        @Override public void setEffect(FireworkEffect effect) {
            if (effect == null) {
                data.extra.remove("firework_explosion");
                return;
            }
            StackImpl.Shot shot = StackImpl.Shot.of(effect);
            JsonObject o = new JsonObject();
            o.addProperty("shape", shot.shape);
            JsonArray colors = new JsonArray();
            for (int c : shot.colors) {
                colors.add(c);
            }
            JsonArray fade = new JsonArray();
            for (int c : shot.fade) {
                fade.add(c);
            }
            o.add("colors", colors);
            o.add("fade", fade);
            o.addProperty("trail", shot.trail);
            o.addProperty("twinkle", shot.twinkle);
            data.extra.add("firework_explosion", o);
        }

        @Override public boolean hasEffect() { return has("firework_explosion"); }

        @Override public FireworkEffect getEffect() {
            if (!hasEffect()) {
                return null;
            }
            JsonObject o = get("firework_explosion").getAsJsonObject();
            return new StackImpl.Shot(o.get("shape").getAsInt(), ItemWire.ints(o.get("colors")),
                    ItemWire.ints(o.get("fade")), ItemWire.flag(o, "trail", false),
                    ItemWire.flag(o, "twinkle", false)).effect();
        }

        @Override String metaType() { return "FIREWORK_EFFECT"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasEffect()) {
                out.put("firework-effect", getEffect());
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("firework-effect") instanceof FireworkEffect effect) {
                setEffect(effect);
            }
        }

        @Override public Charge clone() { return (Charge) super.clone(); }
    }

    // ---------------------------------------------------------------- книги

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Book extends ItemMetaImpl implements BookMeta {
        Book(Material type, StackImpl.Data data) { super(type, data); }

        private boolean signed() { return type == Material.WRITTEN_BOOK; }

        final BookData book() {
            if (data.book == null || data.book.written != signed()) {
                data.book = new BookData(signed());
            }
            return data.book;
        }

        private List<String> raw() {
            return data.book == null ? List.of() : data.book.pages;
        }

        /** Страница в хранимый вид: у подписанной — JSON компонента. */
        private String store(String legacy) {
            String page = legacy == null ? "" : legacy;
            page = page.length() > BookData.WRITABLE_PAGE_LENGTH && !signed()
                    ? page.substring(0, BookData.WRITABLE_PAGE_LENGTH) : page;
            return signed() ? store(legacyOrEmpty(page)) : page;
        }

        final String store(Component page) {
            return signed() ? GsonComponentSerializer.gson().serialize(page == null ? Component.empty() : page)
                    : legacy(page);
        }

        private static Component legacyOrEmpty(String s) {
            Component c = fromLegacy(s);
            return c == null ? Component.empty() : c;
        }

        final Component component(String stored) {
            return signed() ? GsonComponentSerializer.gson().deserialize(stored) : legacyOrEmpty(stored);
        }

        final void append(String stored) {
            if (book().pages.size() < BookData.MAX_PAGES) {
                data.book.pages.add(stored);
            }
        }

        private int checked(int page) {
            Preconditions.checkArgument(page >= 1 && page <= raw().size(), "Invalid page number (%s)", page);
            return page - 1;
        }

        @Override public boolean hasPages() { return !raw().isEmpty(); }
        @Override public int getPageCount() { return raw().size(); }

        @Override public String getPage(int page) {
            String stored = raw().get(checked(page));
            return signed() ? legacy(component(stored)) : stored;
        }

        @Override public void setPage(int page, String text) {
            int index = checked(page);
            data.book.pages.set(index, store(text));
        }

        @Override public List<String> getPages() {
            List<String> out = new ArrayList<>();
            raw().forEach(p -> out.add(signed() ? legacy(component(p)) : p));
            return java.util.Collections.unmodifiableList(out);
        }

        @Override public void setPages(List<String> pages) {
            book().pages.clear();
            pages.forEach(p -> append(store(p)));
        }

        @Override public void setPages(String... pages) { setPages(java.util.Arrays.asList(pages)); }

        @Override public void addPage(String... pages) {
            for (String page : pages) {
                append(store(page));
            }
        }

        @Override public boolean hasTitle() { return data.book != null && data.book.title != null && !data.book.title.isEmpty(); }
        @Override public String getTitle() { return hasTitle() ? data.book.title : null; }

        @Override public boolean setTitle(String title) {
            if (!signed() || title != null && title.length() > BookData.TITLE_LENGTH) {
                return false;
            }
            book().title = title;
            return true;
        }

        @Override public boolean hasAuthor() { return data.book != null && data.book.author != null && !data.book.author.isEmpty(); }
        @Override public String getAuthor() { return hasAuthor() ? data.book.author : null; }
        @Override public void setAuthor(String author) {
            if (signed()) {
                book().author = author;
            }
        }
        @Override public boolean hasGeneration() { return data.book != null && data.book.generation > 0; }

        @Override public Generation getGeneration() {
            return Generation.values()[data.book == null ? 0 : data.book.generation];
        }

        @Override public void setGeneration(Generation generation) {
            if (signed()) {
                book().generation = generation == null ? 0 : generation.ordinal();
            }
        }

        @Override public Component title() { return hasTitle() ? fromLegacy(data.book.title) : null; }

        /** Методы {@code adventure.Book} не меняют мету, а возвращают новую. */
        @Override public BookMeta title(Component title) {
            Book copy = clone();
            copy.setTitle(title == null ? null : legacy(title));
            return copy;
        }

        @Override public Component author() { return hasAuthor() ? fromLegacy(data.book.author) : null; }

        @Override public BookMeta author(Component author) {
            Book copy = clone();
            copy.setAuthor(author == null ? null : legacy(author));
            return copy;
        }

        @Override public Component page(int page) {
            Preconditions.checkArgument(page >= 1 && page <= getPageCount(), "Invalid page number (%s)", page);
            return component(data.book.pages.get(page - 1));
        }

        @Override public void page(int page, Component value) {
            Preconditions.checkArgument(page >= 1 && page <= getPageCount(), "Invalid page number (%s)", page);
            data.book.pages.set(page - 1, store(value));
        }

        @Override public void addPages(Component... pages) {
            for (Component page : pages) {
                append(store(page));
            }
        }

        @Override public List<Component> pages() {
            List<Component> out = new ArrayList<>();
            if (data.book != null) {
                data.book.pages.forEach(p -> out.add(component(p)));
            }
            return java.util.Collections.unmodifiableList(out);
        }

        @Override public BookMeta pages(List<Component> pages) {
            Book copy = clone();
            copy.book().pages.clear();
            pages.forEach(p -> copy.append(copy.store(p)));
            return copy;
        }

        @Override public BookMeta pages(Component... pages) { return pages(java.util.Arrays.asList(pages)); }

        @Override public BookMeta.Spigot spigot() {
            return new BookMeta.Spigot() {
                @Override public BaseComponent[] getPage(int page) {
                    return net.md_5.bungee.chat.ComponentSerializer.parse(
                            GsonComponentSerializer.gson().serialize(page(page)));
                }

                private Component read(BaseComponent[] parts) {
                    return parts == null || parts.length == 0 ? Component.empty() : GsonComponentSerializer.gson()
                            .deserialize(net.md_5.bungee.chat.ComponentSerializer.toString(parts));
                }

                @Override public void setPage(int page, BaseComponent... text) { page(page, read(text)); }

                @Override public List<BaseComponent[]> getPages() {
                    List<BaseComponent[]> out = new ArrayList<>();
                    for (int i = 1; i <= getPageCount(); i++) {
                        out.add(getPage(i));
                    }
                    return out;
                }

                @Override public void setPages(List<BaseComponent[]> pages) {
                    book().pages.clear();
                    pages.forEach(p -> append(store(read(p))));
                }

                @Override public void setPages(BaseComponent[]... pages) { setPages(java.util.Arrays.asList(pages)); }

                @Override public void addPage(BaseComponent[]... pages) {
                    for (BaseComponent[] page : pages) {
                        append(store(read(page)));
                    }
                }
            };
        }

        @Override public net.kyori.adventure.inventory.Book asBook() {
            return net.kyori.adventure.inventory.Book.book(
                    title() == null ? Component.empty() : title(),
                    author() == null ? Component.empty() : author(), pages());
        }

        @Override String metaType() { return signed() ? "BOOK_SIGNED" : "BOOK"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (data.book == null) {
                return;
            }
            if (hasTitle()) {
                out.put("title", data.book.title);
            }
            if (hasAuthor()) {
                out.put("author", data.book.author);
            }
            if (hasPages()) {
                out.put("pages", new ArrayList<>(raw()));
            }
            if (data.book.resolved) {
                out.put("resolved", true);
            }
            if (hasGeneration()) {
                out.put("generation", data.book.generation);
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("pages") instanceof List<?> pages) {
                book().pages.clear();
                pages.forEach(p -> append(String.valueOf(p)));
            }
            if (map.get("title") instanceof String s) {
                book().title = s;
            }
            if (map.get("author") instanceof String s) {
                book().author = s;
            }
            if (map.get("resolved") instanceof Boolean b) {
                book().resolved = b;
            }
            if (map.get("generation") instanceof Number n) {
                book().generation = n.intValue();
            }
        }

        @Override public Book clone() { return (Book) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class KnowledgeBook extends ItemMetaImpl implements KnowledgeBookMeta {
        KnowledgeBook(Material type, StackImpl.Data data) { super(type, data); }

        @Override public boolean hasRecipes() { return has("recipes"); }

        @Override public List<NamespacedKey> getRecipes() {
            List<NamespacedKey> out = new ArrayList<>();
            if (hasRecipes()) {
                get("recipes").getAsJsonArray().forEach(e -> out.add(NamespacedKey.fromString(e.getAsString())));
            }
            return java.util.Collections.unmodifiableList(out);
        }

        @Override public void setRecipes(List<NamespacedKey> recipes) {
            JsonArray out = new JsonArray();
            recipes.forEach(r -> out.add(r.toString()));
            set("recipes", out.isEmpty() ? null : out);
        }

        @Override public void addRecipe(NamespacedKey... recipes) {
            List<NamespacedKey> all = new ArrayList<>(getRecipes());
            all.addAll(java.util.Arrays.asList(recipes));
            setRecipes(all);
        }

        @Override String metaType() { return "KNOWLEDGE_BOOK"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasRecipes()) {
                out.put("Recipes", getRecipes().stream().map(NamespacedKey::toString).toList());
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("Recipes") instanceof Iterable<?> list) {
                for (Object recipe : list) {
                    addRecipe(NamespacedKey.fromString(String.valueOf(recipe)));
                }
            }
        }

        @Override public KnowledgeBook clone() { return (KnowledgeBook) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class EnchantedBook extends ItemMetaImpl implements EnchantmentStorageMeta {
        EnchantedBook(Material type, StackImpl.Data data) { super(type, data); }

        @Override public boolean hasStoredEnchants() { return data.stored != null && data.stored.size() > 0; }

        @Override public Map<Enchantment, Integer> getStoredEnchants() {
            Map<Enchantment, Integer> out = new LinkedHashMap<>();
            if (data.stored != null) {
                data.stored.entrySet().forEach(e -> {
                    NamespacedKey key = NamespacedKey.fromString(e.getKey());
                    Enchantment enchantment = key == null ? null : Registry.ENCHANTMENT.get(key);
                    if (enchantment != null) {
                        out.put(enchantment, e.getValue().getAsInt());
                    }
                });
            }
            return java.util.Collections.unmodifiableMap(out);
        }

        @Override public boolean hasStoredEnchant(Enchantment e) {
            return data.stored != null && data.stored.has(e.getKey().toString());
        }

        @Override public int getStoredEnchantLevel(Enchantment e) {
            return hasStoredEnchant(e) ? data.stored.get(e.getKey().toString()).getAsInt() : 0;
        }

        @Override public boolean addStoredEnchant(Enchantment e, int level, boolean ignoreRestriction) {
            if (!ignoreRestriction && (level < e.getStartLevel() || level > e.getMaxLevel())) {
                return false;
            }
            int old = getStoredEnchantLevel(e);
            if (data.stored == null) {
                data.stored = new JsonObject();
            }
            data.stored.addProperty(e.getKey().toString(), level);
            return old != level;
        }

        @Override public boolean removeStoredEnchant(Enchantment e) {
            boolean had = hasStoredEnchant(e);
            if (had) {
                data.stored.remove(e.getKey().toString());
                if (data.stored.size() == 0) {
                    data.stored = null;
                }
            }
            return had;
        }

        @Override public boolean hasConflictingStoredEnchant(Enchantment e) {
            return getStoredEnchants().keySet().stream().anyMatch(other -> other.conflictsWith(e));
        }

        @Override String metaType() { return "ENCHANTED"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasStoredEnchants()) {
                Map<String, Object> levels = new LinkedHashMap<>();
                data.stored.entrySet().forEach(e -> levels.put(e.getKey(), e.getValue().getAsInt()));
                out.put("stored-enchants", levels);
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            Object value = map.get("stored-enchants");
            Map<?, ?> levels = value instanceof org.bukkit.configuration.ConfigurationSection s ? s.getValues(false)
                    : value instanceof Map<?, ?> m ? m : null;
            if (levels != null) {
                data.stored = new JsonObject();
                levels.forEach((k, v) -> data.stored.addProperty(ItemMetaSerialization.enchantmentKey(k.toString()),
                        ((Number) v).intValue()));
            }
        }

        @Override public EnchantedBook clone() { return (EnchantedBook) super.clone(); }
    }

    // ---------------------------------------------------------------- знамёна

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static class Banner extends ItemMetaImpl implements BannerMeta {
        Banner(Material type, StackImpl.Data data) { super(type, data); }

        @Override public List<Pattern> getPatterns() { return new ArrayList<>(data.bannerPatterns); }

        @Override public void setPatterns(List<Pattern> patterns) {
            data.bannerPatterns.clear();
            data.bannerPatterns.addAll(patterns);
        }

        @Override public void addPattern(Pattern pattern) { data.bannerPatterns.add(pattern); }
        @Override public Pattern getPattern(int i) { return data.bannerPatterns.get(i); }
        @Override public Pattern removePattern(int i) { return data.bannerPatterns.remove(i); }
        @Override public void setPattern(int i, Pattern pattern) { data.bannerPatterns.set(i, pattern); }
        @Override public int numberOfPatterns() { return data.bannerPatterns.size(); }
        @Override String metaType() { return "BANNER"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (!data.bannerPatterns.isEmpty()) {
                out.put("patterns", getPatterns());
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("patterns") instanceof Iterable<?> list) {
                list.forEach(p -> addPattern((Pattern) p));
            }
        }

        @Override public Banner clone() { return (Banner) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Shield extends Banner implements ShieldMeta, BlockStateMeta {
        Shield(Material type, StackImpl.Data data) { super(type, data); }

        /** {@code shieldToBannerHack}: состояние щита — знамя его цвета. */
        private Material banner() {
            DyeColor base = getBaseColor();
            return Material.valueOf((base == null ? DyeColor.WHITE : base).name() + "_BANNER");
        }

        @Override public boolean hasBlockState() {
            return getBaseColor() != null || ItemBlockStates.has(banner(), data);
        }

        @Override public void clearBlockState() {
            setBaseColor(null);
            ItemBlockStates.clear(banner(), data);
        }

        @Override public org.bukkit.block.BlockState getBlockState() {
            return ItemBlockStates.read(banner().createBlockData(), data);
        }

        @Override public void setBlockState(org.bukkit.block.BlockState state) {
            BlockSnapshots.Tile tile = tile(state, Material.WHITE_BANNER, type);
            setBaseColor(((org.bukkit.block.Banner) state).getBaseColor());
            ItemBlockStates.write(banner(), data, tile);
        }

        @Override public DyeColor getBaseColor() {
            return has("base_color") ? named(DyeColor.class, get("base_color").getAsString()) : null;
        }

        @Override public void setBaseColor(DyeColor color) {
            set("base_color", color == null ? null : color.name().toLowerCase(java.util.Locale.ROOT));
        }

        @Override String metaType() { return "SHIELD"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (getBaseColor() != null) {
                out.put("base-color", getBaseColor().name());
            }
            super.serializeKind(out);
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("base-color") instanceof String s) {
                setBaseColor(named(DyeColor.class, s));
            }
            super.deserializeKind(map);
        }

        @Override public Shield clone() { return (Shield) super.clone(); }
    }

    // ---------------------------------------------------------------- вложенные предметы

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Bundle extends ItemMetaImpl implements BundleMeta {
        Bundle(Material type, StackImpl.Data data) { super(type, data); }

        @Override public boolean hasItems() { return has("bundle"); }
        @Override public List<ItemStack> getItems() { return java.util.Collections.unmodifiableList(stacks(data, "bundle")); }
        @Override public void setItems(List<ItemStack> items) { stacks(data, "bundle", items); }

        @Override public void addItem(ItemStack item) {
            Preconditions.checkArgument(item != null && !item.isEmpty(), "item is null or air");
            List<ItemStack> all = stacks(data, "bundle");
            all.add(item);
            stacks(data, "bundle", all);
        }

        @Override String metaType() { return "BUNDLE"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasItems()) {
                out.put("items", stacks(data, "bundle"));
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("items") instanceof Iterable<?> list) {
                list.forEach(i -> addItem((ItemStack) i));
            }
        }

        @Override public Bundle clone() { return (Bundle) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Crossbow extends ItemMetaImpl implements CrossbowMeta {
        Crossbow(Material type, StackImpl.Data data) { super(type, data); }

        @Override public boolean hasChargedProjectiles() { return has("charged"); }

        @Override public List<ItemStack> getChargedProjectiles() {
            return java.util.Collections.unmodifiableList(stacks(data, "charged"));
        }

        @Override public void setChargedProjectiles(List<ItemStack> items) { stacks(data, "charged", items); }

        @Override public void addChargedProjectile(ItemStack item) {
            Preconditions.checkArgument(item != null && !item.isEmpty(), "item is null or air");
            Preconditions.checkArgument(item.getType() == Material.FIREWORK_ROCKET || item.getType() == Material.ARROW
                    || item.getType() == Material.TIPPED_ARROW || item.getType() == Material.SPECTRAL_ARROW,
                    "Item %s is not an arrow or firework rocket", item);
            List<ItemStack> all = stacks(data, "charged");
            all.add(item);
            stacks(data, "charged", all);
        }

        @Override String metaType() { return "CROSSBOW"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasChargedProjectiles()) {
                out.put("charged", true);
                out.put("charged-projectiles", stacks(data, "charged"));
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("charged-projectiles") instanceof Iterable<?> list) {
                list.forEach(i -> addChargedProjectile((ItemStack) i));
            }
        }

        @Override public Crossbow clone() { return (Crossbow) super.clone(); }
    }

    // ---------------------------------------------------------------- компас, карта

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Compass extends ItemMetaImpl implements CompassMeta {
        private static final String KEY = "minecraft:lodestone_tracker";

        Compass(Material type, StackImpl.Data data) { super(type, data); }

        private CompoundTag tracker() {
            return component(data, KEY) instanceof CompoundTag c ? c : null;
        }

        private CompoundTag orNew() {
            CompoundTag c = tracker();
            return c == null ? new CompoundTag() : c;
        }

        @Override public boolean hasLodestone() { return tracker() != null && tracker().get("target") != null; }
        @Override public boolean isLodestoneCompass() { return tracker() != null; }

        @Override public Location getLodestone() {
            if (!hasLodestone() || !(tracker().get("target") instanceof CompoundTag target)) {
                return null;
            }
            String dimension = target.get("dimension") instanceof StringTag s ? s.getAsString() : "minecraft:overworld";
            org.bukkit.World world = org.bukkit.Bukkit.getWorld(NamespacedKey.fromString(dimension));
            int[] pos = ((IntArrayTag) target.get("pos")).getAsIntArray();
            return new Location(world, pos[0], pos[1], pos[2]);
        }

        @Override public void setLodestone(Location location) {
            CompoundTag c = orNew();
            if (location == null) {
                c.remove("target");
            } else {
                Preconditions.checkArgument(location.getWorld() != null, "world cannot be null");
                CompoundTag target = new CompoundTag();
                target.putString("dimension", location.getWorld().getKey().toString());
                target.put("pos", new IntArrayTag(new int[] {location.getBlockX(), location.getBlockY(),
                    location.getBlockZ()}));
                c.put("target", target);
            }
            component(data, KEY, c);
        }

        @Override public boolean isLodestoneTracked() {
            return tracker() != null && (tracker().get("tracked") == null || ItemWire.number(tracker().get("tracked")) != 0);
        }

        @Override public void setLodestoneTracked(boolean tracked) {
            CompoundTag c = orNew();
            if (tracked) {
                c.remove("tracked");
            } else {
                c.putBoolean("tracked", false);
            }
            component(data, KEY, c);
        }

        @Override public void clearLodestone() { component(data, KEY, null); }
        @Override String metaType() { return "COMPASS"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasLodestone()) {
                CompoundTag target = (CompoundTag) tracker().get("target");
                int[] pos = ((IntArrayTag) target.get("pos")).getAsIntArray();
                out.put("LodestonePosWorld", ((StringTag) target.get("dimension")).getAsString());
                out.put("LodestonePosX", pos[0]);
                out.put("LodestonePosY", pos[1]);
                out.put("LodestonePosZ", pos[2]);
            }
            if (isLodestoneCompass()) {
                out.put("LodestoneTracked", isLodestoneTracked());
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("LodestonePosWorld") instanceof String world) {
                CompoundTag target = new CompoundTag();
                target.putString("dimension", world);
                target.put("pos", new IntArrayTag(new int[] {((Number) map.get("LodestonePosX")).intValue(),
                    ((Number) map.get("LodestonePosY")).intValue(), ((Number) map.get("LodestonePosZ")).intValue()}));
                CompoundTag c = orNew();
                c.put("target", target);
                component(data, KEY, c);
            }
            if (map.get("LodestoneTracked") instanceof Boolean tracked) {
                setLodestoneTracked(tracked);
            }
        }

        @Override public Compass clone() { return (Compass) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Map_ extends ItemMetaImpl implements MapMeta {
        Map_(Material type, StackImpl.Data data) { super(type, data); }

        @Override public boolean hasMapId() { return data.mapId != null; }
        @Override public int getMapId() { return data.mapId == null ? -1 : data.mapId; }
        @Override public void setMapId(int id) { data.mapId = id; }
        @Override public boolean hasMapView() { return data.mapId != null; }

        @Override public org.bukkit.map.MapView getMapView() {
            Preconditions.checkState(hasMapView(), "Item does not have map associated - check hasMapView() first!");
            return MapViewImpl.of(data.mapId);
        }

        @Override public void setMapView(org.bukkit.map.MapView view) { data.mapId = view == null ? null : view.getId(); }

        @Override public boolean isScaling() {
            return component(data, "minecraft:map_post_processing") instanceof StringTag s && s.getAsString().equals("scale");
        }

        @Override public void setScaling(boolean scaling) {
            component(data, "minecraft:map_post_processing", scaling ? StringTag.valueOf("scale") : null);
        }

        @Override public boolean hasColor() { return component(data, "minecraft:map_color") != null; }

        @Override public Color getColor() {
            Tag c = component(data, "minecraft:map_color");
            return c == null ? null : Color.fromRGB((int) ItemWire.number(c) & 0xffffff);
        }

        @Override public void setColor(Color color) {
            component(data, "minecraft:map_color", color == null ? null : IntTag.valueOf(color.asRGB()));
        }

        @Override String metaType() { return "MAP"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasMapId()) {
                out.put("map-id", getMapId());
            }
            if (hasColor()) {
                out.put("display-map-color", getColor());
            }
            if (isScaling()) {
                out.put("scaling", true);
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("map-id") instanceof Number n) {
                data.mapId = n.intValue();
            }
            if (map.get("display-map-color") instanceof Color color) {
                setColor(color);
            }
            if (map.get("scaling") instanceof Boolean b) {
                setScaling(b);
            }
        }

        @Override public Map_ clone() { return (Map_) super.clone(); }
    }

    // ---------------------------------------------------------------- сущности

    /** {@code entity_data}: строка Rust держит номер типа и сетевой NBT в hex. */
    private static CompoundTag entityData(StackImpl.Data data) {
        if (!data.extra.has("entity_data")) {
            return null;
        }
        return ItemWire.unhex(data.extra.getAsJsonObject("entity_data").get("tag").getAsString());
    }

    private static EntityType entityType(StackImpl.Data data) {
        if (!data.extra.has("entity_data")) {
            return null;
        }
        String key = ItemWire.entityName(data.extra.getAsJsonObject("entity_data").get("kind").getAsInt());
        return key == null ? null : Registry.ENTITY_TYPE.get(NamespacedKey.fromString(key));
    }

    private static void entityData(StackImpl.Data data, EntityType type, CompoundTag tag) {
        if (type == null) {
            data.extra.remove("entity_data");
            return;
        }
        data.extra.add("entity_data", ItemWire.typedData(type.getKey().toString(), tag));
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class SpawnEgg extends ItemMetaImpl implements SpawnEggMeta {
        SpawnEgg(Material type, StackImpl.Data data) { super(type, data); }

        @Override public EntityType getSpawnedType() {
            throw new UnsupportedOperationException("Must check item type to get spawned type");
        }

        @Override public void setSpawnedType(EntityType type) {
            throw new UnsupportedOperationException("Must change item type to set spawned type");
        }

        @Override public EntityType getCustomSpawnedType() { return entityType(data); }

        @Override public void setCustomSpawnedType(EntityType type) {
            CompoundTag tag = entityData(data);
            entityData(data, type, tag == null ? new CompoundTag() : tag);
        }

        @Override public org.bukkit.entity.EntitySnapshot getSpawnedEntity() {
            EntityType kind = entityType(data);
            return kind == null ? null : new SnapshotImpl(kind, ItemNbtCodec.compoundToMap(entityData(data))).api;
        }

        @Override public void setSpawnedEntity(org.bukkit.entity.EntitySnapshot snapshot) {
            Preconditions.checkArgument(Stub.impl(snapshot) instanceof SnapshotImpl, "Not a CraftEntitySnapshot");
            SnapshotImpl made = (SnapshotImpl) Stub.impl(snapshot);
            entityData(data, made.getEntityType(), ItemNbtCodec.mapToCompound(made.tags()));
        }

        @Override String metaType() { return "SPAWN_EGG"; }

        @Override public SpawnEgg clone() { return (SpawnEgg) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class ArmorStand extends ItemMetaImpl implements com.destroystokyo.paper.inventory.meta.ArmorStandMeta {
        ArmorStand(Material type, StackImpl.Data data) { super(type, data); }

        private boolean flag(String key) {
            CompoundTag tag = entityData(data);
            return tag != null && tag.get(key) != null && ItemWire.number(tag.get(key)) != 0;
        }

        private void flag(String key, boolean value) {
            CompoundTag tag = entityData(data);
            if (tag == null) {
                tag = new CompoundTag();
            }
            tag.put(key, ByteTag.valueOf(value));
            entityData(data, EntityType.ARMOR_STAND, tag);
        }

        @Override public boolean isInvisible() { return flag("Invisible"); }
        @Override public boolean hasNoBasePlate() { return flag("NoBasePlate"); }
        @Override public boolean shouldShowArms() { return flag("ShowArms"); }
        @Override public boolean isSmall() { return flag("Small"); }
        @Override public boolean isMarker() { return flag("Marker"); }
        @Override public void setInvisible(boolean v) { flag("Invisible", v); }
        @Override public void setNoBasePlate(boolean v) { flag("NoBasePlate", v); }
        @Override public void setShowArms(boolean v) { flag("ShowArms", v); }
        @Override public void setSmall(boolean v) { flag("Small", v); }
        @Override public void setMarker(boolean v) { flag("Marker", v); }
        @Override String metaType() { return "ARMOR_STAND"; }

        private static final String[][] FLAGS = {{"invisible", "Invisible"}, {"no-base-plate", "NoBasePlate"},
            {"show-arms", "ShowArms"}, {"small", "Small"}, {"marker", "Marker"}};

        @Override void serializeKind(Map<String, Object> out) {
            for (String[] f : FLAGS) {
                if (flag(f[1])) {
                    out.put(f[0], true);
                }
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            for (String[] f : FLAGS) {
                if (map.get(f[0]) instanceof Boolean b) {
                    flag(f[1], b);
                }
            }
        }

        @Override public ArmorStand clone() { return (ArmorStand) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class AxolotlBucket extends ItemMetaImpl implements AxolotlBucketMeta {
        private static final String KEY = "minecraft:axolotl/variant";

        AxolotlBucket(Material type, StackImpl.Data data) { super(type, data); }

        @Override public boolean hasVariant() { return component(data, KEY) != null; }

        @Override public org.bukkit.entity.Axolotl.Variant getVariant() {
            Preconditions.checkState(hasVariant(), "Variant is absent, check hasVariant first!");
            return named(org.bukkit.entity.Axolotl.Variant.class, text(data, KEY));
        }

        @Override public void setVariant(org.bukkit.entity.Axolotl.Variant variant) {
            component(data, KEY, name(variant));
        }

        @Override String metaType() { return "AXOLOTL_BUCKET"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasVariant()) {
                out.put("axolotl-variant", getVariant().name());
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("axolotl-variant") instanceof String s) {
                setVariant(named(org.bukkit.entity.Axolotl.Variant.class, s));
            }
        }

        @Override public AxolotlBucket clone() { return (AxolotlBucket) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class TropicalFishBucket extends ItemMetaImpl implements TropicalFishBucketMeta {
        private static final String PATTERN = "minecraft:tropical_fish/pattern";
        private static final String BODY = "minecraft:tropical_fish/base_color";
        private static final String PATTERN_COLOR = "minecraft:tropical_fish/pattern_color";

        TropicalFishBucket(Material type, StackImpl.Data data) { super(type, data); }

        @Override public DyeColor getPatternColor() {
            DyeColor c = named(DyeColor.class, text(data, PATTERN_COLOR));
            return c == null ? DyeColor.WHITE : c;
        }

        @Override public void setPatternColor(DyeColor color) { component(data, PATTERN_COLOR, name(color)); }

        @Override public DyeColor getBodyColor() {
            DyeColor c = named(DyeColor.class, text(data, BODY));
            return c == null ? DyeColor.WHITE : c;
        }

        @Override public void setBodyColor(DyeColor color) { component(data, BODY, name(color)); }

        @Override public org.bukkit.entity.TropicalFish.Pattern getPattern() {
            var p = named(org.bukkit.entity.TropicalFish.Pattern.class, text(data, PATTERN));
            return p == null ? org.bukkit.entity.TropicalFish.Pattern.KOB : p;
        }

        @Override public void setPattern(org.bukkit.entity.TropicalFish.Pattern pattern) {
            component(data, PATTERN, name(pattern));
        }

        @Override public boolean hasPattern() { return component(data, PATTERN) != null; }
        @Override public boolean hasBodyColor() { return component(data, BODY) != null; }
        @Override public boolean hasPatternColor() { return component(data, PATTERN_COLOR) != null; }
        @Override public boolean hasVariant() { return hasPattern() || hasBodyColor() || hasPatternColor(); }
        @Override String metaType() { return "TROPICAL_FISH_BUCKET"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasPattern()) {
                out.put("pattern", getPattern().name());
            }
            if (hasBodyColor()) {
                out.put("BaseColor", getBodyColor().name());
            }
            if (hasPatternColor()) {
                out.put("PatternColor", getPatternColor().name());
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("pattern") instanceof String s) {
                setPattern(named(org.bukkit.entity.TropicalFish.Pattern.class, s));
            }
            if (map.get("BaseColor") instanceof String s) {
                setBodyColor(named(DyeColor.class, s));
            }
            if (map.get("PatternColor") instanceof String s) {
                setPatternColor(named(DyeColor.class, s));
            }
        }

        @Override public TropicalFishBucket clone() { return (TropicalFishBucket) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Ominous extends ItemMetaImpl implements OminousBottleMeta {
        Ominous(Material type, StackImpl.Data data) { super(type, data); }

        @Override public boolean hasAmplifier() { return has("ominous_bottle_amplifier"); }

        @Override public int getAmplifier() {
            Preconditions.checkState(hasAmplifier(), "'ominous_bottle_amplifier' is absent, check hasAmplifier first!");
            return get("ominous_bottle_amplifier").getAsInt();
        }

        @Override public void setAmplifier(int amplifier) {
            Preconditions.checkArgument(amplifier >= 0 && amplifier <= 4, "amplifier must be between 0 and 4");
            set("ominous_bottle_amplifier", amplifier);
        }

        @Override String metaType() { return "OMINOUS_BOTTLE"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (hasAmplifier()) {
                out.put("ominous-bottle-amplifier", getAmplifier());
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("ominous-bottle-amplifier") instanceof Number n) {
                setAmplifier(n.intValue());
            }
        }

        @Override public Ominous clone() { return (Ominous) super.clone(); }
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class Horn extends ItemMetaImpl implements MusicInstrumentMeta {
        Horn(Material type, StackImpl.Data data) { super(type, data); }

        @Override public org.bukkit.MusicInstrument getInstrument() {
            return data.instrument == null ? null : Registry.INSTRUMENT.get(NamespacedKey.fromString(data.instrument));
        }

        @Override public void setInstrument(org.bukkit.MusicInstrument instrument) {
            data.instrument = instrument == null ? null
                    : Registry.INSTRUMENT.getKeyOrThrow(instrument).toString();
        }

        @Override String metaType() { return "MUSIC_INSTRUMENT"; }

        @Override void serializeKind(Map<String, Object> out) {
            if (data.instrument != null) {
                out.put("instrument", data.instrument);
            }
        }

        @Override void deserializeKind(Map<String, Object> map) {
            if (map.get("instrument") instanceof String s) {
                data.instrument = s;
            }
        }

        @Override public Horn clone() { return (Horn) super.clone(); }
    }

    // ---------------------------------------------------------------- состояние блока

    /** Снимок, годный предмету: тот же вид блок-сущности, что у {@code block}. */
    private static BlockSnapshots.Tile tile(org.bukkit.block.BlockState state, Material block, Material item) {
        Preconditions.checkArgument(state != null, "blockState must not be null");
        Preconditions.checkArgument(Stub.impl(state) instanceof BlockSnapshots.Tile t
                && ItemBlockStates.entity(t.getType()).equals(ItemBlockStates.entity(block)),
                "Invalid blockState for %s", item);
        return (BlockSnapshots.Tile) Stub.impl(state);
    }

    @org.bukkit.configuration.serialization.DelegateDeserialization(ItemMetaSerialization.class)
    static final class BlockStateKind extends ItemMetaImpl implements BlockStateMeta {
        BlockStateKind(Material type, StackImpl.Data data) { super(type, data); }

        @Override public boolean hasBlockState() { return ItemBlockStates.has(type, data); }
        @Override public void clearBlockState() { ItemBlockStates.clear(type, data); }

        @Override public org.bukkit.block.BlockState getBlockState() {
            return ItemBlockStates.read(getBlockData(type), data);
        }

        @Override public void setBlockState(org.bukkit.block.BlockState state) {
            ItemBlockStates.write(type, data, tile(state, type, type));
        }

        @Override String metaType() { return "TILE_ENTITY"; }

        @Override void serializeKind(Map<String, Object> out) {
            out.put("blockMaterial", type.name());
        }

        @Override public BlockStateKind clone() { return (BlockStateKind) super.clone(); }
    }
}
