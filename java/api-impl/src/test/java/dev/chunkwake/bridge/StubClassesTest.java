package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertInstanceOf;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.lang.reflect.Proxy;
import java.util.List;
import org.junit.jupiter.api.Test;

/** Обёртки {@link StubClasses}: те же правила, что были у прокси. */
class StubClassesTest {
    public interface Left {
        default String side() { return "left"; }
    }

    public interface Right {
        default String side() { return "right"; }
    }

    public interface Api extends Left {
        int number(long a, double b, int c, Object d);
        byte narrow();
        long wide();
        Object covariant();
        void ignored();
        List<String> absent();
        boolean absentFlag();
        default Api me() { return this; }
        default String twice(String s, int n) { return s.repeat(n) + side(); }
        void fails() throws IOException;
    }

    public static final class Impl {
        long seen;
        public int number(long a, double b, int c, Object d) { return (int) (a + b) + c + d.hashCode(); }
        public byte narrow() { return 7; }
        /** Другой примитив: раньше прокси падал на приведении, теперь — тоже честно. */
        public long wide() { return 1L << 40; }
        public String covariant() { return "text"; }
        public long ignored() { return seen = 5; }
        public void fails() throws IOException { throw new IOException("disk"); }
        @Override public String toString() { return "impl!"; }
    }

    @Test
    void callsDelegateDirectly() throws IOException {
        Impl impl = new Impl();
        Api api = Stub.of(Api.class, impl);
        assertFalse(Proxy.isProxyClass(api.getClass()));
        assertInstanceOf(StubClasses.Wrapper.class, api);
        assertEquals(1 + 2 + 3 + Integer.valueOf(4).hashCode(), api.number(1L, 2.5, 3, 4));
        assertEquals(7, api.narrow());
        assertEquals(1L << 40, api.wide());
        assertEquals("text", api.covariant());
        api.ignored();
        assertEquals(5, impl.seen);
        assertEquals("disk", assertThrows(IOException.class, api::fails).getMessage());
    }

    @Test
    void identityIsTheDelegate() {
        Impl impl = new Impl();
        Api a = Stub.of(Api.class, impl);
        Api b = Stub.of(Api.class, impl);
        assertEquals(a, b);
        assertEquals(a.hashCode(), b.hashCode());
        assertNotEquals(a, Stub.of(Api.class, new Impl()));
        assertNotEquals(a, null);
        assertNotEquals(a, "x");
        assertEquals("impl!", a.toString());
        assertSame(impl, Stub.impl(a));
        assertSame(a.getClass(), b.getClass());
        assertNull(Stub.impl("x"));
    }

    @Test
    void defaultsAreInherited() {
        Api api = Stub.of(Api.class, new Impl());
        assertSame(api, api.me());
        assertEquals("abableft", api.twice("ab", 2));
    }

    @Test
    void defaultsSpeakForTheOuterObject() {
        Api outer = Stub.of(Api.class, new Impl());
        Api inner = Stub.within(Api.class, new Impl(), outer);
        assertSame(outer, inner.me());
        assertEquals("abableft", inner.twice("ab", 2));
    }

    @Test
    void conflictingDefaultsResolveToTheFirstInterface() {
        Object both = Stub.ofAll(new Class<?>[] {Right.class, Api.class}, new Impl());
        assertEquals("right", ((Right) both).side());
        assertEquals("right", ((Left) both).side());
    }

    @Test
    void delegateMethodWinsOverConflictingDefaults() {
        Object both = Stub.ofAll(new Class<?>[] {Left.class, Right.class}, new Object() {
            @SuppressWarnings("unused")
            public String side() { return "impl"; }
        });
        assertEquals("impl", ((Right) both).side());
    }

    @Test
    void hiddenDelegateFallsBackToProxy() {
        Runnable delegate = () -> { };
        Left left = Stub.of(Left.class, delegate);
        assertTrue(Proxy.isProxyClass(left.getClass()));
        assertEquals("left", left.side());
        assertSame(delegate, Stub.impl(left));
    }

    public static final class Kind {
        public String getName() { return "kind"; }
        /** Чужой смысл того же имени: тип не подходит, ищем дальше. */
        public String getEntityId() { return "no"; }
    }

    public static final class Base implements Stub.Chained {
        private final Object[] chain = {new Kind(), this};
        public String getName() { return "base"; }
        public int getEntityId() { return 42; }
        @Override public Object[] chain() { return chain; }
    }

    @Test
    void chainedDelegatesResolveInOrder() {
        var entity = Stub.of(org.bukkit.entity.Entity.class, new Base());
        assertInstanceOf(StubClasses.Wrapper.class, entity);
        assertEquals("kind", entity.getName());
        assertEquals(42, entity.getEntityId());
        assertFalse(entity.isDead());
    }

    @Test
    void everyBigInterfaceBuilds() {
        for (Class<?> iface : List.of(org.bukkit.Server.class, org.bukkit.World.class,
                org.bukkit.entity.Player.class, org.bukkit.block.Block.class,
                org.bukkit.entity.Villager.class, org.bukkit.inventory.PlayerInventory.class,
                org.bukkit.inventory.ItemStack.class.getInterfaces()[0])) {
            assertFalse(Proxy.isProxyClass(Stub.of(iface, new Impl()).getClass()), iface.getName());
        }
        for (Class<?> impl : List.of(PlayerImpl.class, WorldImpl.class, ChunkwakeServer.class, MobImpl.class)) {
            Class<?> iface = impl == PlayerImpl.class ? org.bukkit.entity.Player.class
                    : impl == WorldImpl.class ? org.bukkit.World.class
                    : impl == ChunkwakeServer.class ? org.bukkit.Server.class : org.bukkit.entity.Zombie.class;
            assertTrue(StubClasses.buildable(new Class<?>[] {iface}, impl), impl.getName());
        }
    }
}
