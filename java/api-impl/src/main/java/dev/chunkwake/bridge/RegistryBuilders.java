package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonPrimitive;
import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.registry.TypedKey;
import io.papermc.paper.registry.data.EnchantmentRegistryEntry;
import io.papermc.paper.registry.data.dialog.DialogBase;
import io.papermc.paper.registry.data.dialog.type.DialogType;
import io.papermc.paper.registry.set.RegistryKeySet;
import io.papermc.paper.registry.set.RegistrySet;
import io.papermc.paper.registry.tag.Tag;
import io.papermc.paper.registry.tag.TagKey;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.damage.DamageEffect;
import org.bukkit.damage.DamageScaling;
import org.bukkit.damage.DeathMessageType;
import org.bukkit.inventory.EquipmentSlotGroup;

/**
 * Построители записей реестров ({@code *RegistryEntry.Builder}) поверх JSON
 * датапака: метод с аргументом пишет поле, без аргумента — читает его.
 * Поля, о которых paper-api не знает (например {@code effects} чар), остаются
 * как были.
 */
final class RegistryBuilders {

    private RegistryBuilders() {}

    /** Как поле записи выглядит в JSON. */
    enum Kind { COMPONENT, KEY, INT, FLOAT, STRING, ITEMS, ENCHANTMENTS, COST, SLOTS, SCALING, EFFECT, DEATH }

    record Field(String json, Kind kind, boolean required) {}

    private static Field req(String json, Kind kind) {
        return new Field(json, kind, true);
    }

    private static Field opt(String json, Kind kind) {
        return new Field(json, kind, false);
    }

    private static final Map<String, Map<String, Field>> FIELDS = Map.of(
            "enchantment", Map.of(
                    "description", req("description", Kind.COMPONENT),
                    "supportedItems", req("supported_items", Kind.ITEMS),
                    "primaryItems", opt("primary_items", Kind.ITEMS),
                    "weight", req("weight", Kind.INT),
                    "maxLevel", req("max_level", Kind.INT),
                    "minimumCost", req("min_cost", Kind.COST),
                    "maximumCost", req("max_cost", Kind.COST),
                    "anvilCost", req("anvil_cost", Kind.INT),
                    "activeSlots", req("slots", Kind.SLOTS),
                    "exclusiveWith", opt("exclusive_set", Kind.ENCHANTMENTS)),
            "painting_variant", Map.of(
                    "width", req("width", Kind.INT),
                    "height", req("height", Kind.INT),
                    "title", opt("title", Kind.COMPONENT),
                    "author", opt("author", Kind.COMPONENT),
                    "assetId", req("asset_id", Kind.KEY)),
            "damage_type", Map.of(
                    "messageId", req("message_id", Kind.STRING),
                    "exhaustion", req("exhaustion", Kind.FLOAT),
                    "damageScaling", req("scaling", Kind.SCALING),
                    "damageEffect", opt("effects", Kind.EFFECT),
                    "deathMessageType", opt("death_message_type", Kind.DEATH)),
            "banner_pattern", Map.of(
                    "assetId", req("asset_id", Kind.KEY),
                    "translationKey", req("translation_key", Kind.STRING)));

    static RegistryKey<?> key(String registry) {
        return switch (registry) {
            case "enchantment" -> RegistryKey.ENCHANTMENT;
            case "painting_variant" -> RegistryKey.PAINTING_VARIANT;
            case "damage_type" -> RegistryKey.DAMAGE_TYPE;
            case "banner_pattern" -> RegistryKey.BANNER_PATTERN;
            case "dialog" -> RegistryKey.DIALOG;
            default -> throw new IllegalArgumentException(registry);
        };
    }

    private static Class<?> builderType(String registry) {
        return switch (registry) {
            case "enchantment" -> EnchantmentRegistryEntry.Builder.class;
            case "painting_variant" -> io.papermc.paper.registry.data.PaintingVariantRegistryEntry.Builder.class;
            case "damage_type" -> io.papermc.paper.registry.data.DamageTypeRegistryEntry.Builder.class;
            case "banner_pattern" -> io.papermc.paper.registry.data.BannerPatternRegistryEntry.Builder.class;
            case "dialog" -> io.papermc.paper.registry.data.dialog.DialogRegistryEntry.Builder.class;
            default -> throw new IllegalArgumentException(registry);
        };
    }

