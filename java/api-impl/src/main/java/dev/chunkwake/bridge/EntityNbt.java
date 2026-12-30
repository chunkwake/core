package dev.chunkwake.bridge;

import com.google.gson.JsonParser;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;

/**
 * Снимок NBT сущности ({@code entity nbt}) и правка отдельных ключей
 * ({@code entity nbtset}). Ключи без префикса — ванильные, {@code cw.*} —
 * живые поля сервера, которых нет в сохранении. Каждый геттер читает заново;
 * у удалённой сущности остаётся последний снимок.
 */
final class EntityNbt {
    /** Мир спрашивается каждый раз: сущность могла уйти в другой. */
    private final java.util.function.Supplier<WorldImpl> world;
    final int id;
    private volatile Map<String, Object> last = Map.of();
    /** Ключи, прочитанные по одному: ответ об удалённой сущности. */
    private volatile Map<String, Object> seen;
    private static final Object ABSENT = new Object();

    EntityNbt(java.util.function.Supplier<WorldImpl> world, int id) {
        this.world = world;
        this.id = id;
    }

    static Map<String, Object> parse(String json) {
        if (json == null || json.isBlank()) {
            return null;
        }
        return PdcImpl.Nbt.decode(JsonParser.parseString(json).getAsJsonObject());
    }

    Map<String, Object> read() {
        Map<String, Object> now = parse(world.get().request("entity nbt " + id));
        if (now != null) {
            last = now;
        }
        return last;
    }

    /** Один ключ: весь снимок моба — сотня полей, а геттеру нужно одно. */
    Object get(String key) {
        Map<String, Object> now = parse(world.get().request("entity nbt " + id + " " + key));
        if (now == null) {
            Object old = seen == null ? null : seen.get(key);
            return old == null ? last.get(key) : old == ABSENT ? null : old;
        }
        Object value = now.get(key);
        if (seen == null) {
            seen = new java.util.concurrent.ConcurrentHashMap<>();
        }
        seen.put(key, value == null ? ABSENT : value);
        return value;
    }

    double num(String key, double def) {
        return get(key) instanceof Number n ? n.doubleValue() : def;
    }

    boolean present() {
        return !world.get().request("entity nbt " + id).isBlank();
    }

    /** Пары «ключ, значение»; {@code boolean} уходит байтом, как в NBT. */
    static Map<String, Object> patch(Object... pairs) {
        Map<String, Object> out = new LinkedHashMap<>();
        for (int i = 0; i + 1 < pairs.length; i += 2) {
            Object v = pairs[i + 1];
            if (v instanceof Boolean b) {
                v = (byte) (b ? 1 : 0);
            } else if (v instanceof UUID u) {
                v = u.toString();
            }
            out.put((String) pairs[i], v);
        }
        return out;
    }

    boolean write(Object... pairs) {
        String json = PdcImpl.Nbt.encode(patch(pairs)).toString();
        return "1".equals(world.get().request("entity nbtset " + id + " " + json).trim());
    }

    static double num(Map<String, Object> tags, String key, double def) {
        return tags.get(key) instanceof Number n ? n.doubleValue() : def;
    }

    boolean has(String key) {
        return get(key) != null;
    }

    double d(String key) {
        return num(key, 0);
    }

    float f(String key) {
        return (float) d(key);
    }

    int i(String key) {
        return (int) d(key);
    }

    long l(String key) {
        return get(key) instanceof Number n ? n.longValue() : 0;
    }

    boolean bool(String key) {
        return d(key) != 0;
    }

    String s(String key) {
        return get(key) instanceof String v ? v : "";
    }

    UUID uuid(String key) {
        return uuidOf(get(key));
    }

    /** UUID строкой ({@code cw.*}) или массивом из четырёх int (ванильный NBT). */
    static UUID uuidOf(Object v) {
        if (v instanceof String text && !text.isEmpty()) {
            return UUID.fromString(text);
        }
        if (v instanceof int[] a && a.length == 4) {
            return new UUID((long) a[0] << 32 | a[1] & 0xffffffffL, (long) a[2] << 32 | a[3] & 0xffffffffL);
        }
        return null;
    }

    @SuppressWarnings("unchecked")
    Map<String, Object> compound(String key) {
        return get(key) instanceof Map<?, ?> m ? (Map<String, Object>) m : Map.of();
    }

    List<?> list(String key) {
        return get(key) instanceof List<?> l ? l : List.of();
    }

    int[] ints(String key) {
        return get(key) instanceof int[] a ? a : new int[0];
    }
}
