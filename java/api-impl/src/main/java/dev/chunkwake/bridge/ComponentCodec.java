package dev.chunkwake.bridge;

import com.destroystokyo.paper.profile.ProfileProperty;
import io.papermc.paper.block.BlockPredicate;
import io.papermc.paper.datacomponent.DataComponentType;
import io.papermc.paper.datacomponent.DataComponentTypes;
import io.papermc.paper.datacomponent.item.AttackRange;
import io.papermc.paper.datacomponent.item.BannerPatternLayers;
import io.papermc.paper.datacomponent.item.BlocksAttacks;
import io.papermc.paper.datacomponent.item.Consumable;
import io.papermc.paper.datacomponent.item.DamageResistant;
import io.papermc.paper.datacomponent.item.DeathProtection;
import io.papermc.paper.datacomponent.item.Equippable;
import io.papermc.paper.datacomponent.item.Fireworks;
import io.papermc.paper.datacomponent.item.ItemAdventurePredicate;
import io.papermc.paper.datacomponent.item.ItemArmorTrim;
import io.papermc.paper.datacomponent.item.ItemAttributeModifiers;
import io.papermc.paper.datacomponent.item.ItemContainerContents;
import io.papermc.paper.datacomponent.item.JukeboxPlayable;
import io.papermc.paper.datacomponent.item.KineticWeapon;
import io.papermc.paper.datacomponent.item.LodestoneTracker;
import io.papermc.paper.datacomponent.item.MapDecorations;
import io.papermc.paper.datacomponent.item.MobVisibility;
import io.papermc.paper.datacomponent.item.PiercingWeapon;
import io.papermc.paper.datacomponent.item.PotDecorations;
import io.papermc.paper.datacomponent.item.PotionContents;
import io.papermc.paper.datacomponent.item.Repairable;
import io.papermc.paper.datacomponent.item.ResolvableProfile;
import io.papermc.paper.datacomponent.item.SeededContainerLoot;
import io.papermc.paper.datacomponent.item.SignText;
import io.papermc.paper.datacomponent.item.SulfurCubeContent;
import io.papermc.paper.datacomponent.item.SuspiciousStewEffects;
import io.papermc.paper.datacomponent.item.SwingAnimation;
import io.papermc.paper.datacomponent.item.Tool;
import io.papermc.paper.datacomponent.item.TooltipDisplay;
import io.papermc.paper.datacomponent.item.UseCooldown;
import io.papermc.paper.datacomponent.item.UseEffects;
import io.papermc.paper.datacomponent.item.VillagerFood;
import io.papermc.paper.datacomponent.item.Weapon;
import io.papermc.paper.datacomponent.item.WritableBookContent;
import io.papermc.paper.datacomponent.item.WrittenBookContent;
import io.papermc.paper.datacomponent.item.attribute.AttributeModifierDisplay;
import io.papermc.paper.datacomponent.item.blocksattacks.DamageReduction;
import io.papermc.paper.datacomponent.item.blocksattacks.ItemDamageFunction;
import io.papermc.paper.datacomponent.item.consumable.ConsumeEffect;
import io.papermc.paper.datacomponent.item.consumable.ItemUseAnimation;
import io.papermc.paper.potion.SuspiciousEffectEntry;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.registry.TypedKey;
import io.papermc.paper.registry.set.RegistryKeySet;
import io.papermc.paper.registry.set.RegistrySet;
import io.papermc.paper.registry.tag.TagKey;
import io.papermc.paper.text.Filtered;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.function.Function;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.util.TriState;
import net.minecraft.nbt.ByteTag;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.DoubleTag;
import net.minecraft.nbt.FloatTag;
import net.minecraft.nbt.IntArrayTag;
import net.minecraft.nbt.IntTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.LongTag;
import net.minecraft.nbt.StringTag;
import net.minecraft.nbt.Tag;
import org.bukkit.Color;
import org.bukkit.DyeColor;
import org.bukkit.FireworkEffect;
import org.bukkit.Keyed;
import org.bukkit.NamespacedKey;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.EquipmentSlotGroup;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.ItemType;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.potion.PotionType;

/**
 * Значения {@code DataComponentTypes} в ванильный NBT и обратно — по кодекам
 * {@code net.minecraft.core.component.DataComponents}. Простые типы (число,
 * имя, чары) переводит {@link ItemData}, здесь остальные.
 */
final class ComponentCodec {
    private ComponentCodec() {
    }

    private record Codec(Function<Object, Tag> write, Function<Tag, Object> read) {
    }

    private static final Map<DataComponentType, Codec> ALL = new HashMap<>();

    @SuppressWarnings("unchecked")
    private static <T> void put(DataComponentType.Valued<T> type, Function<T, Tag> write, Function<Tag, T> read) {
        ALL.put(type, new Codec((Function<Object, Tag>) (Function<?, ?>) write, (Function<Tag, Object>) read));
    }

    /** {@code null} — у типа нет перевода. */
    static Tag write(DataComponentType type, Object value) {
        Codec codec = ALL.get(type);
        return codec == null ? null : codec.write.apply(value);
    }

    static boolean knows(DataComponentType type) {
        return ALL.containsKey(type);
    }

    static Object read(DataComponentType type, Tag tag) {
        Codec codec = ALL.get(type);
        return codec == null ? null : codec.read.apply(tag);
    }

    // ---------------------------------------------------------------- кирпичики

    private static Tag f(float v) { return FloatTag.valueOf(v); }
    private static Tag key(Key k) { return StringTag.valueOf(k.asString()); }
    private static Key key(Tag t) { return Key.key(text(t)); }
    private static String text(Tag t) { return ((StringTag) t).getAsString(); }

    private static void opt(CompoundTag to, String name, Key k) {
        if (k != null) {
            to.put(name, key(k));
        }
    }

    private static float number(CompoundTag c, String name, float fallback) {
        return c.get(name) == null ? fallback : (float) ItemWire.number(c.get(name));
    }

    private static int integer(CompoundTag c, String name, int fallback) {
        return c.get(name) == null ? fallback : (int) ItemWire.number(c.get(name));
    }

    private static boolean flag(CompoundTag c, String name, boolean fallback) {
        return c.get(name) == null ? fallback : ItemWire.number(c.get(name)) != 0;
    }

    /** Звук: ключ строкой или {@code {sound_id}}. */
    private static Key sound(Tag t) {
        return t == null ? null : t instanceof CompoundTag c ? key(c.get("sound_id")) : key(t);
    }

    private static List<Tag> list(Tag t) {
        return t == null ? List.of() : t instanceof ListTag l ? l : List.of(t);
    }

    private static <T> ListTag list(Iterable<? extends T> values, Function<T, Tag> write) {
        ListTag out = new ListTag();
        for (T v : values) {
            out.add(write.apply(v));
        }
        return out;
    }

    /** {@code HolderSet}: {@code "#тег"}, один ключ строкой или список. */
    static <T extends Keyed> Tag set(RegistryKeySet<T> set) {
        if (set instanceof io.papermc.paper.registry.tag.Tag<T> tag) {
            return StringTag.valueOf("#" + tag.tagKey().key().asString());
        }
        ListTag keys = list(set.values(), (TypedKey<T> k) -> key(k.key()));
        return keys.size() == 1 ? keys.get(0) : keys;
    }

