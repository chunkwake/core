package dev.chunkwake.bridge;

import com.destroystokyo.paper.profile.PlayerProfile;
import com.destroystokyo.paper.profile.ProfileProperty;
import java.nio.charset.StandardCharsets;
import java.util.AbstractSet;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import org.bukkit.profile.PlayerTextures;

/**
 * {@link PlayerProfile} как {@code CraftPlayerProfile}: имя, UUID и свойства
 * ({@code textures} от session server). {@code complete}/{@code update} ходят в
 * session server и API имён Mojang, когда включён online-mode; в offline-mode
 * {@code completeFromCache} выводит UUID игрока из имени.
 */
@org.bukkit.configuration.serialization.SerializableAs("PlayerProfile")
public final class ProfileImpl implements PlayerProfile {
    /** Предел свойств профиля (`ExtraCodecs.MAX_PROPERTIES`). */
    private static final int MAX_PROPERTIES = 16;

    /** Для тестов без {@link ChunkwakeServer}: иначе режим берётся из сервера. */
    static volatile Boolean onlineModeOverride;

    private String name;
    private UUID id;
    /** По имени свойства, как {@code PropertyMap} профиля: одно на имя. */
    private final Map<String, ProfileProperty> properties = new LinkedHashMap<>();
    /** Живой вид {@code getProperties()}: правки сразу меняют профиль. */
    private final Set<ProfileProperty> propertySet = new PropertySet();
    /** Стабильный вид на {@code textures}; читает свойство лениво. */
    private final PlayerTexturesImpl textures = new PlayerTexturesImpl(this);

    ProfileImpl(UUID id, String name) {
        this.id = id;
        this.name = name;
    }

    @Override public String getName() { return name; }

    @Override
    public String setName(String name) {
        String old = this.name;
        this.name = name;
        return old;
    }

    @Override public UUID getId() { return id; }
    @Override public UUID getUniqueId() { return id; }

    @Override
    public UUID setId(UUID id) {
        UUID old = this.id;
        this.id = id;
        return old;
    }

    @Override
    public PlayerTextures getTextures() {
        textures.load();
        return textures;
    }

    @Override
    public void setTextures(PlayerTextures textures) {
        if (textures == null) {
            this.textures.clear();
        } else {
            this.textures.copyFrom(textures);
        }
    }

    @Override public Set<ProfileProperty> getProperties() { return propertySet; }
    @Override public boolean hasProperty(String property) {
        return property != null && properties.containsKey(property);
    }

    @Override
    public void setProperty(ProfileProperty property) {
        if (property == null) {
            throw new NullPointerException("property");
        }
        String key = property.getName();
        if (!properties.containsKey(key) && properties.size() >= MAX_PROPERTIES) {
            throw new IllegalArgumentException(
                    "Cannot add more than " + MAX_PROPERTIES + " properties to a profile");
        }
        properties.put(key, property);
        if ("textures".equals(key)) {
            textures.invalidate();
        }
    }

    @Override
    public void setProperties(Collection<ProfileProperty> properties) {
        for (ProfileProperty property : properties) {
            setProperty(property);
        }
    }

    @Override
    public boolean removeProperty(String property) {
        if (property == null) {
            return false;
        }
        boolean removed = properties.remove(property) != null;
        if (removed && "textures".equals(property)) {
            textures.invalidate();
        }
        return removed;
    }

    @Override
    public void clearProperties() {
        properties.clear();
        textures.invalidate();
    }

    /** Сырое свойство профиля, без ленивой загрузки текстур. */
    ProfileProperty storedProperty(String name) {
        return properties.get(name);
    }

    /** Запись свойства из {@link PlayerTexturesImpl}, без инвалидации его кэша. */
    void storeProperty(String name, ProfileProperty property) {
        if (property == null) {
            properties.remove(name);
        } else {
            properties.put(name, property);
        }
    }

