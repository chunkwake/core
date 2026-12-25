package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertInstanceOf;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.StringReader;
import java.nio.file.Path;
import java.util.UUID;
import java.util.function.Consumer;
import org.bukkit.Material;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.entity.Player;
import org.bukkit.event.Listener;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.RegisteredListener;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.Test;

/** События мобов и блоков: строки из Rust → событие Paper → ответ в Rust. */
class MobEventsTest {
    private static final UUID ID = UUID.fromString("0b8f6d4c-0000-4000-8000-000000000042");

    private final ChunkwakeServer server = new ChunkwakeServer(Path.of("world"));
    private final Plugin plugin;
    private final PlayerImpl player = new PlayerImpl(server, ID, "Steve");

    /** Исключения слушателей: Bukkit их глотает, тест должен их видеть. */
    private final java.util.List<Throwable> errors = new java.util.ArrayList<>();

    @org.junit.jupiter.api.BeforeAll
    static void registries() {
        RegistriesTest.vanillaSourceIfPresent();
    }

    MobEventsTest() throws Exception {
        if (org.bukkit.Bukkit.getServer() == null) {
            org.bukkit.Bukkit.setServer(server.api);
        }
        // Снимок игрока без Rust: мир — оверворлд.
        var last = PlayerImpl.class.getDeclaredField("last");
        last.setAccessible(true);
        last.set(player, new PlayerImpl.Seen(0, PlayerImpl.State.parse("20 20 5 0 0 0 0.5 64 0.5 0 0")));
        player.online = false;
        plugin = Stub.of(Plugin.class, new PaperCommandsTest.FakePlugin(
                new PluginDescriptionFile(new StringReader("name: T\nversion: 1\nmain: t.T\n")), true));
    }

    @AfterEach
    void unregister() {
        HandlerList.unregisterAll(plugin);
        Bridge.offline = null;
        if (!errors.isEmpty()) {
            throw new AssertionError("listener failed", errors.get(0));
        }
    }

    private <E extends Event> void on(Class<E> type, HandlerList handlers, Consumer<E> body) {
        handlers.register(new RegisteredListener(new Listener() {}, (l, e) -> {
            if (type.isInstance(e)) {
                try {
                    body.accept(type.cast(e));
                } catch (Throwable t) {
                    errors.add(t);
                }
            }
        }, EventPriority.NORMAL, plugin, false));
    }

    private String fire(int kind, String arg) {
        return Events.fire(server.api.getPluginManager(), player, kind, arg);
    }

    /** Через тот же вход, что и ядро: таблица событий, игрок в сети. */
    private String send(int kind, String arg) {
        Bridge.server = server;
        server.online.put(ID, player);
        Bridge.offline = line -> "";
        return server.event(kind, ID, arg);
    }

    private static final String TURTLE = "M:11:turtle";
    private static final String ZOMBIE = "M:12:zombie";

    @Test
    void dyeKeepsCancelsAndRecolours() {
        var list = io.papermc.paper.event.entity.EntityDyeEvent.getHandlerList();
        assertEquals("RED", send(360, "M:1:sheep RED " + ID));
        on(io.papermc.paper.event.entity.EntityDyeEvent.class, list, e -> {
            assertSame(player.api, e.getPlayer());
            e.setColor(org.bukkit.DyeColor.BLUE);
        });
        assertEquals("BLUE", send(360, "M:1:sheep RED " + ID));
        on(io.papermc.paper.event.entity.EntityDyeEvent.class, list, e -> e.setCancelled(true));
        assertEquals("c", send(360, "M:1:sheep RED " + ID));
    }

    @Test
    void turtleEggCountAndHome() {
        on(com.destroystokyo.paper.event.entity.TurtleLayEggEvent.class,
                com.destroystokyo.paper.event.entity.TurtleLayEggEvent.getHandlerList(), e -> {
                    assertEquals(3, e.getEggCount());
                    e.setEggCount(4);
                });
        assertEquals("4", send(366, TURTLE + " 1 64 2 3"));
        on(com.destroystokyo.paper.event.entity.TurtleGoHomeEvent.class,
                com.destroystokyo.paper.event.entity.TurtleGoHomeEvent.getHandlerList(),
                e -> e.setCancelled(true));
        assertEquals("c", send(364, TURTLE));
    }

    @Test
    void jumpIgniteLungeAndConstruct() {
        on(com.destroystokyo.paper.event.entity.EntityJumpEvent.class,
                com.destroystokyo.paper.event.entity.EntityJumpEvent.getHandlerList(),
                e -> e.setCancelled(true));
        assertEquals("c", send(367, ZOMBIE));
        on(io.papermc.paper.event.entity.EntityIgniteEvent.class,
                io.papermc.paper.event.entity.EntityIgniteEvent.getHandlerList(), e -> {
                    assertEquals(80, e.getFuseTime());
                    e.setFuseTime(10);
                });
        assertEquals("10", send(383, ZOMBIE + " 80"));
        on(io.papermc.paper.event.entity.EntityLungeEvent.class,
                io.papermc.paper.event.entity.EntityLungeEvent.getHandlerList(), e -> e.setLungePower(3));
        assertEquals("3", send(392, "P:" + ID + " 1"));
        on(io.papermc.paper.event.entity.EntityConstructEvent.class,
                io.papermc.paper.event.entity.EntityConstructEvent.getHandlerList(), e -> {
                    assertEquals(2, e.getBlocks().size());
                    e.setCancelled(true);
                });
        assertEquals("c", send(375, "M:13:snow_golem 0,64,0;0,63,0"));
    }

    @Test
    void crossbowMayKeepAmmo() {
        on(io.papermc.paper.event.entity.EntityLoadCrossbowEvent.class,
                io.papermc.paper.event.entity.EntityLoadCrossbowEvent.getHandlerList(),
                e -> e.setConsumeItem(false));
        assertEquals("k", send(393, "P:" + ID + " HAND\nminecraft:crossbow 1"));
    }

    @Test
    void smashAttemptResultOverrides() {
        var list = io.papermc.paper.event.entity.EntityAttemptSmashAttackEvent.getHandlerList();
        String arg = "P:" + ID + " " + ZOMBIE + " 0\nminecraft:mace 1";
        assertEquals("0", send(390, arg));
        on(io.papermc.paper.event.entity.EntityAttemptSmashAttackEvent.class, list,
                e -> e.setResult(Event.Result.ALLOW));
        assertEquals("1", send(390, arg));
    }

    @Test
    void itemDamageAlsoFiresEntityDamageItem() {
        on(io.papermc.paper.event.entity.EntityDamageItemEvent.class,
                io.papermc.paper.event.entity.EntityDamageItemEvent.getHandlerList(), e -> {
                    assertEquals(1, e.getDamage());
                    e.setDamage(3);
                });
        assertEquals("3", send(119, "1 1\nminecraft:iron_pickaxe 1"));
    }
}