    static <T extends Keyed> RegistryKeySet<T> set(RegistryKey<T> registry, Tag tag) {
        if (tag == null) {
            return RegistrySet.keySet(registry, List.of());
        }
        if (tag instanceof StringTag s && s.getAsString().startsWith("#")) {
            TagKey<T> key = TagKey.create(registry, Key.key(s.getAsString().substring(1)));
            var values = RegistryAccess.registryAccess().getRegistry(registry);
            return values.hasTag(key) ? values.getTag(key) : new Tags.KeySet<>(key, List.of());
        }
        List<TypedKey<T>> keys = new ArrayList<>();
        for (Tag entry : list(tag)) {
            keys.add(TypedKey.create(registry, key(entry)));
        }
        return RegistrySet.keySet(registry, keys);
    }

    private static <T extends Keyed> Tag entry(RegistryKey<T> registry, T value) {
        NamespacedKey key = RegistryAccess.registryAccess().getRegistry(registry).getKey(value);
        com.google.common.base.Preconditions.checkArgument(key != null, "%s is not registered", value);
        return key(key);
    }

    private static <T extends Keyed> T entry(RegistryKey<T> registry, Tag tag) {
        return RegistryAccess.registryAccess().getRegistry(registry).get(key(tag));
    }

    private static <T extends Keyed> void registered(DataComponentType.Valued<T> type, RegistryKey<T> registry) {
        put(type, v -> entry(registry, v), t -> entry(registry, t));
    }

    private static <E extends Enum<E>> Tag constant(E value) {
        return StringTag.valueOf(value.name().toLowerCase(Locale.ROOT));
    }

    private static <E extends Enum<E>> E constant(Class<E> type, Tag tag) {
        return Enum.valueOf(type, text(tag).toUpperCase(Locale.ROOT));
    }

    /** Перечисление Bukkit, чьи имена совпадают с ванильными, кроме {@code renamed}. */
    private static <E extends Enum<E>> void constants(DataComponentType.Valued<E> type, Class<E> kind,
            Map<E, String> renamed) {
        put(type, v -> renamed.containsKey(v) ? StringTag.valueOf(renamed.get(v)) : constant(v), t -> {
            for (var e : renamed.entrySet()) {
                if (e.getValue().equals(text(t))) {
                    return e.getKey();
                }
            }
            return constant(kind, t);
        });
    }

    private static <E extends Enum<E>> void constants(DataComponentType.Valued<E> type, Class<E> kind) {
        constants(type, kind, Map.of());
    }

    // ---------------------------------------------------------------- эффекты зелий

    private static CompoundTag effect(PotionEffect e) {
        CompoundTag t = new CompoundTag();
        t.putString("id", e.getType().getKey().toString());
        t.put("amplifier", ByteTag.valueOf((byte) e.getAmplifier()));
        t.putInt("duration", e.getDuration());
        t.putBoolean("ambient", e.isAmbient());
        t.putBoolean("show_particles", e.hasParticles());
        t.putBoolean("show_icon", e.hasIcon());
        return t;
    }

    private static PotionEffect effect(Tag tag) {
        CompoundTag c = (CompoundTag) tag;
        PotionEffectType type = org.bukkit.Registry.MOB_EFFECT.get(key(c.get("id")));
        boolean particles = flag(c, "show_particles", true);
        return type == null ? null : new PotionEffect(type, integer(c, "duration", 0),
                integer(c, "amplifier", 0) & 0xff, flag(c, "ambient", false), particles,
                flag(c, "show_icon", particles));
    }

    private static List<PotionEffect> effects(Tag tag) {
        return list(tag).stream().map(ComponentCodec::effect).filter(java.util.Objects::nonNull).toList();
    }

    // ---------------------------------------------------------------- последствия еды

    private static Tag consume(ConsumeEffect effect) {
        CompoundTag t = new CompoundTag();
        switch (effect) {
            case ConsumeEffect.ApplyStatusEffects e -> {
                t.putString("type", "minecraft:apply_effects");
                t.put("effects", list(e.effects(), ComponentCodec::effect));
                t.put("probability", f(e.probability()));
            }
            case ConsumeEffect.RemoveStatusEffects e -> {
                t.putString("type", "minecraft:remove_effects");
                t.put("effects", set(e.removeEffects()));
            }
            case ConsumeEffect.TeleportRandomly e -> {
                t.putString("type", "minecraft:teleport_randomly");
                t.put("diameter", f(e.diameter()));
                t.putBoolean("directional_particles", e.directionalParticles());
            }
            case ConsumeEffect.PlaySound e -> {
                t.putString("type", "minecraft:play_sound");
                t.put("sound", key(e.sound()));
            }
            case ConsumeEffect.ClearAllStatusEffects e -> t.putString("type", "minecraft:clear_all_effects");
            default -> throw new IllegalArgumentException("Unknown consume effect " + effect);
        }
        return t;
    }

    private static ConsumeEffect consume(Tag tag) {
        CompoundTag c = (CompoundTag) tag;
        return switch (key(c.get("type")).value()) {
            case "apply_effects" -> ConsumeEffects.apply(effects(c.get("effects")), number(c, "probability", 1f));
            case "remove_effects" -> ConsumeEffects.remove(set(RegistryKey.MOB_EFFECT, c.get("effects")));
            case "teleport_randomly" -> ConsumeEffects.teleport(number(c, "diameter", 16f),
                    flag(c, "directional_particles", true));
            case "play_sound" -> ConsumeEffects.sound(sound(c.get("sound")));
            case "clear_all_effects" -> ConsumeEffects.clear();
            default -> null;
        };
    }

    private static List<ConsumeEffect> consumes(Tag tag) {
        return list(tag).stream().map(ComponentCodec::consume).filter(java.util.Objects::nonNull).toList();
    }

    // ---------------------------------------------------------------- салют

    private static final Map<FireworkEffect.Type, String> SHAPES = Map.of(
            FireworkEffect.Type.BALL, "small_ball", FireworkEffect.Type.BALL_LARGE, "large_ball",
            FireworkEffect.Type.STAR, "star", FireworkEffect.Type.CREEPER, "creeper",
            FireworkEffect.Type.BURST, "burst");

    private static IntArrayTag colors(List<Color> colors) {
        return new IntArrayTag(colors.stream().mapToInt(Color::asRGB).toArray());
    }

    private static List<Color> colors(Tag tag) {
        List<Color> out = new ArrayList<>();
        if (tag instanceof IntArrayTag a) {
            for (int rgb : a.getAsIntArray()) {
                out.add(Color.fromRGB(rgb & 0xffffff));
            }
        } else {
            list(tag).forEach(t -> out.add(Color.fromRGB((int) ItemWire.number(t) & 0xffffff)));
        }
        return out;
    }