    @Override
    public boolean isComplete() {
        return id != null && name != null && !name.isBlank();
    }

    @Override
    public boolean completeFromCache() {
        return completeFromCache(false, defaultOnlineMode());
    }

    @Override
    public boolean completeFromCache(boolean onlineMode) {
        return completeFromCache(false, onlineMode);
    }

    @Override
    public boolean completeFromCache(boolean lookupUUID, boolean onlineMode) {
        ChunkwakeServer server = Bridge.server;
        boolean emptyName = name == null || name.isBlank();
        if (id == null && !emptyName) {
            if (!onlineMode) {
                // `UUIDUtil.createOfflineProfile`: UUID v3 от "OfflinePlayer:<имя>".
                id = UUID.nameUUIDFromBytes(
                        ("OfflinePlayer:" + name).getBytes(StandardCharsets.UTF_8));
            } else if (server != null) {
                ProfileImpl cached = server.cachedProfileByName(name);
                if (cached != null) {
                    if (cached.id != null) {
                        id = cached.id;
                    }
                    if (!emptyName && cached.name != null && !cached.name.isBlank()) {
                        name = cached.name;
                    }
                    // Существующие свойства важнее кэша: Paper копирует их в копию
                    // кэшированного профиля.
                    mergeProperties(cached.properties, false);
                }
            }
        }
        if (id != null && (emptyName || !hasProperty("textures")) && server != null) {
            ProfileImpl cached = server.cachedProfileById(id);
            if (cached != null) {
                if (name == null || name.isBlank()) {
                    name = cached.name;
                }
                // В этой ветке Paper копирует свойства из кэша поверх текущих.
                mergeProperties(cached.properties, true);
            }
        }
        return isComplete();
    }

    private void mergeProperties(Map<String, ProfileProperty> source, boolean overwrite) {
        for (ProfileProperty property : source.values()) {
            if (!overwrite && properties.containsKey(property.getName())) {
                continue;
            }
            properties.put(property.getName(), property);
            if ("textures".equals(property.getName())) {
                textures.invalidate();
            }
        }
    }

    @Override
    public boolean complete(boolean textures) {
        return complete(textures, defaultOnlineMode());
    }

    @Override
    public boolean complete(boolean textures, boolean onlineMode) {
        if (isComplete() && (!textures || hasProperty("textures"))) {
            return true;
        }
        ChunkwakeServer server = Bridge.server;
        boolean fromCache = completeFromCache(true, onlineMode);
        if (onlineMode && (!fromCache || (textures && !hasProperty("textures")))) {
            ProfileSession.Result result = null;
            if (id != null) {
                result = ProfileSession.fetch(id, name);
            }
            if (result == null && name != null && !name.isBlank()) {
                result = ProfileSession.fetchByName(name);
            }
            if (result != null) {
                applyResult(result, false);
                if (server != null && isComplete()) {
                    server.rememberProfile(this);
                }
            }
        }
        return isComplete() && (!onlineMode || !textures || hasProperty("textures"));
    }

    /**
     * Обновить профиль из session server: даже если свойства уже были, берём
     * свежие; при неудаче возвращаем копию без изменений.
     */
    @Override
    public CompletableFuture<PlayerProfile> update() {
        return CompletableFuture.supplyAsync(() -> {
            ProfileImpl copy = clone();
            ChunkwakeServer server = Bridge.server;
            boolean online = onlineMode(server);
            if (!online) {
                copy.completeFromCache(true, false);
                return copy;
            }
            ProfileSession.Result result = null;
            if (copy.id != null) {
                result = ProfileSession.fetch(copy.id, copy.name);
            }
            if (result == null && copy.name != null && !copy.name.isBlank()) {
                result = ProfileSession.fetchByName(copy.name);
            }
            if (result != null) {
                copy.applyResult(result, true);
                if (server != null && copy.isComplete()) {
                    server.rememberProfile(copy);
                }
            }
            return copy;
        });
    }