    /** Чего не хватает записи, чтобы клиент и ядро её приняли; {@code null} — всё есть. */
    static String missing(String registry, JsonObject json) {
        if (registry.equals("dialog")) {
            return json.has("type") && json.has("title") ? null : "не заданы base и type";
        }
        for (var e : FIELDS.get(registry).entrySet()) {
            if (e.getValue().required() && !json.has(e.getValue().json())) {
                return "не задано " + e.getKey();
            }
        }
        return null;
    }

    private static final class Handler implements InvocationHandler {
        final String registry;
        final JsonObject json;

        Handler(String registry, JsonObject json) {
            this.registry = registry;
            this.json = json;
        }

        @Override
        public Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
            switch (method.getName()) {
                case "hashCode" -> {
                    return System.identityHashCode(proxy);
                }
                case "equals" -> {
                    return proxy == args[0];
                }
                case "toString" -> {
                    return registry + json;
                }
                default -> { }
            }
            if (method.isDefault()) {
                return InvocationHandler.invokeDefault(proxy, method, args);
            }
            if (registry.equals("dialog")) {
                return dialog(proxy, method, args);
            }
            Field field = FIELDS.get(registry).get(method.getName());
            if (field == null) {
                throw new UnsupportedOperationException(method.getName());
            }
            if (args == null || args.length == 0) {
                JsonElement value = json.get(field.json());
                if (value == null) {
                    return switch (field.kind()) {
                        case EFFECT -> DamageEffect.HURT;
                        case DEATH -> DeathMessageType.DEFAULT;
                        case ENCHANTMENTS -> RegistrySet.keySet(RegistryKey.ENCHANTMENT, List.of());
                        default -> {
                            if (field.required()) {
                                throw new IllegalStateException(method.getName() + " ещё не задано");
                            }
                            // `primaryItems` и подписи картины могут отсутствовать.
                            yield null;
                        }
                    };
                }
                return read(field.kind(), value);
            }
            java.util.Objects.requireNonNull(args[0], method.getName());
            json.add(field.json(), write(method.getName(), field.kind(), args[0]));
            return proxy;
        }