    private static Tag explosion(FireworkEffect e) {
        CompoundTag t = new CompoundTag();
        t.putString("shape", SHAPES.get(e.getType()));
        t.put("colors", colors(e.getColors()));
        if (!e.getFadeColors().isEmpty()) {
            t.put("fade_colors", colors(e.getFadeColors()));
        }
        t.putBoolean("has_trail", e.hasTrail());
        t.putBoolean("has_twinkle", e.hasFlicker());
        return t;
    }

    private static FireworkEffect explosion(Tag tag) {
        CompoundTag c = (CompoundTag) tag;
        FireworkEffect.Type type = FireworkEffect.Type.BALL;
        for (var e : SHAPES.entrySet()) {
            if (c.get("shape") != null && e.getValue().equals(text(c.get("shape")))) {
                type = e.getKey();
            }
        }
        return FireworkEffect.builder().with(type).withColor(colors(c.get("colors")))
                .withFade(colors(c.get("fade_colors"))).trail(flag(c, "has_trail", false))
                .flicker(flag(c, "has_twinkle", false)).build();
    }

    // ---------------------------------------------------------------- атрибуты

    private static final String[] OPERATIONS = {"add_value", "add_multiplied_base", "add_multiplied_total"};

    private static Tag modifier(ItemAttributeModifiers.Entry e) {
        CompoundTag t = new CompoundTag();
        t.putString("type", e.attribute().getKey().toString());
        t.putString("id", e.modifier().getKey().toString());
        t.put("amount", DoubleTag.valueOf(e.modifier().getAmount()));
        t.putString("operation", OPERATIONS[e.modifier().getOperation().ordinal()]);
        EquipmentSlotGroup group = e.getGroup() == null ? EquipmentSlotGroup.ANY : e.getGroup();
        t.putString("slot", group.toString());
        AttributeModifierDisplay display = e.display();
        if (display instanceof AttributeModifierDisplay.OverrideText o) {
            CompoundTag d = new CompoundTag();
            d.putString("type", "override");
            d.put("value", ItemNbtCodec.componentToTag(o.text()));
            t.put("display", d);
        } else if (display instanceof AttributeModifierDisplay.Hidden) {
            CompoundTag d = new CompoundTag();
            d.putString("type", "hidden");
            t.put("display", d);
        }
        return t;
    }

    private static ItemAttributeModifiers modifiers(Tag tag) {
        var builder = ItemComponents2.itemAttributes();
        for (Tag entry : list(tag)) {
            CompoundTag c = (CompoundTag) entry;
            Attribute attribute = org.bukkit.Registry.ATTRIBUTE.get(key(c.get("type")));
            EquipmentSlotGroup group = c.get("slot") == null ? EquipmentSlotGroup.ANY
                    : EquipmentSlotGroup.getByName(text(c.get("slot")));
            int operation = java.util.Arrays.asList(OPERATIONS).indexOf(text(c.get("operation")));
            AttributeModifierDisplay display = AttributeDisplays.reset();
            if (c.get("display") instanceof CompoundTag d) {
                display = switch (text(d.get("type"))) {
                    case "hidden" -> AttributeDisplays.hidden();
                    case "override" -> AttributeDisplays.override(ItemNbtCodec.tagToComponent(d.get("value")));
                    default -> display;
                };
            }
            if (attribute != null) {
                NamespacedKey id = NamespacedKey.fromString(text(c.get("id")));
                builder.addModifier(attribute, new AttributeModifier(id, ItemWire.number(c.get("amount")),
                        AttributeModifier.Operation.values()[Math.max(0, operation)], group), group, display);
            }
        }
        return builder.build();
    }

    // ---------------------------------------------------------------- остальное

    private static Tag condition(KineticWeapon.Condition c) {
        CompoundTag t = new CompoundTag();
        t.putInt("max_duration_ticks", c.maxDurationTicks());
        t.put("min_speed", f(c.minSpeed()));
        t.put("min_relative_speed", f(c.minRelativeSpeed()));
        return t;
    }

    private static KineticWeapon.Condition condition(Tag tag) {
        return tag instanceof CompoundTag c ? ItemComponents2.kineticWeaponCondition(
                integer(c, "max_duration_ticks", 0), number(c, "min_speed", 0f),
                number(c, "min_relative_speed", 0f)) : null;
    }

    /** {@code BlockPredicate}: Paper знает только {@code blocks}. */
    private static void predicates(DataComponentType.Valued<ItemAdventurePredicate> type) {
        put(type, v -> list(v.predicates(), (BlockPredicate p) -> {
            CompoundTag t = new CompoundTag();
            if (p.blocks() != null) {
                t.put("blocks", set(p.blocks()));
            }
            return t;
        }), tag -> {
            var builder = ItemComponents2.itemAdventurePredicate();
            for (Tag entry : list(tag)) {
                Tag blocks = ((CompoundTag) entry).get("blocks");
                builder.addPredicate(BlockPredicate.predicate()
                        .blocks(blocks == null ? null : set(RegistryKey.BLOCK, blocks)).build());
            }
            return builder.build();
        });
    }

    private static void swing(DataComponentType.Valued<SwingAnimation> type) {
        put(type, v -> {
            CompoundTag t = new CompoundTag();
            t.put("type", constant(v.type()));
            t.putInt("duration", v.duration());
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            var builder = ItemComponents2.swingAnimation();
            if (c.get("type") != null) {
                if (c.get("type") != null) {
                    builder.type(constant(SwingAnimation.Animation.class, c.get("type")));
                }
            }
            return builder.duration(integer(c, "duration", 6)).build();
        });
    }

    private static void sign(DataComponentType.Valued<SignText> type) {
        put(type, v -> {
            CompoundTag t = new CompoundTag();
            t.put("messages", list(v.lines(), ItemNbtCodec::componentToTag));
            t.put("color", constant(v.color() == null ? DyeColor.BLACK : v.color()));
            t.putBoolean("has_glowing_text", v.hasGlowingText());
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            return ItemComponents2.signText()
                    .lines(list(c.get("messages")).stream().map(ItemNbtCodec::tagToComponent).toList())
                    .color(c.get("color") == null ? DyeColor.BLACK : constant(DyeColor.class, c.get("color")))
                    .hasGlowingText(flag(c, "has_glowing_text", false)).build();
        });
    }

    private static Tag profile(ResolvableProfile p) {
        CompoundTag t = new CompoundTag();
        if (p.name() != null) {
            t.putString("name", p.name());
        }
        if (p.uuid() != null) {
            long hi = p.uuid().getMostSignificantBits();
            long lo = p.uuid().getLeastSignificantBits();
            t.put("id", new IntArrayTag(new int[] {(int) (hi >> 32), (int) hi, (int) (lo >> 32), (int) lo}));
        }
        if (!p.properties().isEmpty()) {
            t.put("properties", list(p.properties(), (ProfileProperty property) -> {
                CompoundTag one = new CompoundTag();
                one.putString("name", property.getName());
                one.putString("value", property.getValue());
                if (property.getSignature() != null) {
                    one.putString("signature", property.getSignature());
                }
                return one;
            }));
        }
        ResolvableProfile.SkinPatch skin = p.skinPatch();
        if (skin != null) {
            opt(t, "texture", skin.body());
            opt(t, "cape", skin.cape());
            opt(t, "elytra", skin.elytra());
            if (skin.model() != null) {
                t.put("model", skin.model() == org.bukkit.profile.PlayerTextures.SkinModel.SLIM
                        ? StringTag.valueOf("slim") : StringTag.valueOf("wide"));
            }
        }
        return t;
    }

