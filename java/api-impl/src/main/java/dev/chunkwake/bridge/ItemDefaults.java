package dev.chunkwake.bridge;

import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.zip.GZIPInputStream;
import org.bukkit.Material;

/**
 * Ванильные компоненты предметов по умолчанию (отчёт генератора данных 26.3):
 * прочность, редкость, топливо — без обращения к Rust.
 */
final class ItemDefaults {
    private static final JsonObject ALL = load();
    private static final JsonObject NONE = new JsonObject();

    private ItemDefaults() {
    }

    private static JsonObject load() {
        try (var in = new InputStreamReader(new GZIPInputStream(
                ItemDefaults.class.getResourceAsStream("/chunkwake/item-defaults.json.gz")), StandardCharsets.UTF_8)) {
            return JsonParser.parseReader(in).getAsJsonObject();
        } catch (IOException e) {
            throw new java.io.UncheckedIOException(e);
        }
    }

    /** Компоненты предмета; не менять. */
    static JsonObject of(Material type) {
        if (type == null || type.name().startsWith("LEGACY_")) {
            return NONE;
        }
        JsonObject o = ALL.getAsJsonObject(type.getKey().toString());
        return o == null ? NONE : o;
    }

    static boolean has(Material type, String component) {
        return of(type).has("minecraft:" + component);
    }

    /** Ключи всех предметов поставки. */
    static java.util.Set<String> keys() {
        return ALL.keySet();
    }

    static int number(String key, String component, int fallback) {
        var v = ALL.getAsJsonObject(key).get("minecraft:" + component);
        return v == null || !v.isJsonPrimitive() ? fallback : v.getAsInt();
    }

    static int number(Material type, String component, int fallback) {
        var v = of(type).get("minecraft:" + component);
        return v == null || !v.isJsonPrimitive() ? fallback : v.getAsInt();
    }

    static String text(Material type, String component) {
        var v = of(type).get("minecraft:" + component);
        return v == null || !v.isJsonPrimitive() ? null : v.getAsString();
    }
}