        private Object dialog(Object proxy, Method method, Object[] args) {
            if (method.getName().equals("base") && args != null) {
                JsonObject base = Dialogs.base((DialogBase) args[0]);
                base.entrySet().forEach(e -> json.add(e.getKey(), e.getValue()));
                return proxy;
            }
            if (method.getName().equals("type") && args != null) {
                JsonObject type = Dialogs.type((DialogType) args[0]);
                type.entrySet().forEach(e -> json.add(e.getKey(), e.getValue()));
                return proxy;
            }
            // Читать `base()`/`type()` существующего диалога и строить вложенные
            // наборы значений мы пока не умеем.
            throw new UnsupportedOperationException("dialog." + method.getName());
        }
    }

    static Object builder(String registry, JsonObject json) {
        return Proxy.newProxyInstance(RegistryBuilders.class.getClassLoader(),
                new Class<?>[] {builderType(registry)}, new Handler(registry, json));
    }

    static JsonObject json(Object builder) {
        return ((Handler) Proxy.getInvocationHandler(builder)).json;
    }

    private static void range(String name, int value, int min, int max) {
        if (value < min || value > max) {
            throw new IllegalArgumentException(name + ": " + value + " вне " + min + ".." + max);
        }
    }

    static JsonElement component(Component c) {
        return GsonComponentSerializer.gson().serializeToTree(c);
    }

    private static JsonElement write(String name, Kind kind, Object value) {
        return switch (kind) {
            case COMPONENT -> component((Component) value);
            case KEY -> new JsonPrimitive(((Key) value).asString());
            case STRING -> new JsonPrimitive((String) value);
            case INT -> {
                int v = (Integer) value;
                switch (name) {
                    case "weight" -> range(name, v, 1, 1024);
                    case "maxLevel" -> range(name, v, 1, 255);
                    case "width", "height" -> range(name, v, 1, 16);
                    default -> range(name, v, 0, Integer.MAX_VALUE);
                }
                yield new JsonPrimitive(v);
            }
            case FLOAT -> new JsonPrimitive((Float) value);
            case ITEMS, ENCHANTMENTS -> set((RegistryKeySet<?>) value);
            case COST -> {
                var cost = (EnchantmentRegistryEntry.EnchantmentCost) value;
                JsonObject o = new JsonObject();
                o.addProperty("base", cost.baseCost());
                o.addProperty("per_level_above_first", cost.additionalPerLevelCost());
                yield o;
            }
            case SLOTS -> {
                JsonArray a = new JsonArray();
                for (Object slot : (Iterable<?>) value) {
                    a.add(slotName((EquipmentSlotGroup) slot));
                }
                yield a;
            }
            case SCALING -> new JsonPrimitive(((DamageScaling) value).name().toLowerCase(Locale.ROOT));
            case EFFECT -> new JsonPrimitive(effectName((DamageEffect) value));
            case DEATH -> new JsonPrimitive(((DeathMessageType) value).name().toLowerCase(Locale.ROOT));
        };
    }

    private static Object read(Kind kind, JsonElement value) {
        return switch (kind) {
            case COMPONENT -> GsonComponentSerializer.gson().deserializeFromTree(value);
            case KEY -> Key.key(value.getAsString());
            case STRING -> value.getAsString();
            case INT -> value.getAsInt();
            case FLOAT -> value.getAsFloat();
            case ITEMS -> readSet(RegistryKey.ITEM, value);
            case ENCHANTMENTS -> readSet(RegistryKey.ENCHANTMENT, value);
            case COST -> EnchantmentRegistryEntry.EnchantmentCost.of(
                    value.getAsJsonObject().get("base").getAsInt(),
                    value.getAsJsonObject().get("per_level_above_first").getAsInt());
            case SLOTS -> {
                List<EquipmentSlotGroup> out = new ArrayList<>();
                for (JsonElement e : value.getAsJsonArray()) {
                    out.add(EquipmentSlotGroup.getByName(e.getAsString()));
                }
                yield out;
            }
            case SCALING -> DamageScaling.valueOf(value.getAsString().toUpperCase(Locale.ROOT));
            case EFFECT -> effect(value.getAsString());
            case DEATH -> DeathMessageType.valueOf(value.getAsString().toUpperCase(Locale.ROOT));
        };
    }

    static JsonElement set(RegistryKeySet<?> set) {
        if (set instanceof Tag<?> tag) {
            return new JsonPrimitive("#" + tag.tagKey().key().asString());
        }
        JsonArray a = new JsonArray();
        for (TypedKey<?> key : set.values()) {
            a.add(key.key().asString());
        }
        return a;
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    private static RegistryKeySet<?> readSet(RegistryKey<?> registry, JsonElement value) {
        if (value.isJsonPrimitive() && value.getAsString().startsWith("#")) {
            return new Tags.KeySet((TagKey) TagKey.create((RegistryKey) registry, value.getAsString().substring(1)),
                    List.of());
        }
        List<TypedKey> keys = new ArrayList<>();
        for (JsonElement e : value.isJsonArray() ? value.getAsJsonArray().asList() : List.of(value)) {
            keys.add(TypedKey.create((RegistryKey) registry, e.getAsString()));
        }
        return RegistrySet.keySet((RegistryKey) registry, (Iterable) keys);
    }

    private static String slotName(EquipmentSlotGroup g) {
        return g.toString().toLowerCase(Locale.ROOT);
    }

    private static String effectName(DamageEffect e) {
        if (e == DamageEffect.THORNS) {
            return "thorns";
        }
        if (e == DamageEffect.DROWNING) {
            return "drowning";
        }
        if (e == DamageEffect.BURNING) {
            return "burning";
        }
        if (e == DamageEffect.POKING) {
            return "poking";
        }
        return e == DamageEffect.FREEZING ? "freezing" : "hurt";
    }

    private static DamageEffect effect(String name) {
        return switch (name) {
            case "thorns" -> DamageEffect.THORNS;
            case "drowning" -> DamageEffect.DROWNING;
            case "burning" -> DamageEffect.BURNING;
            case "poking" -> DamageEffect.POKING;
            case "freezing" -> DamageEffect.FREEZING;
            default -> DamageEffect.HURT;
        };
    }
}