    private static UUID uuid(Tag tag) {
        if (tag instanceof IntArrayTag a && a.getAsIntArray().length == 4) {
            int[] v = a.getAsIntArray();
            return new UUID((long) v[0] << 32 | v[1] & 0xffffffffL, (long) v[2] << 32 | v[3] & 0xffffffffL);
        }
        return tag instanceof StringTag s ? UUID.fromString(s.getAsString()) : null;
    }

    private static ResolvableProfile profile(Tag tag) {
        var builder = Components.resolvableProfile();
        if (tag instanceof StringTag s) {
            return builder.name(s.getAsString()).build();
        }
        CompoundTag c = (CompoundTag) tag;
        if (c.get("name") != null) {
            builder.name(text(c.get("name")));
        }
        builder.uuid(uuid(c.get("id")));
        if (c.get("properties") instanceof ListTag properties) {
            for (Tag entry : properties) {
                CompoundTag p = (CompoundTag) entry;
                builder.addProperty(new ProfileProperty(text(p.get("name")), text(p.get("value")),
                        p.get("signature") == null ? null : text(p.get("signature"))));
            }
        } else if (c.get("properties") instanceof CompoundTag properties) {
            for (String name : properties.keySet()) {
                list(properties.get(name)).forEach(v -> builder.addProperty(new ProfileProperty(name, text(v))));
            }
        }
        var skin = Components.skinPatch();
        skin.body(c.get("texture") == null ? null : key(c.get("texture")));
        skin.cape(c.get("cape") == null ? null : key(c.get("cape")));
        skin.elytra(c.get("elytra") == null ? null : key(c.get("elytra")));
        if (c.get("model") != null) {
            skin.model(text(c.get("model")).equals("slim") ? org.bukkit.profile.PlayerTextures.SkinModel.SLIM
                    : org.bukkit.profile.PlayerTextures.SkinModel.CLASSIC);
        }
        return builder.skinPatch(skin.build()).build();
    }

    private static <T> Tag filtered(Filtered<T> value, Function<T, Tag> write) {
        CompoundTag t = new CompoundTag();
        t.put("raw", write.apply(value.raw()));
        if (value.filtered() != null && !value.filtered().equals(value.raw())) {
            t.put("filtered", write.apply(value.filtered()));
        }
        return t;
    }

    private static <T> Filtered<T> filtered(Tag tag, Function<Tag, T> read) {
        if (tag instanceof CompoundTag c && c.get("raw") != null) {
            return Filtered.of(read.apply(c.get("raw")), c.get("filtered") == null ? null
                    : read.apply(c.get("filtered")));
        }
        return Filtered.of(read.apply(tag), null);
    }

