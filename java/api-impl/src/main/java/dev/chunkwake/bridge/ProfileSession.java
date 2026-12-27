package dev.chunkwake.bridge;

import com.destroystokyo.paper.profile.ProfileProperty;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;

/**
 * Запросы профиля к session server и API имён Mojang, как
 * {@code YggdrasilMinecraftSessionService.fetchProfile} в Paper.
 *
 * <p>Адреса вынесены в поля пакета, чтобы юнит-тесты поднимали локальный
 * HTTP-сервер и не зависели от сети.
 */
final class ProfileSession {
    static volatile String sessionServer = "https://sessionserver.mojang.com";
    static volatile String nameApi = "https://api.mojang.com";

    private static final HttpClient CLIENT = HttpClient.newBuilder()
            .connectTimeout(Duration.ofSeconds(5))
            .followRedirects(HttpClient.Redirect.NEVER)
            .build();

    private ProfileSession() {}

    /** Разобранный ответ: UUID, имя и свойства (включая подписанные textures). */
    record Result(UUID id, String name, List<ProfileProperty> properties, boolean full) {}

    /**
     * Свойства профиля по UUID, как {@code PaperMinecraftSessionService}:
     * {@code PreFillProfileEvent} (дал textures — запроса нет), запрос,
     * {@code FillProfileEvent}.
     */
    static Result fetch(UUID id, String name) {
        if (id == null) {
            return null;
        }
        if (com.destroystokyo.paper.event.profile.PreFillProfileEvent.getHandlerList()
                .getRegisteredListeners().length > 0) {
            ProfileImpl asked = new ProfileImpl(id, name);
            new com.destroystokyo.paper.event.profile.PreFillProfileEvent(asked).callEvent();
            if (asked.hasProperty("textures")) {
                return new Result(id, asked.getName(), List.copyOf(asked.getProperties()), true);
            }
        }
        Result got = request(id);
        if (got == null || com.destroystokyo.paper.event.profile.FillProfileEvent.getHandlerList()
                .getRegisteredListeners().length == 0) {
            return got;
        }
        ProfileImpl filled = new ProfileImpl(got.id(), got.name());
        got.properties().forEach(filled::setProperty);
        var e = new com.destroystokyo.paper.event.profile.FillProfileEvent(filled);
        e.callEvent();
        var now = e.getPlayerProfile();
        return new Result(now.getId(), now.getName(), List.copyOf(now.getProperties()), true);
    }

    /** Профиль по UUID: {@code GET /session/minecraft/profile/<id>?unsigned=false}. */
    private static Result request(UUID id) {
        String path = id.toString().replace("-", "");
        String body = get(trimSlash(sessionServer) + "/session/minecraft/profile/" + path
                + "?unsigned=false");
        if (body == null) {
            return null;
        }
        try {
            JsonElement parsed = JsonParser.parseString(body);
            if (!parsed.isJsonObject()) {
                return null;
            }
            JsonObject root = parsed.getAsJsonObject();
            UUID got = parseId(string(root, "id"));
            if (got == null) {
                return null;
            }
            String name = string(root, "name");
            List<ProfileProperty> properties = new ArrayList<>();
            JsonElement props = root.get("properties");
            if (props != null && props.isJsonArray()) {
                JsonArray array = props.getAsJsonArray();
                for (JsonElement item : array) {
                    if (!item.isJsonObject()) {
                        continue;
                    }
                    JsonObject property = item.getAsJsonObject();
                    String propName = string(property, "name");
                    String value = string(property, "value");
                    if (propName == null || value == null) {
                        continue;
                    }
                    properties.add(new ProfileProperty(propName, value, string(property, "signature")));
                }
            }
            return new Result(got, name == null || name.isEmpty() ? null : name, properties, true);
        } catch (RuntimeException e) {
            return null;
        }
    }

    /**
     * Профиль по имени: {@code GET /users/profiles/minecraft/<name>}, затем
     * полный профиль по полученному UUID (чтобы получить textures).
     */
    static Result fetchByName(String name) {
        if (name == null || name.isBlank()) {
            return null;
        }
        // `PaperGameProfileRepository`: плагин может назвать UUID сам, без запроса.
        if (com.destroystokyo.paper.event.profile.PreLookupProfileEvent.getHandlerList()
                .getRegisteredListeners().length > 0) {
            var e = new com.destroystokyo.paper.event.profile.PreLookupProfileEvent(name);
            e.callEvent();
            if (e.getUUID() != null) {
                Result full = fetch(e.getUUID(), name);
                return full != null ? full : new Result(e.getUUID(), name, List.of(), false);
            }
        }
        String encoded = java.net.URLEncoder.encode(name, StandardCharsets.UTF_8);
        String body = get(trimSlash(nameApi) + "/users/profiles/minecraft/" + encoded);
        if (body == null) {
            return null;
        }
        UUID id;
        String gotName;
        try {
            JsonElement parsed = JsonParser.parseString(body);
            if (!parsed.isJsonObject()) {
                return null;
            }
            JsonObject root = parsed.getAsJsonObject();
            id = parseId(string(root, "id"));
            gotName = string(root, "name");
        } catch (RuntimeException e) {
            return null;
        }
        if (id == null) {
            return null;
        }
        if (com.destroystokyo.paper.event.profile.LookupProfileEvent.getHandlerList()
                .getRegisteredListeners().length > 0) {
            new com.destroystokyo.paper.event.profile.LookupProfileEvent(new ProfileImpl(id, gotName)).callEvent();
        }
        Result full = fetch(id, gotName);
        if (full != null) {
            String finalName = full.name() != null ? full.name() : gotName;
            return new Result(full.id(), finalName, full.properties(), true);
        }
        return new Result(id, gotName == null || gotName.isEmpty() ? null : gotName, List.of(), false);
    }

    static UUID parseId(String raw) {
        if (raw == null) {
            return null;
        }
        String hex = raw.replace("-", "").trim();
        if (hex.length() != 32) {
            return null;
        }
        try {
            long high = Long.parseUnsignedLong(hex.substring(0, 16), 16);
            long low = Long.parseUnsignedLong(hex.substring(16), 16);
            return new UUID(high, low);
        } catch (NumberFormatException e) {
            return null;
        }
    }

    private static String get(String url) {
        try {
            HttpRequest request = HttpRequest.newBuilder(URI.create(url))
                    .timeout(Duration.ofSeconds(10))
                    .header("User-Agent", "Chunkwake/26.4.1")
                    .GET()
                    .build();
            HttpResponse<String> response =
                    CLIENT.send(request, HttpResponse.BodyHandlers.ofString(StandardCharsets.UTF_8));
            if (response.statusCode() != 200) {
                return null;
            }
            return response.body();
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return null;
        } catch (Exception e) {
            return null;
        }
    }

    private static String string(JsonObject object, String key) {
        JsonElement value = object.get(key);
        if (value == null || value.isJsonNull() || !value.isJsonPrimitive()) {
            return null;
        }
        try {
            return value.getAsString();
        } catch (RuntimeException e) {
            return null;
        }
    }

    private static String trimSlash(String base) {
        String out = base == null ? "" : base.trim();
        while (out.endsWith("/")) {
            out = out.substring(0, out.length() - 1);
        }
        return out;
    }
}