    private void applyResult(ProfileSession.Result result, boolean overwrite) {
        if (result.id() != null && (id == null || overwrite)) {
            id = result.id();
        }
        if (result.name() != null && (overwrite || name == null || name.isBlank())) {
            name = result.name();
        }
        if (result.full()) {
            properties.clear();
            for (ProfileProperty property : result.properties()) {
                properties.put(property.getName(), property);
            }
            textures.invalidate();
        }
    }

    private static boolean defaultOnlineMode() {
        return onlineMode(Bridge.server);
    }

    private static boolean onlineMode(ChunkwakeServer server) {
        Boolean override = onlineModeOverride;
        if (override != null) {
            return override;
        }
        return server != null && server.getOnlineMode();
    }

    @Override
    public ProfileImpl clone() {
        ProfileImpl copy = new ProfileImpl(id, name);
        copy.properties.putAll(properties);
        return copy;
    }

    /** Точка входа {@code ConfigurationSerialization} (владелец головы в YAML). */
    public static ProfileImpl deserialize(Map<String, Object> map) {
        Object id = map.get("uniqueId");
        ProfileImpl out = new ProfileImpl(id == null ? null : UUID.fromString(id.toString()),
                (String) map.get("name"));
        if (map.get("properties") instanceof List<?> list) {
            for (Object entry : list) {
                Map<?, ?> p = (Map<?, ?>) entry;
                out.setProperty(new ProfileProperty((String) p.get("name"), (String) p.get("value"),
                        (String) p.get("signature")));
            }
        }
        return out;
    }

    @Override
    public Map<String, Object> serialize() {
        Map<String, Object> out = new LinkedHashMap<>();
        if (id != null) {
            out.put("uniqueId", id.toString());
        }
        if (name != null) {
            out.put("name", name);
        }
        if (!properties.isEmpty()) {
            List<Object> data = new ArrayList<>();
            for (ProfileProperty property : properties.values()) {
                Map<String, Object> map = new LinkedHashMap<>();
                map.put("name", property.getName());
                map.put("value", property.getValue());
                if (property.getSignature() != null) {
                    map.put("signature", property.getSignature());
                }
                data.add(map);
            }
            out.put("properties", data);
        }
        return out;
    }

    @Override
    public boolean equals(Object o) {
        return o instanceof ProfileImpl p && Objects.equals(id, p.id) && Objects.equals(name, p.name)
                && properties.equals(p.properties);
    }

    @Override
    public int hashCode() {
        return Objects.hash(id, name, properties);
    }

    @Override
    public String toString() {
        return "CraftPlayerProfile [uuid=" + id + ", name=" + name + ", properties=" + properties.values() + "]";
    }

    /** Mutable view над свойствами профиля, как `PropertySet` CraftPlayerProfile. */
    private final class PropertySet extends AbstractSet<ProfileProperty> {
        @Override
        public Iterator<ProfileProperty> iterator() {
            Iterator<ProfileProperty> inner = properties.values().iterator();
            return new Iterator<>() {
                private ProfileProperty last;

                @Override
                public boolean hasNext() {
                    return inner.hasNext();
                }

                @Override
                public ProfileProperty next() {
                    last = inner.next();
                    return last;
                }

                @Override
                public void remove() {
                    inner.remove();
                    if (last != null && "textures".equals(last.getName())) {
                        textures.invalidate();
                    }
                }
            };
        }

        @Override
        public int size() {
            return properties.size();
        }

        @Override
        public boolean add(ProfileProperty property) {
            setProperty(property);
            return true;
        }

        @Override
        public boolean addAll(Collection<? extends ProfileProperty> items) {
            setProperties(new LinkedHashSet<>(items));
            return true;
        }

        @Override
        public boolean contains(Object o) {
            return o instanceof ProfileProperty p && properties.containsKey(p.getName());
        }

        @Override
        public void clear() {
            clearProperties();
        }
    }
}
