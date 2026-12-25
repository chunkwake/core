package dev.chunkwake.bridge;

import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArrayList;
import org.bukkit.entity.memory.MemoryKey;
import org.bukkit.event.entity.EntityRemoveEvent;

/** То, что по сущности помнит только мост: память мозга, причина удаления, ожидаемые cookie. */
final class PluginState {
    private PluginState() {}

    private static final Map<UUID, Map<MemoryKey<?>, Object>> MEMORY = new ConcurrentHashMap<>();
    /** Причины удаления последних сущностей: старые вытесняются. */
    private static final Map<UUID, EntityRemoveEvent.Cause> REMOVED =
            Collections.synchronizedMap(new LinkedHashMap<>() {
                @Override protected boolean removeEldestEntry(Map.Entry<UUID, EntityRemoveEvent.Cause> eldest) {
                    return size() > 512;
                }
            });
    private static final Map<String, List<CompletableFuture<byte[]>>> COOKIES = new ConcurrentHashMap<>();

    static Object memory(UUID entity, MemoryKey<?> key) {
        var own = MEMORY.get(entity);
        return own == null ? null : own.get(key);
    }

    static void memory(UUID entity, MemoryKey<?> key, Object value) {
        if (value == null) {
            MEMORY.computeIfPresent(entity, (k, own) -> {
                own.remove(key);
                return own.isEmpty() ? null : own;
            });
        } else {
            MEMORY.computeIfAbsent(entity, k -> new ConcurrentHashMap<>()).put(key, value);
        }
    }

    static void removed(UUID entity, EntityRemoveEvent.Cause cause) {
        REMOVED.put(entity, cause);
        // Выгруженная сущность вернётся с тем же UUID — память ей остаётся.
        if (cause != EntityRemoveEvent.Cause.UNLOAD && cause != EntityRemoveEvent.Cause.PLAYER_QUIT) {
            MEMORY.remove(entity);
        }
    }

    static EntityRemoveEvent.Cause removeCause(UUID entity) { return REMOVED.get(entity); }

    static io.papermc.paper.entity.RemovalReason reason(EntityRemoveEvent.Cause cause) {
        if (cause == null) {
            return io.papermc.paper.entity.RemovalReason.DISCARDED;
        }
        return switch (cause) {
            case DEATH -> io.papermc.paper.entity.RemovalReason.KILLED;
            case UNLOAD -> io.papermc.paper.entity.RemovalReason.UNLOADED_TO_CHUNK;
            case PLAYER_QUIT -> io.papermc.paper.entity.RemovalReason.UNLOADED_WITH_PLAYER;
            default -> io.papermc.paper.entity.RemovalReason.DISCARDED;
        };
    }

    static CompletableFuture<byte[]> awaitCookie(UUID player, String key) {
        var future = new CompletableFuture<byte[]>();
        COOKIES.computeIfAbsent(player + " " + key, k -> new CopyOnWriteArrayList<>()).add(future);
        return future;
    }

    /** Ответ клиента: {@code hex} или {@code -}, если cookie нет. */
    static void cookie(UUID player, String key, String hex) {
        var waiting = COOKIES.remove(player + " " + key);
        if (waiting != null) {
            byte[] value = hex.equals("-") ? null : java.util.HexFormat.of().parseHex(hex);
            waiting.forEach(f -> f.complete(value));
        }
    }
}
