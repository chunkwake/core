package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.io.StringReader;
import java.nio.file.Path;
import java.util.UUID;
import java.util.function.Consumer;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.RegisteredListener;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.Test;

/** События мелких механик: строки из Rust → событие Paper → ответ в Rust. */
class SmallEventsTest {
    private static final UUID ID = UUID.fromString("0b8f6d4c-0000-4000-8000-000000000043");

    private final ChunkwakeServer server = new ChunkwakeServer(Path.of("world"));
    private final Plugin plugin;
    private final PlayerImpl player = new PlayerImpl(server, ID, "Steve");
    private final java.util.List<Throwable> errors = new java.util.ArrayList<>();

    @org.junit.jupiter.api.BeforeAll
    static void registries() {
        RegistriesTest.vanillaSourceIfPresent();
    }

    SmallEventsTest() throws Exception {
        if (org.bukkit.Bukkit.getServer() == null) {
            org.bukkit.Bukkit.setServer(server.api);
        }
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

    private String send(int kind, String arg) {
        Bridge.server = server;
        server.online.put(ID, player);
        Bridge.offline = line -> "";
        return server.event(kind, ID, arg);
    }

    @Test
    void batShulkerAndEnderman() {
        on(org.bukkit.event.entity.BatToggleSleepEvent.class,
                org.bukkit.event.entity.BatToggleSleepEvent.getHandlerList(), e -> {
                    assertEquals(true, e.isAwake());
                    e.setCancelled(true);
                });
        assertEquals("c", send(396, "M:1:bat 1"));
        on(io.papermc.paper.event.entity.ShulkerDuplicateEvent.class,
                io.papermc.paper.event.entity.ShulkerDuplicateEvent.getHandlerList(),
                e -> e.setCancelled(true));
        assertEquals("c", send(225, "M:2:shulker M:3:shulker"));
        on(com.destroystokyo.paper.event.entity.EndermanEscapeEvent.class,
                com.destroystokyo.paper.event.entity.EndermanEscapeEvent.getHandlerList(), e -> {
                    assertEquals("INDIRECT", e.getReason().name());
                    e.setCancelled(true);
                });
        assertEquals("c", send(401, "M:4:enderman INDIRECT"));
        on(com.destroystokyo.paper.event.entity.EndermanAttackPlayerEvent.class,
                com.destroystokyo.paper.event.entity.EndermanAttackPlayerEvent.getHandlerList(),
                e -> e.setCancelled(true));
        assertEquals("c", send(400, "M:4:enderman P:" + ID));
    }

    @Test
    void waterSplashListsFollowThePlugin() {
        String arg = "0.5 64 0.5 - - - - -\n-\nM:5:blaze\n\nM:6:axolotl";
        assertEquals("M:5:blaze\n\nM:6:axolotl", send(197, arg));
        on(io.papermc.paper.event.entity.WaterBottleSplashEvent.class,
                io.papermc.paper.event.entity.WaterBottleSplashEvent.getHandlerList(),
                e -> e.getToDamage().forEach(e::doNotDamageAsWaterSensitive));
        assertEquals("\n\nM:6:axolotl", send(197, arg));
    }

    @Test
    void spawnRadiusAndRaiders() {
        on(com.destroystokyo.paper.event.entity.PlayerNaturallySpawnCreaturesEvent.class,
                com.destroystokyo.paper.event.entity.PlayerNaturallySpawnCreaturesEvent.getHandlerList(),
                e -> e.setSpawnRadius((byte) 3));
        assertEquals("3", send(410, "8"));
        on(org.bukkit.event.block.BellResonateEvent.class,
                org.bukkit.event.block.BellResonateEvent.getHandlerList(),
                e -> e.getResonatedEntities().remove(0));
        assertEquals(";M:8:vindicator", send(398, "0 64 0\nM:7:pillager;M:8:vindicator"));
        on(io.papermc.paper.event.block.BellRevealRaiderEvent.class,
                io.papermc.paper.event.block.BellRevealRaiderEvent.getHandlerList(),
                e -> e.setCancelled(true));
        assertEquals("c", send(399, "0 64 0 M:7:pillager"));
    }
}