    static {
        put(DataComponentTypes.MINIMUM_ATTACK_CHARGE, ComponentCodec::f, t -> (float) ItemWire.number(t));
        put(DataComponentTypes.POTION_DURATION_SCALE, ComponentCodec::f, t -> (float) ItemWire.number(t));
        put(DataComponentTypes.NOTE_BLOCK_SOUND, ComponentCodec::key, ComponentCodec::key);
        put(DataComponentTypes.BREAK_SOUND, ComponentCodec::key, ComponentCodec::sound);
        put(DataComponentTypes.RECIPES, v -> list(v, (Key k) -> key(k)),
                t -> list(t).stream().map(ComponentCodec::key).toList());
        put(DataComponentTypes.USE_EFFECTS, v -> {
            CompoundTag t = new CompoundTag();
            t.putBoolean("can_sprint", v.canSprint());
            t.putBoolean("interact_vibrations", v.interactVibrations());
            t.put("speed_multiplier", f(v.speedMultiplier()));
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            return ItemComponents2.useEffects().canSprint(flag(c, "can_sprint", false))
                    .interactVibrations(flag(c, "interact_vibrations", true))
                    .speedMultiplier(number(c, "speed_multiplier", 0.2f)).build();
        });
        registered(DataComponentTypes.DAMAGE_TYPE, RegistryKey.DAMAGE_TYPE);
        predicates(DataComponentTypes.CAN_BREAK);
        predicates(DataComponentTypes.CAN_PLACE_ON);
        put(DataComponentTypes.ATTRIBUTE_MODIFIERS, v -> list(v.modifiers(), ComponentCodec::modifier),
                ComponentCodec::modifiers);
        put(DataComponentTypes.TOOLTIP_DISPLAY, v -> {
            CompoundTag t = new CompoundTag();
            t.putBoolean("hide_tooltip", v.hideTooltip());
            t.put("hidden_components", list(v.hiddenComponents(), (DataComponentType d) -> key(d.getKey())));
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            Set<DataComponentType> hidden = new LinkedHashSet<>();
            for (Tag entry : list(c.get("hidden_components"))) {
                DataComponentType type = org.bukkit.Registry.DATA_COMPONENT_TYPE.get(key(entry));
                if (type != null) {
                    hidden.add(type);
                }
            }
            return ItemComponents.tooltipDisplay().hideTooltip(flag(c, "hide_tooltip", false))
                    .hiddenComponents(hidden).build();
        });
        put(DataComponentTypes.CONSUMABLE, v -> {
            CompoundTag t = new CompoundTag();
            t.put("consume_seconds", f(v.consumeSeconds()));
            t.put("animation", constant(v.animation()));
            opt(t, "sound", v.sound());
            t.putBoolean("has_consume_particles", v.hasConsumeParticles());
            if (!v.consumeEffects().isEmpty()) {
                t.put("on_consume_effects", list(v.consumeEffects(), ComponentCodec::consume));
            }
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            Consumable.Builder builder = ItemComponents2.consumable()
                    .consumeSeconds(number(c, "consume_seconds", 1.6f))
                    .animation(c.get("animation") == null ? ItemUseAnimation.EAT
                            : constant(ItemUseAnimation.class, c.get("animation")))
                    .hasConsumeParticles(flag(c, "has_consume_particles", true));
            if (c.get("sound") != null) {
                builder.sound(sound(c.get("sound")));
            }
            return builder.effects(consumes(c.get("on_consume_effects"))).build();
        });
        put(DataComponentTypes.USE_COOLDOWN, v -> {
            CompoundTag t = new CompoundTag();
            t.put("seconds", f(v.seconds()));
            opt(t, "cooldown_group", v.cooldownGroup());
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            UseCooldown.Builder builder = ItemComponents2.useCooldown(number(c, "seconds", 0f));
            return builder.cooldownGroup(c.get("cooldown_group") == null ? null
                    : key(c.get("cooldown_group"))).build();
        });
        put(DataComponentTypes.DAMAGE_RESISTANT, v -> {
            CompoundTag t = new CompoundTag();
            t.put("types", set(v.types()));
            return t;
        }, tag -> ItemComponents.damageResistant(set(RegistryKey.DAMAGE_TYPE, ((CompoundTag) tag).get("types"))));
        put(DataComponentTypes.REPAIRABLE, v -> {
            CompoundTag t = new CompoundTag();
            t.put("items", set(v.types()));
            return t;
        }, tag -> ItemComponents.repairable(set(RegistryKey.ITEM, ((CompoundTag) tag).get("items"))));
        put(DataComponentTypes.TOOL, v -> {
            CompoundTag t = new CompoundTag();
            t.put("rules", list(v.rules(), (Tool.Rule r) -> {
                CompoundTag rule = new CompoundTag();
                rule.put("blocks", set(r.blocks()));
                if (r.speed() != null) {
                    rule.put("speed", f(r.speed()));
                }
                if (r.correctForDrops() != TriState.NOT_SET) {
                    rule.putBoolean("correct_for_drops", r.correctForDrops() == TriState.TRUE);
                }
                return rule;
            }));
            t.put("default_mining_speed", f(v.defaultMiningSpeed()));
            t.putInt("damage_per_block", v.damagePerBlock());
            t.putBoolean("can_destroy_blocks_in_creative", v.canDestroyBlocksInCreative());
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            Tool.Builder builder = ItemComponents2.tool().defaultMiningSpeed(number(c, "default_mining_speed", 1f))
                    .damagePerBlock(integer(c, "damage_per_block", 1))
                    .canDestroyBlocksInCreative(flag(c, "can_destroy_blocks_in_creative", true));
            for (Tag entry : list(c.get("rules"))) {
                CompoundTag r = (CompoundTag) entry;
                builder.addRule(ItemComponents2.toolRule(set(RegistryKey.BLOCK, r.get("blocks")),
                        r.get("speed") == null ? null : number(r, "speed", 1f),
                        r.get("correct_for_drops") == null ? TriState.NOT_SET
                                : TriState.byBoolean(flag(r, "correct_for_drops", false))));
            }
            return builder.build();
        });
        put(DataComponentTypes.WEAPON, v -> {
            CompoundTag t = new CompoundTag();
            t.putInt("item_damage_per_attack", v.itemDamagePerAttack());
            t.put("disable_blocking_for_seconds", f(v.disableBlockingForSeconds()));
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            return ItemComponents2.weapon().itemDamagePerAttack(integer(c, "item_damage_per_attack", 1))
                    .disableBlockingForSeconds(number(c, "disable_blocking_for_seconds", 0f)).build();
        });
        put(DataComponentTypes.ATTACK_RANGE, v -> {
            CompoundTag t = new CompoundTag();
            t.put("min_reach", f(v.minReach()));
            t.put("max_reach", f(v.maxReach()));
            t.put("min_creative_reach", f(v.minCreativeReach()));
            t.put("max_creative_reach", f(v.maxCreativeReach()));
            t.put("hitbox_margin", f(v.hitboxMargin()));
            t.put("mob_factor", f(v.mobFactor()));
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            AttackRange.Builder builder = ItemComponents2.attackRange().minReach(number(c, "min_reach", 0f))
                    .maxReach(number(c, "max_reach", 3f)).minCreativeReach(number(c, "min_creative_reach", 0f))
                    .maxCreativeReach(number(c, "max_creative_reach", 5f));
            return builder.hitboxMargin(number(c, "hitbox_margin", 0.3f)).mobFactor(number(c, "mob_factor", 1f))
                    .build();
        });
        put(DataComponentTypes.EQUIPPABLE, v -> {
            CompoundTag t = new CompoundTag();
            t.putString("slot", slot(v.slot()));
            opt(t, "equip_sound", v.equipSound());
            opt(t, "asset_id", v.assetId());
            opt(t, "camera_overlay", v.cameraOverlay());
            if (v.allowedEntities() != null) {
                t.put("allowed_entities", set(v.allowedEntities()));
            }
            t.putBoolean("dispensable", v.dispensable());
            t.putBoolean("swappable", v.swappable());
            t.putBoolean("damage_on_hurt", v.damageOnHurt());
            t.putBoolean("equip_on_interact", v.equipOnInteract());
            t.putBoolean("can_be_sheared", v.canBeSheared());
            opt(t, "shearing_sound", v.shearSound());
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            Equippable.Builder b = ItemComponents2.equippable(slot(text(c.get("slot"))));
            if (c.get("equip_sound") != null) {
                b.equipSound(sound(c.get("equip_sound")));
            }
            if (c.get("shearing_sound") != null) {
                b.shearSound(sound(c.get("shearing_sound")));
            }
            return b.assetId(c.get("asset_id") == null ? null : key(c.get("asset_id")))
                    .cameraOverlay(c.get("camera_overlay") == null ? null : key(c.get("camera_overlay")))
                    .allowedEntities(c.get("allowed_entities") == null ? null
                            : set(RegistryKey.ENTITY_TYPE, c.get("allowed_entities")))
                    .dispensable(flag(c, "dispensable", true)).swappable(flag(c, "swappable", true))
                    .damageOnHurt(flag(c, "damage_on_hurt", true))
                    .equipOnInteract(flag(c, "equip_on_interact", false))
                    .canBeSheared(flag(c, "can_be_sheared", false)).build();
        });
        put(DataComponentTypes.DEATH_PROTECTION, v -> {
            CompoundTag t = new CompoundTag();
            t.put("death_effects", list(v.deathEffects(), ComponentCodec::consume));
            return t;
        }, tag -> ItemComponents2.deathProtection()
                .addEffects(consumes(((CompoundTag) tag).get("death_effects"))).build());
        put(DataComponentTypes.BLOCKS_ATTACKS, ComponentCodec::blocks, ComponentCodec::blocks);
        put(DataComponentTypes.PIERCING_WEAPON, v -> {
            CompoundTag t = new CompoundTag();
            t.putBoolean("deals_knockback", v.dealsKnockback());
            t.putBoolean("dismounts", v.dismounts());
            opt(t, "sound", v.sound());
            opt(t, "hit_sound", v.hitSound());
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            PiercingWeapon.Builder b = ItemComponents2.piercingWeapon()
                    .dealsKnockback(flag(c, "deals_knockback", true)).dismounts(flag(c, "dismounts", false));
            return b.sound(sound(c.get("sound"))).hitSound(sound(c.get("hit_sound"))).build();
        });
        put(DataComponentTypes.KINETIC_WEAPON, v -> {
            CompoundTag t = new CompoundTag();
            t.putInt("contact_cooldown_ticks", v.contactCooldownTicks());
            t.putInt("delay_ticks", v.delayTicks());
            if (v.dismountConditions() != null) {
                t.put("dismount_conditions", condition(v.dismountConditions()));
            }
            if (v.knockbackConditions() != null) {
                t.put("knockback_conditions", condition(v.knockbackConditions()));
            }
            if (v.damageConditions() != null) {
                t.put("damage_conditions", condition(v.damageConditions()));
            }
            t.put("forward_movement", f(v.forwardMovement()));
            t.put("damage_multiplier", f(v.damageMultiplier()));
            opt(t, "sound", v.sound());
            opt(t, "hit_sound", v.hitSound());
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            return ItemComponents2.kineticWeapon()
                    .contactCooldownTicks(integer(c, "contact_cooldown_ticks", 10))
                    .delayTicks(integer(c, "delay_ticks", 0))
                    .dismountConditions(condition(c.get("dismount_conditions")))
                    .knockbackConditions(condition(c.get("knockback_conditions")))
                    .damageConditions(condition(c.get("damage_conditions")))
                    .forwardMovement(number(c, "forward_movement", 0f))
                    .damageMultiplier(number(c, "damage_multiplier", 1f))
                    .sound(sound(c.get("sound"))).hitSound(sound(c.get("hit_sound"))).build();
        });
        swing(DataComponentTypes.ATTACK_ANIMATION);
        swing(DataComponentTypes.INTERACT_ANIMATION);
        put(DataComponentTypes.VILLAGER_FOOD, v -> {
            CompoundTag t = new CompoundTag();
            t.putInt("nutrition", v.nutrition());
            return t;
        }, tag -> ItemComponents2.villagerFood(integer((CompoundTag) tag, "nutrition", 1)));
        for (var type : List.of(DataComponentTypes.DYE, DataComponentTypes.BASE_COLOR, DataComponentTypes.WOLF_COLLAR,
                DataComponentTypes.TROPICAL_FISH_BASE_COLOR, DataComponentTypes.TROPICAL_FISH_PATTERN_COLOR,
                DataComponentTypes.CAT_COLLAR, DataComponentTypes.SHEEP_COLOR, DataComponentTypes.SHULKER_COLOR,
                DataComponentTypes.CUSHION_COLOR)) {
            constants(type, DyeColor.class);
        }
        put(DataComponentTypes.MAP_DECORATIONS, v -> {
            CompoundTag t = new CompoundTag();
            v.decorations().forEach((name, d) -> {
                CompoundTag one = new CompoundTag();
                one.put("type", entry(RegistryKey.MAP_DECORATION_TYPE, d.type()));
                one.put("x", DoubleTag.valueOf(d.x()));
                one.put("z", DoubleTag.valueOf(d.z()));
                one.put("rotation", f(d.rotation()));
                t.put(name, one);
            });
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            MapDecorations.Builder b = ItemComponents.mapDecorations();
            for (String name : c.keySet()) {
                CompoundTag d = (CompoundTag) c.get(name);
                b.put(name, ItemComponents.mapDecorationEntry(entry(RegistryKey.MAP_DECORATION_TYPE, d.get("type")),
                        ItemWire.number(d.get("x")), ItemWire.number(d.get("z")), number(d, "rotation", 0f)));
            }
            return b.build();
        });
        put(DataComponentTypes.POTION_CONTENTS, v -> {
            CompoundTag t = new CompoundTag();
            if (v.potion() != null) {
                t.putString("potion", v.potion().getKey().toString());
            }
            if (v.customColor() != null) {
                t.putInt("custom_color", v.customColor().asARGB());
            }
            if (!v.customEffects().isEmpty()) {
                t.put("custom_effects", list(v.customEffects(), ComponentCodec::effect));
            }
            if (v.customName() != null) {
                t.putString("custom_name", v.customName());
            }
            return t;
        }, tag -> {
            PotionContents.Builder b = ItemComponents2.potionContents();
            if (tag instanceof StringTag) {
                return b.potion(entry(RegistryKey.POTION, tag)).build();
            }
            CompoundTag c = (CompoundTag) tag;
            if (c.get("potion") != null) {
                b.potion(entry(RegistryKey.POTION, c.get("potion")));
            }
            if (c.get("custom_color") != null) {
                b.customColor(Color.fromARGB(integer(c, "custom_color", 0)));
            }
            if (c.get("custom_name") != null) {
                b.customName(text(c.get("custom_name")));
            }
            return b.addCustomEffects(effects(c.get("custom_effects"))).build();
        });
        put(DataComponentTypes.SUSPICIOUS_STEW_EFFECTS, v -> list(v.effects(), (SuspiciousEffectEntry e) -> {
            CompoundTag t = new CompoundTag();
            t.putString("id", e.effect().getKey().toString());
            t.putInt("duration", e.duration());
            return t;
        }), tag -> {
            SuspiciousStewEffects.Builder b = ItemComponents.suspiciousStewEffects();
            for (Tag entry : list(tag)) {
                CompoundTag c = (CompoundTag) entry;
                PotionEffectType type = org.bukkit.Registry.MOB_EFFECT.get(key(c.get("id")));
                if (type != null) {
                    b.add(SuspiciousEffectEntry.create(type, integer(c, "duration", 160)));
                }
            }
            return b.build();
        });
        put(DataComponentTypes.WRITABLE_BOOK_CONTENT, v -> {
            CompoundTag t = new CompoundTag();
            t.put("pages", list(v.pages(), (Filtered<String> p) -> filtered(p, StringTag::valueOf)));
            return t;
        }, tag -> {
            WritableBookContent.Builder b = ItemComponents2.writeableBookContent();
            for (Tag page : list(((CompoundTag) tag).get("pages"))) {
                b.addFilteredPage(filtered(page, ComponentCodec::text));
            }
            return b.build();
        });
        put(DataComponentTypes.WRITTEN_BOOK_CONTENT, v -> {
            CompoundTag t = new CompoundTag();
            t.put("title", filtered(v.title(), StringTag::valueOf));
            t.putString("author", v.author() == null ? "" : v.author());
            t.putInt("generation", v.generation());
            t.put("pages", list(v.pages(), (Filtered<Component> p) -> filtered(p, ItemNbtCodec::componentToTag)));
            t.putBoolean("resolved", v.resolved());
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            WrittenBookContent.Builder b = ItemComponents2.writtenBookContent(
                    c.get("title") == null ? Filtered.of("", null) : filtered(c.get("title"), ComponentCodec::text),
                    c.get("author") == null ? "" : text(c.get("author")))
                    .generation(integer(c, "generation", 0)).resolved(flag(c, "resolved", false));
            for (Tag page : list(c.get("pages"))) {
                b.addFilteredPage(filtered(page, ItemNbtCodec::tagToComponent));
            }
            return b.build();
        });
        put(DataComponentTypes.TRIM, v -> {
            CompoundTag t = new CompoundTag();
            t.put("material", entry(RegistryKey.TRIM_MATERIAL, v.armorTrim().getMaterial()));
            t.put("pattern", entry(RegistryKey.TRIM_PATTERN, v.armorTrim().getPattern()));
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            return ItemComponents.itemArmorTrim(new org.bukkit.inventory.meta.trim.ArmorTrim(
                    entry(RegistryKey.TRIM_MATERIAL, c.get("material")),
                    entry(RegistryKey.TRIM_PATTERN, c.get("pattern")))).build();
        });
        registered(DataComponentTypes.INSTRUMENT, RegistryKey.INSTRUMENT);
        registered(DataComponentTypes.PROVIDES_TRIM_MATERIAL, RegistryKey.TRIM_MATERIAL);
        put(DataComponentTypes.JUKEBOX_PLAYABLE, v -> entry(RegistryKey.JUKEBOX_SONG, v.jukeboxSong()),
                tag -> ItemComponents.jukeboxPlayable(entry(RegistryKey.JUKEBOX_SONG, tag)).build());
        put(DataComponentTypes.PROVIDES_BANNER_PATTERNS, ComponentCodec::set,
                tag -> set(RegistryKey.BANNER_PATTERN, tag));
        put(DataComponentTypes.LODESTONE_TRACKER, v -> {
            CompoundTag t = new CompoundTag();
            if (v.location() != null) {
                CompoundTag target = new CompoundTag();
                target.putString("dimension", v.location().getWorld().getKey().toString());
                target.put("pos", new IntArrayTag(new int[] {v.location().getBlockX(), v.location().getBlockY(),
                        v.location().getBlockZ()}));
                t.put("target", target);
            }
            t.putBoolean("tracked", v.tracked());
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            LodestoneTracker.Builder b = ItemComponents.lodestoneTracker().tracked(flag(c, "tracked", true));
            if (c.get("target") instanceof CompoundTag target && target.get("pos") != null) {
                int[] pos = target.get("pos") instanceof IntArrayTag a ? a.getAsIntArray()
                        : list(target.get("pos")).stream().mapToInt(p -> (int) ItemWire.number(p)).toArray();
                org.bukkit.World world = org.bukkit.Bukkit.getWorld(key(target.get("dimension")));
                b.location(new org.bukkit.Location(world, pos[0], pos[1], pos[2]));
            }
            return b.build();
        });
        put(DataComponentTypes.FIREWORK_EXPLOSION, ComponentCodec::explosion, ComponentCodec::explosion);
        put(DataComponentTypes.FIREWORKS, v -> {
            CompoundTag t = new CompoundTag();
            t.put("flight_duration", ByteTag.valueOf((byte) v.flightDuration()));
            t.put("explosions", list(v.effects(), ComponentCodec::explosion));
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            Fireworks.Builder b = ItemComponents.fireworks().flightDuration(integer(c, "flight_duration", 0) & 0xff);
            return b.addEffects(list(c.get("explosions")).stream().map(ComponentCodec::explosion).toList()).build();
        });
        put(DataComponentTypes.PROFILE, ComponentCodec::profile, ComponentCodec::profile);
        put(DataComponentTypes.BANNER_PATTERNS, v -> list(v.patterns(), (org.bukkit.block.banner.Pattern p) -> {
            CompoundTag t = new CompoundTag();
            t.putString("pattern", p.getPattern().getKey().toString());
            t.put("color", constant(p.getColor()));
            return t;
        }), tag -> {
            BannerPatternLayers.Builder b = ItemComponents.bannerPatternLayers();
            for (Tag entry : list(tag)) {
                CompoundTag c = (CompoundTag) entry;
                var type = org.bukkit.Registry.BANNER_PATTERN.get(key(c.get("pattern")));
                if (type != null) {
                    b.add(new org.bukkit.block.banner.Pattern(constant(DyeColor.class, c.get("color")), type));
                }
            }
            return b.build();
        });
        put(DataComponentTypes.POT_DECORATIONS, v -> {
            CompoundTag t = new CompoundTag();
            side(t, "back", v.back());
            side(t, "left", v.left());
            side(t, "right", v.right());
            side(t, "front", v.front());
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            PotDecorations.Builder b = ItemComponents.potDecorations();
            return b.back(side(c, "back")).left(side(c, "left")).right(side(c, "right")).front(side(c, "front"))
                    .build();
        });
        put(DataComponentTypes.CONTAINER, v -> {
            ListTag out = new ListTag();
            List<ItemStack> items = v.contents();
            for (int i = 0; i < items.size(); i++) {
                CompoundTag item = ItemWire.stackTag(items.get(i));
                if (item != null) {
                    CompoundTag slot = new CompoundTag();
                    slot.putInt("slot", i);
                    slot.put("item", item);
                    out.add(slot);
                }
            }
            return out;
        }, tag -> {
            List<ItemStack> items = new ArrayList<>();
            for (Tag entry : list(tag)) {
                CompoundTag c = (CompoundTag) entry;
                int slot = integer(c, "slot", 0);
                while (items.size() <= slot && slot < 256) {
                    items.add(ItemStack.empty());
                }
                items.set(slot, ItemWire.stack((CompoundTag) c.get("item")));
            }
            ItemContainerContents.Builder b = ItemComponents.itemContainerContents();
            return b.addAll(items).build();
        });
        put(DataComponentTypes.BLOCK_DATA, v -> {
            CompoundTag t = new CompoundTag();
            ((ItemComponents.BlockPropertiesValue) v).properties().forEach(t::putString);
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            Map<String, String> properties = new java.util.LinkedHashMap<>();
            for (String name : c.keySet()) {
                properties.put(name, c.get(name) instanceof StringTag s ? s.getAsString() : c.get(name).toString());
            }
            return new ItemComponents.BlockPropertiesValue(properties);
        });
        put(DataComponentTypes.SULFUR_CUBE_CONTENT, v -> ItemWire.stackTag(v.absorbedItem()),
                tag -> ItemComponents2.sulfurCubeContent(ItemWire.stack((CompoundTag) tag)));
        put(DataComponentTypes.CONTAINER_LOOT, v -> {
            CompoundTag t = new CompoundTag();
            t.put("loot_table", key(v.lootTable()));
            if (v.seed() != 0L) {
                t.put("seed", LongTag.valueOf(v.seed()));
            }
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            SeededContainerLoot.Builder b = ItemComponents.seededContainerLoot(key(c.get("loot_table")));
            return b.seed(c.get("seed") == null ? 0L : c.get("seed") instanceof LongTag l ? l.getAsLong()
                    : (long) ItemWire.number(c.get("seed"))).build();
        });
        put(DataComponentTypes.MOB_VISIBILITY, v -> {
            CompoundTag t = new CompoundTag();
            t.put("targeting_entity_types", set(v.targetingEntityTypes()));
            t.put("visibility", f(v.visibility()));
            return t;
        }, tag -> {
            CompoundTag c = (CompoundTag) tag;
            return ItemComponents2.mobVisibility(set(RegistryKey.ENTITY_TYPE, c.get("targeting_entity_types")),
                    number(c, "visibility", 1f));
        });
        sign(DataComponentTypes.SIGN_TEXT_FRONT);
        sign(DataComponentTypes.SIGN_TEXT_BACK);
        registered(DataComponentTypes.PROVIDES_POTTERY_PATTERN, RegistryKey.DECORATED_POT_PATTERN);

        registered(DataComponentTypes.VILLAGER_VARIANT, RegistryKey.VILLAGER_TYPE);
        registered(DataComponentTypes.WOLF_VARIANT, RegistryKey.WOLF_VARIANT);
        registered(DataComponentTypes.WOLF_SOUND_VARIANT, RegistryKey.WOLF_SOUND_VARIANT);
        registered(DataComponentTypes.PIG_VARIANT, RegistryKey.PIG_VARIANT);
        registered(DataComponentTypes.PIG_SOUND_VARIANT, RegistryKey.PIG_SOUND_VARIANT);
        registered(DataComponentTypes.COW_VARIANT, RegistryKey.COW_VARIANT);
        registered(DataComponentTypes.COW_SOUND_VARIANT, RegistryKey.COW_SOUND_VARIANT);
        registered(DataComponentTypes.CHICKEN_VARIANT, RegistryKey.CHICKEN_VARIANT);
        registered(DataComponentTypes.CHICKEN_SOUND_VARIANT, RegistryKey.CHICKEN_SOUND_VARIANT);
        registered(DataComponentTypes.FROG_VARIANT, RegistryKey.FROG_VARIANT);
        registered(DataComponentTypes.CAT_VARIANT, RegistryKey.CAT_VARIANT);
        registered(DataComponentTypes.CAT_SOUND_VARIANT, RegistryKey.CAT_SOUND_VARIANT);
        registered(DataComponentTypes.ZOMBIE_NAUTILUS_VARIANT, RegistryKey.ZOMBIE_NAUTILUS_VARIANT);
        registered(DataComponentTypes.PAINTING_VARIANT, RegistryKey.PAINTING_VARIANT);
        constants(DataComponentTypes.FOX_VARIANT, org.bukkit.entity.Fox.Type.class);
        constants(DataComponentTypes.SALMON_SIZE, org.bukkit.entity.Salmon.Variant.class);
        constants(DataComponentTypes.PARROT_VARIANT, org.bukkit.entity.Parrot.Variant.class,
                Map.of(org.bukkit.entity.Parrot.Variant.RED, "red_blue",
                        org.bukkit.entity.Parrot.Variant.CYAN, "yellow_blue"));
        constants(DataComponentTypes.TROPICAL_FISH_PATTERN, org.bukkit.entity.TropicalFish.Pattern.class);
        constants(DataComponentTypes.MOOSHROOM_VARIANT, org.bukkit.entity.MushroomCow.Variant.class);
        constants(DataComponentTypes.RABBIT_VARIANT, org.bukkit.entity.Rabbit.Type.class,
                Map.of(org.bukkit.entity.Rabbit.Type.BLACK_AND_WHITE, "white_splotched",
                        org.bukkit.entity.Rabbit.Type.SALT_AND_PEPPER, "salt",
                        org.bukkit.entity.Rabbit.Type.THE_KILLER_BUNNY, "evil"));
        constants(DataComponentTypes.HORSE_VARIANT, org.bukkit.entity.Horse.Color.class);
        constants(DataComponentTypes.LLAMA_VARIANT, org.bukkit.entity.Llama.Color.class);
        constants(DataComponentTypes.AXOLOTL_VARIANT, org.bukkit.entity.Axolotl.Variant.class);
    }

