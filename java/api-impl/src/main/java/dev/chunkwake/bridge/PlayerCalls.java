package dev.chunkwake.bridge;

import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.util.Map;
import java.util.Optional;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Server;
import org.bukkit.entity.Player;

/**
 * Делегирование методов настоящих классов игрока и сервера
 * (`org.bukkit.craftbukkit.entity.CraftHumanEntity`, `CraftServer`) в
 * {@link PlayerImpl} и {@link ChunkwakeServer}.
 *
 * <p>LuckPerms и другие плагины требуют, чтобы объект игрока был обычным
 * классом (с полем {@code perm}), а не динамическим прокси. Поэтому игрок
 * реализован классом, который держит обёртку {@link StubClasses} и отдаёт ей
 * все методы {@code Player}; отсутствующие методы получают default интерфейса
 * или мягкое значение, как и остальной API.
 */
public final class PlayerCalls {
    private record Key(Class<?> type, String name) {
    }

    private static final Map<Key, Optional<Method>> CACHE = new ConcurrentHashMap<>();

    private PlayerCalls() {
    }

    /** Прямые вызовы в {@code impl}; default-методы — от имени {@code self}. */
    public static Player bind(Object impl, Player self) {
        return Stub.within(Player.class, impl, self);
    }

    /** То же для сервера ({@code CraftServer}). */
    public static Server bind(Object impl, Server self) {
        return Stub.within(Server.class, impl, self);
    }

    /**
     * Метод CraftBukkit, которого нет в интерфейсе API (`addChannel`,
     * `syncCommands`): зовётся по имени, если делегат его умеет.
     */
    public static void extra(Object impl, String name, Object... args) {
        Method target = CACHE.computeIfAbsent(new Key(impl.getClass(), name), k -> {
            for (Method m : k.type.getMethods()) {
                if (m.getName().equals(k.name) && m.getParameterCount() == args.length) {
                    m.setAccessible(true);
                    return Optional.of(m);
                }
            }
            return Optional.empty();
        }).orElse(null);
        if (target == null) {
            return;
        }
        try {
            target.invoke(impl, args);
        } catch (InvocationTargetException error) {
            throw PlayerCalls.<RuntimeException>sneaky(error.getCause());
        } catch (IllegalAccessException error) {
            throw new IllegalStateException(error);
        }
    }

    @SuppressWarnings("unchecked")
    private static <T extends Throwable> RuntimeException sneaky(Throwable error) throws T {
        throw (T) error;
    }
}
