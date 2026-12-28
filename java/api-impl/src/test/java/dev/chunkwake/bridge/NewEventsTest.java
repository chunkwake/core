package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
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

/** События, добавленные в 2026-12: строки из Rust → событие Paper → ответ в Rust. */
class NewEventsTest {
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

    NewEventsTest() throws Exception {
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

    private static final String BALL = "E:7:minecraft:snowball:00000000-0000-0000-0000-000000000007|P:" + ID;
    private static final String ARROW = "E:8:minecraft:arrow:00000000-0000-0000-0000-000000000008";

    @Test
    void swapHandsReplacesBothHands() {
        on(org.bukkit.event.player.PlayerSwapHandItemsEvent.class,
                org.bukkit.event.player.PlayerSwapHandItemsEvent.getHandlerList(), e -> {
                    assertEquals(Material.STONE, e.getMainHandItem().getType());
                    e.setMainHandItem(new ItemStack(Material.DIAMOND, 2));
                    e.setOffHandItem(null);
                });
        String reply = fire(Bridge.EVENT_SWAP_HANDS, "minecraft:stone 1\n-");
        assertEquals("i\nminecraft:diamond 2\n-", reply);
    }

    @Test
    void rconCommandAnswersToItsSender() {
        on(org.bukkit.event.server.RemoteServerCommandEvent.class,
                org.bukkit.event.server.RemoteServerCommandEvent.getHandlerList(), e -> {
                    var remote = (org.bukkit.command.RemoteConsoleCommandSender) e.getSender();
                    assertEquals("/127.0.0.1:4000", remote.getAddress().toString());
                    e.setCommand("echo hi");
                });
        assertEquals("m echo hi", send(440, "127.0.0.1 4000\nsay hi"));
        server.commandMap().register("test", new org.bukkit.command.Command("echo") {
            @Override
            public boolean execute(org.bukkit.command.CommandSender sender, String label, String[] args) {
                sender.sendMessage("got " + args[0]);
                sender.sendMessage(net.kyori.adventure.text.Component.text("by " + sender.getName()));
                return true;
            }
        });
        assertEquals("1got hi\nby Rcon\n", send(441, "127.0.0.1 4000\necho hi"));
        assertEquals("0", send(441, "127.0.0.1 4000\nnosuchcommand"));
    }

    @Test
    void queryEventEditsTheAnswer() {
        on(com.destroystokyo.paper.event.server.GS4QueryEvent.class,
                com.destroystokyo.paper.event.server.GS4QueryEvent.getHandlerList(), e -> {
                    assertEquals(com.destroystokyo.paper.event.server.GS4QueryEvent.QueryType.FULL, e.getQueryType());
                    assertEquals("127.0.0.1", e.getQuerierAddress().getHostAddress());
                    assertEquals(java.util.List.of("Ann", "Bob"), java.util.List.copyOf(e.getResponse().getPlayers()));
                    e.setResponse(e.getResponse().toBuilder().motd("New").maxPlayers(5).build());
                });
        String[] reply = send(442, "FULL 127.0.0.1 2 20 25565\nOld\n26.4.1\nworld\n1.2.3.4\nAnn Bob\n").split("\n");
        assertEquals("2 5 25565", reply[0]);
        assertEquals("New", reply[1]);
        assertEquals("Ann Bob", reply[5]);
        assertTrue(reply[6].startsWith("Chunkwake on 26.4.1"), reply[6]);
    }

    @Test
    void swapHandsCancel() {
        on(org.bukkit.event.player.PlayerSwapHandItemsEvent.class,
                org.bukkit.event.player.PlayerSwapHandItemsEvent.getHandlerList(), e -> e.setCancelled(true));
        assertEquals("c", fire(Bridge.EVENT_SWAP_HANDS, "-\nminecraft:stone 1"));
    }

    @Test
    void consumeSeesItemAndHand() {
        on(org.bukkit.event.player.PlayerItemConsumeEvent.class,
                org.bukkit.event.player.PlayerItemConsumeEvent.getHandlerList(), e -> {
                    assertEquals(Material.BREAD, e.getItem().getType());
                    assertEquals(org.bukkit.inventory.EquipmentSlot.OFF_HAND, e.getHand());
                    e.setCancelled(true);
                });
        assertEquals("c", fire(Bridge.EVENT_CONSUME, "OFF_HAND\nminecraft:bread 3"));
    }

    @Test
    void foodLevelOverride() {
        on(org.bukkit.event.entity.FoodLevelChangeEvent.class,
                org.bukkit.event.entity.FoodLevelChangeEvent.getHandlerList(), e -> {
                    assertEquals(17, e.getFoodLevel());
                    assertEquals(Material.BREAD, e.getItem().getType());
                    e.setFoodLevel(5);
                });
        assertEquals("5", fire(Bridge.EVENT_FOOD_LEVEL, "17 minecraft:bread"));
    }

    @Test
    void projectileLaunchHasShooter() {
        on(org.bukkit.event.entity.ProjectileLaunchEvent.class,
                org.bukkit.event.entity.ProjectileLaunchEvent.getHandlerList(), e -> {
                    assertInstanceOf(org.bukkit.entity.Snowball.class, e.getEntity());
                    assertSame(player.api, e.getEntity().getShooter());
                    e.setCancelled(true);
                });
        assertEquals("c", send(Bridge.EVENT_PROJECTILE_LAUNCH, BALL));
    }

    @Test
    void projectileHitBlockAndPlayer() {
        int[] hits = new int[2];
        on(org.bukkit.event.entity.ProjectileHitEvent.class,
                org.bukkit.event.entity.ProjectileHitEvent.getHandlerList(), e -> {
                    assertInstanceOf(org.bukkit.entity.Arrow.class, e.getEntity());
                    if (e.getHitBlock() != null) {
                        assertEquals(3, e.getHitBlock().getX());
                        hits[0]++;
                    } else {
                        hits[1]++;
                        e.setCancelled(true);
                    }
                });
        assertEquals("", send(Bridge.EVENT_PROJECTILE_HIT, ARROW + " 3.5 64.2 1.5\nB 3 64 1"));
        assertEquals("c", send(Bridge.EVENT_PROJECTILE_HIT, ARROW + " 3.5 64.2 1.5\n-"));
        assertEquals(1, hits[0]);
        assertEquals(1, hits[1]);
    }

    @Test
    void bedEnterAllowAndResult() {
        on(org.bukkit.event.player.PlayerBedEnterEvent.class,
                org.bukkit.event.player.PlayerBedEnterEvent.getHandlerList(), e -> {
                    assertEquals(org.bukkit.event.player.PlayerBedEnterEvent.BedEnterResult.NOT_POSSIBLE_NOW,
                            e.getBedEnterResult());
                    e.setUseBed(Event.Result.ALLOW);
                });
        assertEquals("a", fire(Bridge.EVENT_BED_ENTER, "1 64 2 NOT_POSSIBLE_NOW"));
    }

    @Test
    void mobProjectileHitHasMobShooter() {
        Bridge.server = server;
        on(org.bukkit.event.entity.ProjectileHitEvent.class,
                org.bukkit.event.entity.ProjectileHitEvent.getHandlerList(), e -> {
                    assertInstanceOf(org.bukkit.entity.Skeleton.class, e.getEntity().getShooter());
                    e.setCancelled(true);
                });
        assertEquals("c", send(Bridge.EVENT_PROJECTILE_HIT,
                ARROW + "|M:9:skeleton 1.5 64.5 1.5\n-"));
    }

    @Test
    void portalEventChangesSearchAndCreation() {
        String arg = "NETHER_PORTAL 8 64 8 0 0 1 64 1 0 0 minecraft:overworld minecraft:overworld 16";
        on(org.bukkit.event.player.PlayerTeleportEvent.class,
                org.bukkit.event.player.PlayerTeleportEvent.getHandlerList(),
                e -> errors.add(new AssertionError("teleport listener saw a portal event")));
        on(org.bukkit.event.player.PlayerPortalEvent.class,
                org.bukkit.event.player.PlayerPortalEvent.getHandlerList(), e -> {
                    assertEquals(org.bukkit.event.player.PlayerTeleportEvent.TeleportCause.NETHER_PORTAL, e.getCause());
                    assertEquals(16, e.getSearchRadius());
                    e.setSearchRadius(32);
                    e.setCanCreatePortal(false);
                });
        assertEquals("p 1.0 64.0 1.0 0.0 0.0 minecraft:overworld 32 0", fire(Bridge.EVENT_TELEPORT, arg));
    }

    @Test
    void vehicleEnterAndExit() {
        on(org.bukkit.event.vehicle.VehicleEnterEvent.class,
                org.bukkit.event.vehicle.VehicleEnterEvent.getHandlerList(), e -> {
                    assertInstanceOf(org.bukkit.entity.Boat.class, e.getVehicle());
                    assertSame(player.api, e.getEntered());
                    e.setCancelled(true);
                });
        assertEquals("c", fire(Bridge.EVENT_VEHICLE_ENTER, "OAK_BOAT 7 1.5 63 2.5"));
        on(org.bukkit.event.vehicle.VehicleExitEvent.class,
                org.bukkit.event.vehicle.VehicleExitEvent.getHandlerList(), e -> {
                    assertInstanceOf(org.bukkit.entity.minecart.RideableMinecart.class, e.getVehicle());
                    e.setCancelled(true);
                });
        assertEquals("c", fire(Bridge.EVENT_VEHICLE_EXIT, "MINECART 8 1.5 63 2.5"));
    }

    @Test
    void hangingPlaceAndBreak() {
        on(org.bukkit.event.hanging.HangingPlaceEvent.class,
                org.bukkit.event.hanging.HangingPlaceEvent.getHandlerList(), e -> {
                    assertInstanceOf(org.bukkit.entity.ItemFrame.class, e.getEntity());
                    assertEquals(org.bukkit.block.BlockFace.NORTH, e.getBlockFace());
                    assertEquals(5, e.getBlock().getZ());
                    e.setCancelled(true);
                });
        assertEquals("c", fire(Bridge.EVENT_HANGING_PLACE, "ITEM_FRAME 1 64 4 NORTH"));
        on(org.bukkit.event.hanging.HangingBreakByEntityEvent.class,
                org.bukkit.event.hanging.HangingBreakByEntityEvent.getHandlerList(), e -> {
                    assertInstanceOf(org.bukkit.entity.Painting.class, e.getEntity());
                    assertSame(player.api, e.getRemover());
                    e.setCancelled(true);
                });
        assertEquals("c", fire(Bridge.EVENT_HANGING_BREAK, "PAINTING 9 1 64 4"));
    }

    @Test
    void craftItemOnResultSlot() {
        boolean[] seen = new boolean[1];
        Bridge.offline = line -> "";
        on(org.bukkit.event.inventory.CraftItemEvent.class,
                org.bukkit.event.inventory.CraftItemEvent.getHandlerList(), e -> {
                    assertNotNull(e.getRecipe());
                    assertEquals(Material.CRAFTING_TABLE, e.getRecipe().getResult().getType());
                    seen[0] = true;
                    e.setCancelled(true);
                });
        String reply = fire(Bridge.EVENT_INVENTORY_CLICK,
                "CRAFTING -1 5 0 0 0\nminecraft:crafting_table 1\nminecraft:oak_planks 1\nminecraft:oak_planks 1\n"
                        + "minecraft:oak_planks 1\nminecraft:oak_planks 1\nminecraft:crafting_table 1\n-");
        assertTrue(seen[0]);
        assertTrue(reply.startsWith("c"));
    }

    @Test
    void entityTargetBatchCancelsOnlyChosen() {
        Bridge.server = server;
        on(org.bukkit.event.entity.EntityTargetEvent.class,
                org.bukkit.event.entity.EntityTargetEvent.getHandlerList(), e -> {
                    if (e.getTarget() == null) {
                        assertEquals(org.bukkit.event.entity.EntityTargetEvent.TargetReason.FORGOT_TARGET, e.getReason());
                        return;
                    }
                    assertInstanceOf(org.bukkit.event.entity.EntityTargetLivingEntityEvent.class, e);
                    e.setCancelled(true);
                });
        String reply = server.event(Bridge.EVENT_ENTITY_TARGET, new UUID(0, 0),
                "5 zombie M 6 cow\n7 skeleton -");
        assertEquals("c\n", reply);
    }

    @Test
    void villagerReplenishTradeEvent() {
        Bridge.server = server;
        UUID villagerUuid = UUID.fromString("12345678-1234-4234-8234-123456789abc");
        boolean[] seen = new boolean[1];
        on(org.bukkit.event.entity.VillagerReplenishTradeEvent.class,
                org.bukkit.event.entity.VillagerReplenishTradeEvent.getHandlerList(), e -> {
                    assertInstanceOf(org.bukkit.entity.Villager.class, e.getEntity());
                    assertEquals(org.bukkit.entity.EntityType.VILLAGER, e.getEntity().getType());
                    assertEquals(villagerUuid, e.getEntity().getUniqueId());
                    assertEquals(42, e.getEntity().getEntityId());
                    assertEquals(10, e.getEntity().getLocation().getBlockX());
                    var recipe = e.getRecipe();
                    assertEquals(Material.BREAD, recipe.getResult().getType());
                    assertEquals(1, recipe.getResult().getAmount());
                    assertEquals(2, recipe.getUses());
                    assertEquals(12, recipe.getMaxUses());
                    assertTrue(recipe.hasExperienceReward());
                    assertEquals(5, recipe.getVillagerExperience());
                    assertEquals(0.05f, recipe.getPriceMultiplier(), 1e-6f);
                    assertEquals(3, recipe.getDemand());
                    assertEquals(-4, recipe.getSpecialPrice());
                    assertTrue(recipe.shouldIgnoreDiscounts());
                    assertEquals(2, recipe.getIngredients().size());
                    assertEquals(Material.WHEAT, recipe.getIngredients().get(0).getType());
                    assertEquals(20, recipe.getIngredients().get(0).getAmount());
                    assertEquals(Material.EMERALD, recipe.getIngredients().get(1).getType());
                    assertEquals(1, recipe.getIngredients().get(1).getAmount());
                    seen[0] = true;
                    e.setCancelled(true);
                });
        String arg = "minecraft:overworld\n42 " + villagerUuid
                + " minecraft:villager 10.5 64.0 -3.25 90.0\n"
                + "2 12 5 0.05 3 -4 1 1\n"
                + "minecraft:wheat 20\nminecraft:emerald 1\nminecraft:bread 1";
        assertEquals("c", server.event(Bridge.EVENT_VILLAGER_REPLENISH, new UUID(0, 0), arg));
        assertTrue(seen[0]);
    }

    @Test
    void phantomPreSpawnEvent() {
        Bridge.server = server;
        boolean[] seen = new boolean[1];
        on(com.destroystokyo.paper.event.entity.PhantomPreSpawnEvent.class,
                com.destroystokyo.paper.event.entity.PhantomPreSpawnEvent.getHandlerList(), e -> {
                    assertEquals(org.bukkit.entity.EntityType.PHANTOM, e.getType());
                    assertEquals(org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.NATURAL, e.getReason());
                    assertEquals(10, e.getSpawnLocation().getBlockX());
                    assertEquals(70, e.getSpawnLocation().getBlockY());
                    assertEquals(-3, e.getSpawnLocation().getBlockZ());
                    assertSame(server.overworld.api, e.getSpawnLocation().getWorld());
                    assertInstanceOf(Player.class, e.getSpawningEntity());
                    assertEquals(org.bukkit.entity.EntityType.PLAYER, e.getSpawningEntity().getType());
                    assertEquals(ID, e.getSpawningEntity().getUniqueId());
                    seen[0] = true;
                });
        assertEquals("", server.event(Bridge.EVENT_PHANTOM_PRE_SPAWN, new UUID(0, 0),
                "minecraft:overworld 10 70 -3 " + ID));
        assertTrue(seen[0]);

        boolean[] abort = new boolean[1];
        on(com.destroystokyo.paper.event.entity.PhantomPreSpawnEvent.class,
                com.destroystokyo.paper.event.entity.PhantomPreSpawnEvent.getHandlerList(), e -> {
                    e.setCancelled(true);
                    e.setShouldAbortSpawn(abort[0]);
                });
        assertEquals("c", server.event(Bridge.EVENT_PHANTOM_PRE_SPAWN, new UUID(0, 0),
                "minecraft:overworld 10 70 -3 " + ID));
        abort[0] = true;
        assertEquals("a", server.event(Bridge.EVENT_PHANTOM_PRE_SPAWN, new UUID(0, 0),
                "minecraft:overworld 10 70 -3 " + ID));
    }

    @Test
    void worldEvents() {
        on(org.bukkit.event.weather.WeatherChangeEvent.class,
                org.bukkit.event.weather.WeatherChangeEvent.getHandlerList(), e -> {
                    assertTrue(e.toWeatherState());
                    assertEquals(org.bukkit.event.weather.WeatherChangeEvent.Cause.NATURAL, e.getCause());
                    e.setCancelled(true);
                });
        assertEquals("c", server.event(Bridge.EVENT_WEATHER_CHANGE, new UUID(0, 0), "1 NATURAL"));
        on(org.bukkit.event.block.BlockIgniteEvent.class,
                org.bukkit.event.block.BlockIgniteEvent.getHandlerList(), e -> {
                    assertEquals(org.bukkit.event.block.BlockIgniteEvent.IgniteCause.SPREAD, e.getCause());
                    assertNotNull(e.getIgnitingBlock());
                    e.setCancelled(true);
                });
        assertEquals("c", server.event(Bridge.EVENT_IGNITE, new UUID(0, 0), "1 64 1 SPREAD 1 64 2 -"));
        on(org.bukkit.event.block.BlockBurnEvent.class,
                org.bukkit.event.block.BlockBurnEvent.getHandlerList(), e -> e.setCancelled(true));
        assertEquals("c", server.event(Bridge.EVENT_BURN, new UUID(0, 0), "1 64 1 1 64 2"));
        on(org.bukkit.event.block.LeavesDecayEvent.class,
                org.bukkit.event.block.LeavesDecayEvent.getHandlerList(), e -> e.setCancelled(true));
        assertEquals("c", server.event(Bridge.EVENT_LEAVES_DECAY, new UUID(0, 0), "4 70 4"));
    }

    @Test
    void cooldownAndExhaustionCanBeChanged() {
        on(io.papermc.paper.event.player.PlayerItemCooldownEvent.class,
                io.papermc.paper.event.player.PlayerItemCooldownEvent.getHandlerList(), e -> {
                    assertEquals(Material.ENDER_PEARL, e.getType());
                    e.setCooldown(e.getCooldown() * 2);
                });
        assertEquals("40", send(342, "minecraft:ender_pearl minecraft:ender_pearl 20"));
        on(org.bukkit.event.entity.EntityExhaustionEvent.class,
                org.bukkit.event.entity.EntityExhaustionEvent.getHandlerList(), e -> {
                    assertEquals(org.bukkit.event.entity.EntityExhaustionEvent.ExhaustionReason.ATTACK,
                            e.getExhaustionReason());
                    e.setCancelled(true);
                });
        assertEquals("c", send(343, "ATTACK 0.1"));
    }

    @Test
    void borderEventsChangeSizeAndCenter() {
        on(io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent.class,
                io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent.getHandlerList(), e -> {
                    assertEquals(100.0, e.getOldSize());
                    e.setNewSize(300);
                });
        assertEquals("300.0 20", send(333, "minecraft:overworld 100 200 20"));
        on(io.papermc.paper.event.world.border.WorldBorderCenterChangeEvent.class,
                io.papermc.paper.event.world.border.WorldBorderCenterChangeEvent.getHandlerList(),
                e -> e.setCancelled(true));
        assertEquals("c", send(335, "minecraft:overworld 0 0 5 5"));
    }

    @Test
    void whitelistEventNamesPlayerAndStatus() {
        on(io.papermc.paper.event.server.WhitelistStateUpdateEvent.class,
                io.papermc.paper.event.server.WhitelistStateUpdateEvent.getHandlerList(), e -> {
                    assertEquals("Guest", e.getPlayerProfile().getName());
                    e.setCancelled(e.getStatus()
                            == io.papermc.paper.event.server.WhitelistStateUpdateEvent.WhitelistStatus.ADDED);
                });
        assertEquals("c", send(336, "Guest ADDED -"));
        assertEquals("", send(336, "Guest REMOVED -"));
    }

    @Test
    void suggestionsAndCommandsCanBeFiltered() {
        on(com.destroystokyo.paper.event.brigadier.AsyncPlayerSendSuggestionsEvent.class,
                com.destroystokyo.paper.event.brigadier.AsyncPlayerSendSuggestionsEvent.getHandlerList(), e -> {
                    assertEquals("/t a", e.getBuffer());
                    var range = e.getSuggestions().getRange();
                    e.setSuggestions(new com.mojang.brigadier.suggestion.Suggestions(range,
                            java.util.List.of(new com.mojang.brigadier.suggestion.Suggestion(range, "only"))));
                });
        assertEquals("3 1\nonly", send(420, "3 1\n/t a\nab\nac"));
        on(com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent.class,
                com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent.getHandlerList(), e -> {
                    if (e.isAsynchronous() || e.hasFiredAsync()) {
                        e.getCommandNode().getChildren().removeIf(
                                n -> ((com.mojang.brigadier.tree.CommandNode<?>) n).getName().equals("secret"));
                    }
                });
        var names = new java.util.LinkedHashSet<>(java.util.List.of("open", "secret"));
        ConnectionEvents.sendCommands(player.api, names);
        assertEquals(java.util.Set.of("open"), names);
    }

    @Test
    void chatDecorateReplacesText() {
        on(io.papermc.paper.event.player.AsyncChatDecorateEvent.class,
                io.papermc.paper.event.player.AsyncChatDecorateEvent.getHandlerList(),
                e -> e.result(net.kyori.adventure.text.Component.text("chat")));
        on(io.papermc.paper.event.player.AsyncChatCommandDecorateEvent.class,
                io.papermc.paper.event.player.AsyncChatCommandDecorateEvent.getHandlerList(),
                e -> e.result(net.kyori.adventure.text.Component.text("command")));
        var hi = net.kyori.adventure.text.Component.text("hi");
        assertEquals(net.kyori.adventure.text.Component.text("chat"),
                ConnectionEvents.decorate(player.api, false, hi));
        assertTrue(send(422, "hi").contains("command"));
    }

    @Test
    void movementAttackAndUnknownEntity() {
        on(io.papermc.paper.event.player.PlayerFailMoveEvent.class,
                io.papermc.paper.event.player.PlayerFailMoveEvent.getHandlerList(), e -> {
                    assertEquals(9.0, e.getTo().getX());
                    assertEquals(io.papermc.paper.event.player.PlayerFailMoveEvent.FailReason.CLIPPED_INTO_BLOCK,
                            e.getFailReason());
                    assertFalse(e.getLogWarning());
                    e.setAllowed(true);
                    e.setLogWarning(false);
                });
        assertEquals("1 0", send(425, "1 64 1 0 0 9 64 1 90 0 CLIPPED_INTO_BLOCK 0"));
        var seen = new java.util.ArrayList<Integer>();
        on(com.destroystokyo.paper.event.player.PlayerUseUnknownEntityEvent.class,
                com.destroystokyo.paper.event.player.PlayerUseUnknownEntityEvent.getHandlerList(), e -> {
                    assertTrue(e.isAttack());
                    seen.add(e.getEntityId());
                });
        send(426, "77 1 HAND -");
        assertEquals(java.util.List.of(77), seen);
        var ticks = new java.util.ArrayList<Player>();
        on(io.papermc.paper.event.packet.ClientTickEndEvent.class,
                io.papermc.paper.event.packet.ClientTickEndEvent.getHandlerList(), e -> ticks.add(e.getPlayer()));
        send(424, "");
        assertEquals(1, ticks.size());
    }

    @Test
    void inventoryEventsFromPlayerActions() {
        on(io.papermc.paper.event.inventory.ItemCraftedEvent.class,
                io.papermc.paper.event.inventory.ItemCraftedEvent.getHandlerList(),
                e -> assertEquals(Material.STICK, e.getCraftedItem().getType()));
        assertEquals("", send(423, "\nminecraft:stick 4"));
        on(io.papermc.paper.event.player.PlayerMapFilledEvent.class,
                io.papermc.paper.event.player.PlayerMapFilledEvent.getHandlerList(),
                e -> e.setCreatedMap(new ItemStack(Material.PAPER, 2)));
        assertEquals("minecraft:paper 2", send(429, "\nminecraft:map 1\nminecraft:filled_map 1"));
        on(io.papermc.paper.event.player.PlayerSwapWithEquipmentSlotEvent.class,
                io.papermc.paper.event.player.PlayerSwapWithEquipmentSlotEvent.getHandlerList(), e -> {
                    assertEquals(org.bukkit.inventory.EquipmentSlot.HEAD, e.getSlot());
                    e.setCancelled(true);
                });
        assertEquals("c", send(430, "HEAD\nminecraft:iron_helmet 1\n-"));
        on(com.destroystokyo.paper.event.player.PlayerReadyArrowEvent.class,
                com.destroystokyo.paper.event.player.PlayerReadyArrowEvent.getHandlerList(), e -> {
                    assertEquals(Material.BOW, e.getBow().getType());
                    e.setCancelled(true);
                });
        assertEquals("c", send(431, "\nminecraft:bow 1\nminecraft:arrow 5"));
    }

    @Test
    void bedAndBeacon() {
        on(io.papermc.paper.event.player.PlayerBedFailEnterEvent.class,
                io.papermc.paper.event.player.PlayerBedFailEnterEvent.getHandlerList(), e -> {
                    assertEquals(io.papermc.paper.event.player.PlayerBedFailEnterEvent.FailReason.NOT_SAFE,
                            e.getFailReason());
                    e.setWillExplode(true);
                    e.setMessage(null);
                });
        assertEquals("1\n-", send(427, "NOT_SAFE 1 64 1 0\n-"));
        on(io.papermc.paper.event.player.PlayerChangeBeaconEffectEvent.class,
                io.papermc.paper.event.player.PlayerChangeBeaconEffectEvent.getHandlerList(), e -> {
                    assertEquals(org.bukkit.potion.PotionEffectType.SPEED, e.getPrimary());
                    e.setSecondary(org.bukkit.potion.PotionEffectType.REGENERATION);
                    e.setConsumeItem(false);
                });
        assertEquals("minecraft:speed minecraft:regeneration 0", send(428, "1 64 1 minecraft:speed -"));
    }

    @Test
    void handshakeCanRewriteOrRefuse() {
        var type = com.destroystokyo.paper.event.player.PlayerHandshakeEvent.class;
        var list = com.destroystokyo.paper.event.player.PlayerHandshakeEvent.getHandlerList();
        on(type, list, e -> {
            if (e.getOriginalHandshake().equals("proxy")) {
                e.setCancelled(false);
                e.setServerHostname("play.example");
                e.setSocketAddressHostname("10.0.0.7");
                e.setUniqueId(ID);
                e.setPropertiesJson("[{\"name\":\"textures\",\"value\":\"v\",\"signature\":\"s\"}]");
            } else if (e.getOriginalHandshake().equals("bad")) {
                e.setCancelled(false);
                e.setFailed(true);
            }
        });
        assertEquals("s 10.0.0.7 " + ID + "\ntextures v s", send(438, "1.2.3.4\nproxy"));
        assertTrue(send(438, "1.2.3.4\nbad").startsWith("f "));
        assertEquals("", send(438, "1.2.3.4\nplain"));
    }

    @Test
    void profileEventsAvoidTheRequest() {
        var seen = new java.util.ArrayList<String>();
        on(com.destroystokyo.paper.event.profile.PreLookupProfileEvent.class,
                com.destroystokyo.paper.event.profile.PreLookupProfileEvent.getHandlerList(), e -> {
                    seen.add(e.getName());
                    e.setUUID(ID);
                });
        on(com.destroystokyo.paper.event.profile.PreFillProfileEvent.class,
                com.destroystokyo.paper.event.profile.PreFillProfileEvent.getHandlerList(),
                e -> e.getPlayerProfile().setProperty(
                        new com.destroystokyo.paper.profile.ProfileProperty("textures", "v")));
        var result = ProfileSession.fetchByName("Alex");
        assertEquals(ID, result.id());
        assertEquals("textures", result.properties().get(0).getName());
        assertEquals(java.util.List.of("Alex"), seen);
    }

    @Test
    void reloadAndServiceEvents() {
        var causes = new java.util.ArrayList<Object>();
        on(io.papermc.paper.event.server.ServerResourcesReloadedEvent.class,
                io.papermc.paper.event.server.ServerResourcesReloadedEvent.getHandlerList(),
                e -> causes.add(e.getCause()));
        send(437, "COMMAND");
        assertEquals(java.util.List.of(
                io.papermc.paper.event.server.ServerResourcesReloadedEvent.Cause.COMMAND), causes);
        // Службы шлёт сам `SimpleServicesManager` из paper-api.
        var services = new java.util.ArrayList<String>();
        on(org.bukkit.event.server.ServiceRegisterEvent.class,
                org.bukkit.event.server.ServiceRegisterEvent.getHandlerList(), e -> services.add("+"));
        on(org.bukkit.event.server.ServiceUnregisterEvent.class,
                org.bukkit.event.server.ServiceUnregisterEvent.getHandlerList(), e -> services.add("-"));
        Runnable service = () -> {};
        server.api.getServicesManager().register(Runnable.class, service, plugin,
                org.bukkit.plugin.ServicePriority.Normal);
        server.api.getServicesManager().unregister(service);
        assertEquals(java.util.List.of("+", "-"), services);
    }
}
