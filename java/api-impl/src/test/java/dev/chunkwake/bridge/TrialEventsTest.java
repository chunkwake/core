package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;

import io.papermc.paper.event.block.VaultChangeStateEvent;
import java.io.StringReader;
import java.nio.file.Path;
import java.util.UUID;
import java.util.function.Consumer;
import org.bukkit.Material;
import org.bukkit.block.data.type.Vault;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockDispenseLootEvent;
import org.bukkit.event.block.VaultDisplayItemEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.RegisteredListener;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.Test;

/** События хранилищ: строки из Rust → событие Paper → ответ в Rust. */
class TrialEventsTest {
    private static final UUID ID = UUID.fromString("0b8f6d4c-0000-4000-8000-000000000043");

    private final ChunkwakeServer server = new ChunkwakeServer(Path.of("world"));
    private final Plugin plugin;
    private final PlayerImpl player = new PlayerImpl(server, ID, "Steve");
    private final java.util.List<Throwable> errors = new java.util.ArrayList<>();

    @org.junit.jupiter.api.BeforeAll
    static void registries() {
        RegistriesTest.vanillaSourceIfPresent();
    }

    TrialEventsTest() throws Exception {
        if (org.bukkit.Bukkit.getServer() == null) {
            org.bukkit.Bukkit.setServer(server.api);
        }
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

    /** Через тот же вход, что и ядро: таблица событий. */
    private String fire(int kind, String arg) {
        Bridge.server = server;
        server.online.put(ID, player);
        Bridge.offline = line -> "";
        return server.event(kind, ID, arg);
    }

    @Test
    void vaultStateChangeCanBeCancelled() {
        on(VaultChangeStateEvent.class, VaultChangeStateEvent.getHandlerList(), e -> {
            assertNull(e.getPlayer());
            assertEquals(Vault.State.ACTIVE, e.getCurrentState());
            assertEquals(Vault.State.UNLOCKING, e.getNewState());
            e.setCancelled(true);
        });
        assertEquals("c", fire(446, "1 2 3 - active unlocking"));
    }

    @Test
    void displayItemCanBeReplaced() {
        on(VaultDisplayItemEvent.class, VaultDisplayItemEvent.getHandlerList(),
                e -> e.setDisplayItem(new ItemStack(Material.DIAMOND, 2)));
        String reply = fire(447, "1 2 3\n" + EventTable.line(new ItemStack(Material.STONE)));
        assertEquals("i\n" + EventTable.line(new ItemStack(Material.DIAMOND, 2)), reply);
    }

    @Test
    void dispensedLootIsReturnedOnlyWhenChanged() {
        String stone = EventTable.line(new ItemStack(Material.STONE));
        String arg = "1 2 3 - minecraft:spawners/trial_chamber/key\n" + stone;
        on(BlockDispenseLootEvent.class, BlockDispenseLootEvent.getHandlerList(), e -> {
            assertNotNull(e.getLootTable());
            assertEquals(1, e.getDispensedLoot().size());
        });
        assertEquals("", fire(448, arg));
        on(BlockDispenseLootEvent.class, BlockDispenseLootEvent.getHandlerList(),
                e -> e.setDispensedLoot(java.util.List.of()));
        assertEquals("i", fire(448, arg));
    }
}