    private static void side(CompoundTag to, String name, ItemType type) {
        if (type != null) {
            CompoundTag item = new CompoundTag();
            item.putString("id", type.getKey().toString());
            to.put(name, item);
        }
    }

    private static ItemType side(CompoundTag from, String name) {
        Tag tag = from.get(name);
        if (tag == null) {
            return null;
        }
        return org.bukkit.Registry.ITEM.get(key(tag instanceof CompoundTag c ? c.get("id") : tag));
    }

    private static final Map<EquipmentSlot, String> SLOTS = Map.of(EquipmentSlot.HAND, "mainhand",
            EquipmentSlot.OFF_HAND, "offhand", EquipmentSlot.FEET, "feet", EquipmentSlot.LEGS, "legs",
            EquipmentSlot.CHEST, "chest", EquipmentSlot.HEAD, "head", EquipmentSlot.BODY, "body",
            EquipmentSlot.SADDLE, "saddle");

    private static String slot(EquipmentSlot slot) {
        return SLOTS.get(slot);
    }

    private static EquipmentSlot slot(String name) {
        for (var e : SLOTS.entrySet()) {
            if (e.getValue().equals(name)) {
                return e.getKey();
            }
        }
        throw new IllegalArgumentException("Unknown slot " + name);
    }

    private static Tag blocks(BlocksAttacks v) {
        CompoundTag t = new CompoundTag();
        t.put("block_delay_seconds", f(v.blockDelaySeconds()));
        t.put("disable_cooldown_scale", f(v.disableCooldownScale()));
        t.put("damage_reductions", list(v.damageReductions(), (DamageReduction r) -> {
            CompoundTag one = new CompoundTag();
            one.put("horizontal_blocking_angle", f(r.horizontalBlockingAngle()));
            if (r.type() != null) {
                one.put("type", set(r.type()));
            }
            one.put("base", f(r.base()));
            one.put("factor", f(r.factor()));
            return one;
        }));
        if (v.itemDamage() != null) {
            CompoundTag damage = new CompoundTag();
            damage.put("threshold", f(v.itemDamage().threshold()));
            damage.put("base", f(v.itemDamage().base()));
            damage.put("factor", f(v.itemDamage().factor()));
            t.put("item_damage", damage);
        }
        if (v.bypassedBy() != null) {
            t.put("bypassed_by", set(v.bypassedBy()));
        }
        opt(t, "block_sound", v.blockSound());
        opt(t, "disabled_sound", v.disableSound());
        return t;
    }

