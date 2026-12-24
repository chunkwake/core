package dev.chunkwake.bridge;

import static java.lang.foreign.ValueLayout.JAVA_INT;

import java.lang.foreign.FunctionDescriptor;
import java.lang.invoke.MethodHandle;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicReferenceArray;
import org.bukkit.Material;
import org.bukkit.World;

/**
 * Блоки мира по номеру состояния. Чтение и запись блока — самые частые вызовы
 * плагинов, поэтому они идут в Rust числами, а строка каждого состояния и его
 * {@link Material} спрашиваются один раз за жизнь сервера (реестр блоков не
 * меняется).
 */
final class BlockStates {
    /** Дескрипторы в отдельном классе: `static final` JIT встраивает целиком. */
    private static final class Native {
        static final MethodHandle GET = Bridge.down(Bridge.DOWN_BLOCK,
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        static final MethodHandle SET = Bridge.down(Bridge.DOWN_SET_BLOCK,
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
    }

    private record State(String spec, Material material) {
    }

    /** С запасом на реестр: в 26.3 около 30 тысяч состояний. */
    private static final AtomicReferenceArray<State> STATES = new AtomicReferenceArray<>(1 << 17);
    private static final Map<String, Integer> IDS = new ConcurrentHashMap<>();

    private BlockStates() {
    }

    /** Id состояния блока; -1 — чанка или мира нет. */
    static int at(World world, int x, int y, int z) {
        try {
            return (int) Native.GET.invokeExact(dim(world), x, y, z);
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    /** Поставить блок по строке `minecraft:oak_log[axis=x]`; `false` — нет такого или Y вне мира. */
    static boolean set(World world, int x, int y, int z, String spec, boolean physics) {
        Integer id = IDS.get(spec);
        if (id == null) {
            String reply = Bridge.world("stateid " + spec);
            if (reply.isEmpty()) {
                return false;
            }
            id = Integer.valueOf(reply);
            IDS.put(spec, id);
        }
        try {
            return (int) Native.SET.invokeExact(dim(world), x, y, z, id.intValue(), physics ? 1 : 0) != 0;
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    static Material material(int id) {
        State state = state(id);
        return state == null ? Material.AIR : state.material;
    }

    /** Строка состояния, как у `BlockData.getAsString`; пустая — чанка нет. */
    static String spec(int id) {
        State state = state(id);
        return state == null ? "" : state.spec;
    }

    private static State state(int id) {
        if (id < 0 || id >= STATES.length()) {
            return null;
        }
        State state = STATES.get(id);
        if (state == null) {
            String spec = Bridge.world("statespec " + id);
            if (spec.isEmpty()) {
                return null;
            }
            int open = spec.indexOf('[');
            Material material = Material.matchMaterial(open < 0 ? spec : spec.substring(0, open));
            state = new State(spec, material == null ? Material.AIR : material);
            STATES.set(id, state);
        }
        return state;
    }

    /** Чужой {@link World} — как к оверворлду ({@link WorldImpl#request(World, String)}). */
    private static int dim(World world) {
        WorldImpl impl = WorldImpl.of(world);
        return impl == null ? 0 : impl.bridgeId();
    }
}