    private static BlocksAttacks blocks(Tag tag) {
        CompoundTag c = (CompoundTag) tag;
        BlocksAttacks.Builder b = ItemComponents2.blocksAttacks()
                .blockDelaySeconds(number(c, "block_delay_seconds", 0f))
                .disableCooldownScale(number(c, "disable_cooldown_scale", 1f));
        List<DamageReduction> reductions = new ArrayList<>();
        for (Tag entry : list(c.get("damage_reductions"))) {
            CompoundTag r = (CompoundTag) entry;
            reductions.add(ItemComponents2.damageReduction()
                    .horizontalBlockingAngle(number(r, "horizontal_blocking_angle", 90f))
                    .type(r.get("type") == null ? null : set(RegistryKey.DAMAGE_TYPE, r.get("type")))
                    .base(number(r, "base", 0f)).factor(number(r, "factor", 0f)).build());
        }
        if (c.get("damage_reductions") == null) {
            reductions.add(ItemComponents2.damageReduction().horizontalBlockingAngle(90f).base(0f).factor(1f).build());
        }
        b.damageReductions(reductions);
        if (c.get("item_damage") instanceof CompoundTag d) {
            ItemDamageFunction.Builder damage = ItemComponents2.itemDamageFunction();
            b.itemDamage(damage.threshold(number(d, "threshold", 0f)).base(number(d, "base", 0f))
                    .factor(number(d, "factor", 1f)).build());
        } else {
            b.itemDamage(ItemComponents2.itemDamageFunction().threshold(1f).base(0f).factor(1f).build());
        }
        if (c.get("bypassed_by") != null) {
            b.bypassedBy(set(RegistryKey.DAMAGE_TYPE, c.get("bypassed_by")));
        }
        return b.blockSound(sound(c.get("block_sound"))).disableSound(sound(c.get("disabled_sound"))).build();
    }
}
