package dev.chunkwake.bridge;

import io.papermc.paper.chat.ChatRenderer;
import io.papermc.paper.event.player.AsyncChatEvent;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.Set;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.chat.SignedMessage;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.Bukkit;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.BlockState;
import org.bukkit.entity.Player;
import org.bukkit.event.block.Action;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerInteractEvent;
import org.bukkit.event.player.PlayerMoveEvent;
import org.bukkit.inventory.EquipmentSlot;
import java.util.List;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.World;
import org.bukkit.damage.DamageSource;
import org.bukkit.damage.DamageType;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Item;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityPickupItemEvent;
import org.bukkit.event.entity.PlayerDeathEvent;
import org.bukkit.event.player.PlayerDropItemEvent;
import org.bukkit.event.player.PlayerGameModeChangeEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.PluginManager;

/**
 * События с ответом из Rust ({@code chunkwake_net::live::Event}): аргумент и
 * ответ — строки, поля через пробел, записи через {@code \n}.
 */
final class Events {
    private Events() {}

    /**
     * `VillagerReplenishTradeEvent` из Rust: аргумент и ответ — см.
     * {@code live::Event::VillagerReplenish}. Возвращает {@code c} при отмене.
     */
    static String villagerReplenish(PluginManager plugins, ChunkwakeServer server, String arg) {
        String[] lines = arg.split("\n", -1);
        if (lines.length < 6) {
            return "";
        }
        String dim = lines[0].trim();
        String[] ent = lines[1].trim().split(" ");
        if (ent.length < 7) {
            return "";
        }
        int entityId = Integer.parseInt(ent[0]);
        UUID uuid = UUID.fromString(ent[1]);
        String kind = ent[2];
        double x = Double.parseDouble(ent[3]);
        double y = Double.parseDouble(ent[4]);
        double z = Double.parseDouble(ent[5]);
        float yaw = Float.parseFloat(ent[6]);
        String[] meta = lines[2].trim().split(" ");
        if (meta.length < 8) {
            return "";
        }
        int uses = Integer.parseInt(meta[0]);
        int maxUses = Integer.parseInt(meta[1]);
        int xp = Integer.parseInt(meta[2]);
        float priceMultiplier = Float.parseFloat(meta[3]);
        int demand = Integer.parseInt(meta[4]);
        int specialPrice = Integer.parseInt(meta[5]);
        boolean rewardExp = meta[6].equals("1");
        boolean ignoreDiscounts = meta[7].equals("1");
        ItemStack result = StackImpl.parse(lines[5]);
        org.bukkit.inventory.MerchantRecipe recipe = new org.bukkit.inventory.MerchantRecipe(
                result, uses, maxUses, rewardExp, xp, priceMultiplier, demand, specialPrice, ignoreDiscounts);
        recipe.addIngredient(StackImpl.parse(lines[3]));
        if (!"-".equals(lines[4].trim())) {
            recipe.addIngredient(StackImpl.parse(lines[4]));
        }
        WorldImpl world = server.world(dim);
        boolean wandering = kind.equals("minecraft:wandering_trader") || kind.equals("wandering_trader");
        Location location = new Location(world.api, x, y, z, yaw, 0.0f);
        var villager = (org.bukkit.entity.AbstractVillager) Stub.of(
                org.bukkit.entity.Villager.class,
                new VillagerView(uuid, entityId, location, world.api, wandering));
        var event = new org.bukkit.event.entity.VillagerReplenishTradeEvent(villager, recipe);
        plugins.callEvent(event);
        return event.isCancelled() ? "c" : "";
    }

    /** Минимальный Bukkit-житель для {@link VillagerReplenishTradeEvent}. */
    record VillagerView(UUID uuid, int entityId, Location location, World world, boolean wandering) {
        public UUID getUniqueId() { return uuid; }
        public int getEntityId() { return entityId; }
        public Location getLocation() { return location.clone(); }
        public World getWorld() { return world; }
        public org.bukkit.entity.EntityType getType() {
            return wandering ? org.bukkit.entity.EntityType.WANDERING_TRADER
                    : org.bukkit.entity.EntityType.VILLAGER;
        }
        public String getName() {
            return wandering ? "Wandering Trader" : "Villager";
        }
        public String getCustomName() { return null; }
        public boolean isValid() { return true; }
        public boolean isDead() { return false; }
    }

    /**
     * `PhantomPreSpawnEvent` из `PhantomSpawner`: аргумент
     * `&lt;измерение&gt; &lt;x&gt; &lt;y&gt; &lt;z&gt; &lt;uuid игрока&gt;`.
     * Ответ `c` — пропустить этого фантома, `a` — отменить и прервать
     * оставшуюся группу, пусто — спавнить.
     */
    static String phantomPreSpawn(PluginManager plugins, ChunkwakeServer server, String arg) {
        String[] f = arg.trim().split(" ");
        if (f.length < 5) {
            return "";
        }
        WorldImpl world = server.world(f[0]);
        if (world == null) {
            return "";
        }
        UUID uuid = UUID.fromString(f[4]);
        PlayerImpl p = server.playerById(uuid);
        Entity spawning = p != null ? p.api : new PlayerImpl(server, uuid, "").api;
        Location location = new Location(world.api,
                Integer.parseInt(f[1]), Integer.parseInt(f[2]), Integer.parseInt(f[3]));
        var event = new com.destroystokyo.paper.event.entity.PhantomPreSpawnEvent(
                location, spawning, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.NATURAL);
        plugins.callEvent(event);
        if (!event.isCancelled()) {
            return "";
        }
        return event.shouldAbortSpawn() ? "a" : "c";
    }

    static String fire(PluginManager plugins, PlayerImpl p, int kind, String arg) {
        return switch (kind) {
            case Bridge.EVENT_DEATH -> death(plugins, p, arg);
            case Bridge.EVENT_DROP -> {
                PlayerDropItemEvent e = new PlayerDropItemEvent(p.api, item(p, StackImpl.parse(arg)));
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : "";
            }
            case Bridge.EVENT_PICKUP -> {
                String[] f = arg.split(" ");
                var item = lying(p, f[0], f[1]);
                int rest = Integer.parseInt(f[2]);
                // `ItemEntity.playerTouch`: сначала устаревшее событие, его отмена переходит дальше.
                @SuppressWarnings("deprecation")
                var old = new org.bukkit.event.player.PlayerPickupItemEvent(p.api, item, rest);
                plugins.callEvent(old);
                EntityPickupItemEvent e = new EntityPickupItemEvent(p.api, item, rest);
                e.setCancelled(old.isCancelled());
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : "";
            }
            case Bridge.EVENT_GAME_MODE -> {
                String[] f = arg.split(" ");
                @SuppressWarnings("deprecation")
                org.bukkit.GameMode mode = org.bukkit.GameMode.getByValue(Integer.parseInt(f[0]));
                PlayerGameModeChangeEvent e = new PlayerGameModeChangeEvent(p.api, mode,
                        PlayerGameModeChangeEvent.Cause.valueOf(f[1]), null);
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : "";
            }
            case Bridge.EVENT_CHAT -> chat(plugins, p, arg);
            case Bridge.EVENT_COMMAND_PRE -> {
                PlayerCommandPreprocessEvent e = new PlayerCommandPreprocessEvent(p.api, "/" + arg);
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : e.getMessage().equals("/" + arg) ? "" : "m " + e.getMessage();
            }
            case Bridge.EVENT_PLACE -> place(plugins, p, arg);
            case Bridge.EVENT_MOVE -> move(plugins, p, arg);
            case Bridge.EVENT_INTERACT -> interact(plugins, p, arg);
            case Bridge.EVENT_BUCKET -> bucket(plugins, p, arg);
            case Bridge.EVENT_PICKUP_ARROW -> {
                String[] f = arg.split(" ");
                Location at = new Location(p.getWorld(), Double.parseDouble(f[0]), Double.parseDouble(f[1]), Double.parseDouble(f[2]));
                var e = new org.bukkit.event.player.PlayerPickupArrowEvent(p.api, item(p, StackImpl.of("minecraft:arrow", 1)),
                        Stub.of(org.bukkit.entity.Arrow.class, new ArrowImpl(at)));
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : "";
            }
            case Bridge.EVENT_INVENTORY_CLICK -> inventoryClick(plugins, p, arg);
            case Bridge.EVENT_INVENTORY_OPEN -> p.inventoryOpened(arg);
            case Bridge.EVENT_INVENTORY_CLOSE -> p.inventoryClosed(arg);
            case Bridge.EVENT_POTION -> potion(plugins, p, arg);
            case Bridge.EVENT_PREPARE_ENCHANT -> prepareEnchant(plugins, p, arg);
            case Bridge.EVENT_PREPARE_GRINDSTONE -> prepareGrindstone(plugins, p, arg);
            case Bridge.EVENT_PLUGIN_MESSAGE -> {
                int space = arg.indexOf(' ');
                p.pluginMessage(arg.substring(0, space), java.util.HexFormat.of().parseHex(arg.substring(space + 1)));
                yield "";
            }
            case Bridge.EVENT_ENCHANT -> enchant(plugins, p, arg);
            case Bridge.EVENT_PICKUP_XP -> {
                String[] f = arg.split(" ");
                var e = new com.destroystokyo.paper.event.player.PlayerPickupExperienceEvent(p.api,
                        orb(p, Integer.parseInt(f[0]), Double.parseDouble(f[1]), Double.parseDouble(f[2]),
                                Double.parseDouble(f[3])));
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : "";
            }
            case Bridge.EVENT_MEND -> {
                String[] f = arg.split(" ", 4);
                int repair = Integer.parseInt(f[1]);
                Location at = p.api.getLocation();
                var e = new org.bukkit.event.player.PlayerItemMendEvent(p.api, StackImpl.parse(f[3]),
                        EquipmentSlot.valueOf(f[0]), orb(p, Integer.parseInt(f[2]), at.getX(), at.getY(), at.getZ()),
                        repair);
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : e.getRepairAmount() == repair ? "" : Integer.toString(e.getRepairAmount());
            }
            case Bridge.EVENT_EXP_CHANGE -> {
                int amount = Integer.parseInt(arg.trim());
                var e = new org.bukkit.event.player.PlayerExpChangeEvent(p.api, amount);
                plugins.callEvent(e);
                yield e.getAmount() == amount ? "" : Integer.toString(e.getAmount());
            }
            case Bridge.EVENT_KICK -> p.kickEvent(arg);
            case Bridge.EVENT_RESPAWN -> respawn(plugins, p, arg);
            case Bridge.EVENT_SIGN_UNCHECKED -> signUnchecked(plugins, p, arg);
            case Bridge.EVENT_SIGN_CHANGE -> signChange(plugins, p, arg);
            case Bridge.EVENT_OPEN_SIGN -> openSign(p, arg);
            case Bridge.EVENT_EDIT_BOOK -> editBook(plugins, p.api, arg);
            case Bridge.EVENT_RESOURCE_PACK -> {
                String[] f = arg.trim().split(" ");
                if (f.length < 2) {
                    yield "";
                }
                UUID pack;
                org.bukkit.event.player.PlayerResourcePackStatusEvent.Status status;
                try {
                    pack = UUID.fromString(f[0]);
                    status = org.bukkit.event.player.PlayerResourcePackStatusEvent.Status
                            .values()[Integer.parseInt(f[1])];
                } catch (RuntimeException bad) {
                    yield "";
                }
                p.resourcePackStatus(pack, status);
                plugins.callEvent(new org.bukkit.event.player.PlayerResourcePackStatusEvent(
                        p.api, pack, status));
                yield "";
            }
            case Bridge.EVENT_CHANGED_WORLD -> {
                plugins.callEvent(new org.bukkit.event.player.PlayerChangedWorldEvent(p.api, world(arg.trim())));
                yield "";
            }
            case Bridge.EVENT_TELEPORT -> teleport(plugins, p, arg);
            case Bridge.EVENT_VEHICLE_ENTER -> vehicle(plugins, p, arg, true);
            case Bridge.EVENT_VEHICLE_EXIT -> vehicle(plugins, p, arg, false);
            case Bridge.EVENT_HANGING_PLACE -> hanging(plugins, p, arg, true);
            case Bridge.EVENT_HANGING_BREAK -> hanging(plugins, p, arg, false);
            case Bridge.EVENT_BED_ENTER -> {
                // x y z РЕЗУЛЬТАТ
                String[] f = arg.trim().split(" ");
                var bed = p.api.getWorld().getBlockAt(Integer.parseInt(f[0]), Integer.parseInt(f[1]),
                        Integer.parseInt(f[2]));
                var result = org.bukkit.event.player.PlayerBedEnterEvent.BedEnterResult.valueOf(f[3]);
                var action = new BedAction(
                        result == org.bukkit.event.player.PlayerBedEnterEvent.BedEnterResult.NOT_POSSIBLE_NOW
                                ? io.papermc.paper.block.bed.BedRuleResult.TOO_MUCH_LIGHT
                                : io.papermc.paper.block.bed.BedRuleResult.ALLOWED,
                        io.papermc.paper.block.bed.BedRuleResult.ALLOWED,
                        switch (result) {
                            case TOO_FAR_AWAY -> io.papermc.paper.block.bed.BedEnterProblem.TOO_FAR_AWAY;
                            case OBSTRUCTED -> io.papermc.paper.block.bed.BedEnterProblem.OBSTRUCTED;
                            case NOT_SAFE -> io.papermc.paper.block.bed.BedEnterProblem.NOT_SAFE;
                            case OTHER_PROBLEM -> io.papermc.paper.block.bed.BedEnterProblem.OTHER;
                            default -> null;
                        });
                var e = new org.bukkit.event.player.PlayerBedEnterEvent(p.api, bed, result, action);
                plugins.callEvent(e);
                if (e.isCancelled()) {
                    yield "c";
                }
                yield switch (e.useBed()) {
                    case ALLOW -> "a";
                    case DENY -> "d";
                    default -> "";
                };
            }
            case Bridge.EVENT_FOOD_LEVEL -> {
                // уровень [предмет]
                String[] f = arg.trim().split(" ", 2);
                int level = Integer.parseInt(f[0]);
                org.bukkit.Material type = f.length > 1 ? org.bukkit.Material.matchMaterial(f[1]) : null;
                var e = new org.bukkit.event.entity.FoodLevelChangeEvent(p.api, level,
                        type == null ? null : new ItemStack(type));
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : e.getFoodLevel() != level ? Integer.toString(e.getFoodLevel()) : "";
            }
            case Bridge.EVENT_CONSUME -> {
                // рука, строка стопки
                String[] f = arg.split("\n", 2);
                if (f.length < 2 || f[1].equals("-")) {
                    yield "";
                }
                var e = new org.bukkit.event.player.PlayerItemConsumeEvent(p.api, StackImpl.parse(f[1]),
                        org.bukkit.inventory.EquipmentSlot.valueOf(f[0].trim()));
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : "";
            }
            case Bridge.EVENT_SWAP_HANDS -> {
                // строка основной руки, строка второй (`-` — пусто)
                String[] f = arg.split("\n", -1);
                ItemStack main = f.length > 0 && !f[0].equals("-") ? StackImpl.parse(f[0]) : new ItemStack(org.bukkit.Material.AIR);
                ItemStack off = f.length > 1 && !f[1].equals("-") ? StackImpl.parse(f[1]) : new ItemStack(org.bukkit.Material.AIR);
                String before = StackImpl.line(main) + "\n" + StackImpl.line(off);
                var e = new org.bukkit.event.player.PlayerSwapHandItemsEvent(p.api, main, off);
                plugins.callEvent(e);
                if (e.isCancelled()) {
                    yield "c";
                }
                String a = StackImpl.line(e.getMainHandItem()), b = StackImpl.line(e.getOffHandItem());
                String now = a + "\n" + b;
                yield now.equals(before) ? "" : "i\n" + (a == null ? "-" : a) + "\n" + (b == null ? "-" : b);
            }
            case Bridge.EVENT_ITEM_HELD -> {
                String[] f = arg.trim().split(" ");
                var e = new org.bukkit.event.player.PlayerItemHeldEvent(p.api,
                        Integer.parseInt(f[0]), Integer.parseInt(f[1]));
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : "";
            }
            case Bridge.EVENT_TOGGLE_SNEAK -> {
                var e = new org.bukkit.event.player.PlayerToggleSneakEvent(p.api, arg.trim().equals("1"));
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : "";
            }
            case Bridge.EVENT_TOGGLE_SPRINT -> {
                var e = new org.bukkit.event.player.PlayerToggleSprintEvent(p.api, arg.trim().equals("1"));
                plugins.callEvent(e);
                yield e.isCancelled() ? "c" : "";
            }
            default -> "";
        };
    }

    /** {@code x y z yaw pitch} в мире сервера. */
    private static Location location(World world, String[] f, int at) {
        return new Location(world, Double.parseDouble(f[at]), Double.parseDouble(f[at + 1]),
                Double.parseDouble(f[at + 2]), Float.parseFloat(f[at + 3]), Float.parseFloat(f[at + 4]));
    }

    private static String coords(Location l) {
        return l.getX() + " " + l.getY() + " " + l.getZ() + " " + l.getYaw() + " " + l.getPitch();
    }

    /** Координаты и мир цели: {@code x y z yaw pitch <ключ>}. */
    private static String target(Location l, World fallback) {
        WorldImpl w = WorldImpl.of(l.getWorld() != null ? l.getWorld() : fallback);
        return coords(l) + (w != null ? " " + w.dim : "");
    }

    /**
     * {@code PlayerPortalEvent} (своя очередь обработчиков, как у Paper): до поиска портала
     * с примерной точкой выхода → {@code c}, пусто или
     * {@code p x y z yaw pitch мир поиск 1|0} (радиус поиска, можно ли строить портал).
     */
    private static String portal(PluginManager plugins, PlayerImpl p, String[] f, Location from, Location to) {
        int search = f.length > 13 ? Integer.parseInt(f[13]) : 128;
        if (f[0].equals("END_GATEWAY") && from.getWorld().equals(to.getWorld())) {
            return endGateway(plugins, p, f, from, to);
        }
        var e = new org.bukkit.event.player.PlayerPortalEvent(p.api, from, to.clone(),
                org.bukkit.event.player.PlayerTeleportEvent.TeleportCause.valueOf(f[0]), search, true, 16);
        plugins.callEvent(e);
        if (e.isCancelled()) {
            return "c";
        }
        if (e.getTo().equals(to) && e.getSearchRadius() == search && e.getCanCreatePortal()) {
            return "";
        }
        WorldImpl w = WorldImpl.of(e.getTo().getWorld() != null ? e.getTo().getWorld() : to.getWorld());
        return "p " + coords(e.getTo()) + " " + (w != null ? w.dim : f[12]) + " " + e.getSearchRadius()
                + " " + (e.getCanCreatePortal() ? 1 : 0);
    }

    /**
     * {@code ServerPlayer}: переход через шлюз Края — {@code PlayerTeleportEndGatewayEvent}
     * (подкласс {@code PlayerTeleportEvent}); ответ как у портала.
     */
    private static String endGateway(PluginManager plugins, PlayerImpl p, String[] f, Location from, Location to) {
        var gateway = endGatewayAt(from);
        var e = gateway == null
                ? new org.bukkit.event.player.PlayerTeleportEvent(p.api, from, to.clone(),
                        org.bukkit.event.player.PlayerTeleportEvent.TeleportCause.END_GATEWAY)
                : new com.destroystokyo.paper.event.player.PlayerTeleportEndGatewayEvent(p.api, from, to.clone(),
                        gateway);
        plugins.callEvent(e);
        if (e.isCancelled()) {
            return "c";
        }
        if (e.getTo().equals(to)) {
            return "";
        }
        WorldImpl w = WorldImpl.of(e.getTo().getWorld() != null ? e.getTo().getWorld() : to.getWorld());
        String search = f.length > 13 ? f[13] : "0";
        return "p " + coords(e.getTo()) + " " + (w != null ? w.dim : f[12]) + " " + search + " 1";
    }

    /** Шлюз, в котором стоит игрок: клетка ног или над ней. */
    private static org.bukkit.block.EndGateway endGatewayAt(Location feet) {
        for (int up = 0; up <= 1; up++) {
            var block = feet.getWorld().getBlockAt(feet.getBlockX(), feet.getBlockY() + up, feet.getBlockZ());
            if (block.getType() == org.bukkit.Material.END_GATEWAY
                    && block.getState() instanceof org.bukkit.block.EndGateway gateway) {
                return gateway;
            }
        }
        return null;
    }

    private static World world(String key) {
        return Bridge.server.world(key).api;
    }

    /**
     * {@code PlayerRespawnEvent}: {@code x y z yaw pitch кровать якорь ПРИЧИНА} →
     * пусто или новая точка. Как у {@code PlayerList.respawn}: отменить нельзя,
     * только сменить место.
     */
    private static String respawn(PluginManager plugins, PlayerImpl p, String arg) {
        String[] f = arg.trim().split(" ");
        Location at = location(f.length > 8 ? world(f[8]) : p.api.getWorld(), f, 0);
        var e = new org.bukkit.event.player.PlayerRespawnEvent(p.api, at.clone(), f[5].equals("1"),
                f[6].equals("1"), false,
                org.bukkit.event.player.PlayerRespawnEvent.RespawnReason.valueOf(f[7]));
        plugins.callEvent(e);
        Location to = e.getRespawnLocation();
        return to.equals(at) ? "" : target(to, at.getWorld());
    }

    /**
     * {@code PlayerTeleportEvent} сервера (команды, жемчуг):
     * {@code ПРИЧИНА откуда куда} → {@code c}, пусто или {@code t куда}.
     */
    private static String teleport(PluginManager plugins, PlayerImpl p, String arg) {
        String[] f = arg.trim().split(" ");
        Location from = location(f.length > 11 ? world(f[11]) : p.api.getWorld(), f, 1);
        Location to = location(f.length > 12 ? world(f[12]) : p.api.getWorld(), f, 6);
        if (f[0].equals("NETHER_PORTAL") || f[0].equals("END_PORTAL") || f[0].equals("END_GATEWAY")) {
            return portal(plugins, p, f, from, to);
        }
        var e = new org.bukkit.event.player.PlayerTeleportEvent(p.api, from, to.clone(),
                org.bukkit.event.player.PlayerTeleportEvent.TeleportCause.valueOf(f[0]));
        plugins.callEvent(e);
        if (e.isCancelled()) {
            return "c";
        }
        return e.getTo().equals(to) ? "" : "t " + target(e.getTo(), to.getWorld());
    }

    /**
     * Чат как у Paper: сначала legacy {@code AsyncPlayerChatEvent} (сообщение и формат),
     * затем {@code AsyncChatEvent} с рендером → JSON итогового сообщения или {@code c}.
     */
    private static String chat(PluginManager plugins, PlayerImpl p, String text) {
        if (p.conversations.active()) {
            // `handleChat`: ответ разговору — на главном потоке, в общий чат не идёт.
            Bridge.server.scheduler().post(() -> p.conversations.accept(text));
            return "c";
        }
        Component name = p.api.displayName();
        Set<Player> players = new HashSet<>(Bukkit.getOnlinePlayers());
        AsyncPlayerChatEvent legacy = new AsyncPlayerChatEvent(false, p.api, text, players);
        plugins.callEvent(legacy);
        // `ChatProcessor`: синхронное событие получает итог асинхронного и правит его.
        if (org.bukkit.event.player.PlayerChatEvent.getHandlerList().getRegisteredListeners().length > 0) {
            @SuppressWarnings("deprecation")
            var old = new org.bukkit.event.player.PlayerChatEvent(p.api, legacy.getMessage(), legacy.getFormat(),
                    legacy.getRecipients());
            old.setCancelled(legacy.isCancelled());
            plugins.callEvent(old);
            legacy.setMessage(old.getMessage());
            legacy.setFormat(old.getFormat());
            legacy.setCancelled(old.isCancelled());
        }
        // `AsyncChatDecorateEvent`: правка слушателей старого события важнее украшения.
        Component decorated = ConnectionEvents.decorate(p.api, false, Component.text(text));
        Component message = legacy.getMessage().equals(text)
                ? decorated : LegacyComponentSerializer.legacySection().deserialize(legacy.getMessage());
        ChatRenderer renderer = ChatRenderer.defaultRenderer();
        if (!legacy.getFormat().equals("<%1$s> %2$s")) {
            String formatted = String.format(legacy.getFormat(), p.api.getDisplayName(), legacy.getMessage());
            Component fixed = LegacyComponentSerializer.legacySection().deserialize(formatted);
            renderer = ChatRenderer.viewerUnaware((source, display, msg) -> fixed);
        }
        Set<Audience> viewers = new HashSet<>(legacy.getRecipients());
        viewers.add(Bukkit.getConsoleSender());
        AsyncChatEvent e = new AsyncChatEvent(false, p.api, viewers, renderer, message, decorated,
                SignedMessage.system(text, decorated));
        e.setCancelled(legacy.isCancelled());
        plugins.callEvent(e);
        if (e.isCancelled()) {
            return "c";
        }
        Set<Audience> everyone = new HashSet<>(Bukkit.getOnlinePlayers());
        everyone.add(Bukkit.getConsoleSender());
        if (e.renderer() instanceof ChatRenderer.ViewerUnaware && everyone.equals(e.viewers())) {
            return gson(e.renderer().render(p.api, name, e.message(), Audience.empty()));
        }
        // Круг зрителей или вид сообщения у каждого свой (местный чат, упоминания).
        StringBuilder each = new StringBuilder("each");
        for (Audience viewer : e.viewers()) {
            Component shown = e.renderer().render(p.api, name, e.message(), viewer);
            if (viewer instanceof Player to) {
                each.append('\n').append(to.getUniqueId()).append(' ').append(gson(shown));
            } else if (viewer instanceof org.bukkit.command.ConsoleCommandSender) {
                each.append("\n- ").append(gson(shown));
            } else {
                viewer.sendMessage(shown);
            }
        }
        return each.toString();
    }

    /** JSON в одну строку: переводы строк внутри текста Gson экранирует. */
    private static String gson(Component c) { return GsonComponentSerializer.gson().serialize(c); }

    /** Сфера опыта для событий: величина и место. */
    static org.bukkit.entity.ExperienceOrb orb(PlayerImpl p, int value, double x, double y, double z) {
        return Stub.of(org.bukkit.entity.ExperienceOrb.class, new OrbImpl(value, new Location(p.getWorld(), x, y, z)));
    }

    record OrbImpl(int value, Location location) {
        public int getExperience() { return value; }
        public int getCount() { return 1; }
        public Location getLocation() { return location.clone(); }
        public World getWorld() { return location.getWorld(); }
        public org.bukkit.entity.EntityType getType() { return org.bukkit.entity.EntityType.EXPERIENCE_ORB; }
        public org.bukkit.entity.ExperienceOrb.SpawnReason getSpawnReason() {
            return org.bukkit.entity.ExperienceOrb.SpawnReason.UNKNOWN;
        }
    }

    private static org.bukkit.enchantments.Enchantment enchantment(String key) {
        NamespacedKey k = NamespacedKey.fromString(key);
        return k == null ? null : org.bukkit.Registry.ENCHANTMENT.get(k);
    }

    /**
     * {@code PrepareItemEnchantEvent}: {@code x y z полки}, строка предмета, три
     * {@code цена чары уровень} ({@code -} — нет) → {@code c}, пусто или три новые строки.
     */
    private static String prepareEnchant(PluginManager plugins, PlayerImpl p, String arg) {
        String[] lines = arg.split("\n", -1);
        String[] f = lines[0].split(" ");
        Block table = new BlockImpl(p.getWorld(), Integer.parseInt(f[0]), Integer.parseInt(f[1]),
                Integer.parseInt(f[2]), "minecraft:enchanting_table").api;
        org.bukkit.enchantments.EnchantmentOffer[] offers = new org.bukkit.enchantments.EnchantmentOffer[3];
        for (int i = 0; i < 3; i++) {
            String[] o = lines[2 + i].split(" ");
            org.bukkit.enchantments.Enchantment ench = enchantment(o[1]);
            int cost = Integer.parseInt(o[0]);
            offers[i] = cost > 0 && ench != null
                    ? new org.bukkit.enchantments.EnchantmentOffer(ench, Integer.parseInt(o[2]), cost) : null;
        }
        String before = offersLine(offers);
        org.bukkit.event.enchantment.PrepareItemEnchantEvent e = new org.bukkit.event.enchantment.PrepareItemEnchantEvent(
                p.api, null, table, StackImpl.parse(lines[1]), offers, Integer.parseInt(f[3]));
        plugins.callEvent(e);
        if (e.isCancelled()) {
            return "c";
        }
        String after = offersLine(e.getOffers());
        return after.equals(before) ? "" : after;
    }

    /**
     * {@code PrepareGrindstoneEvent}: {@code x y z}, два входа и результат
     * ({@code -} — пусто) → пусто, {@code e} или {@code i стопка}.
     */
    private static String prepareGrindstone(PluginManager plugins, PlayerImpl p, String arg) {
        String[] lines = arg.split("\n", -1);
        if (lines.length < 4) {
            return "";
        }
        String[] xyz = lines[0].split(" ");
        int x = Integer.parseInt(xyz[0]);
        int y = Integer.parseInt(xyz[1]);
        int z = Integer.parseInt(xyz[2]);
        ItemStack top = grindStack(lines[1]);
        ItemStack extra = grindStack(lines[2]);
        ItemStack result = grindStack(lines[3]);
        var inv = Stub.of(org.bukkit.inventory.GrindstoneInventory.class, new GrindTop(
                p, new Location(p.getWorld(), x, y, z), new ItemStack[] {top, extra, result}));
        var view = new ViewImpl(p, inv, org.bukkit.event.inventory.InventoryType.GRINDSTONE,
                Component.translatable("container.grindstone"));
        var e = new org.bukkit.event.inventory.PrepareGrindstoneEvent(view.api, result);
        plugins.callEvent(e);
        String now = StackImpl.line(prepared(plugins, view.api, e.getResult()));
        String before = StackImpl.line(result);
        if (now == null) {
            return before == null ? "" : "e";
        }
        return now.equals(before) ? "" : "i " + now;
    }

    /** {@code CraftEventFactory.callPrepareResultEvent}: общее событие станций после своего. */
    static ItemStack prepared(PluginManager plugins, org.bukkit.inventory.InventoryView view, ItemStack result) {
        if (com.destroystokyo.paper.event.inventory.PrepareResultEvent.getHandlerList()
                .getRegisteredListeners().length == 0) {
            return result;
        }
        var e = new com.destroystokyo.paper.event.inventory.PrepareResultEvent(view, result);
        plugins.callEvent(e);
        return e.getResult();
    }

    private static ItemStack grindStack(String line) {
        return "-".equals(line) ? null : StackImpl.parse(line);
    }

    /** Три слота точила: плагин читает входы через {@code getItem}. */
    record GrindTop(PlayerImpl player, Location location, ItemStack[] slots) {
        public int getSize() { return 3; }
        public org.bukkit.event.inventory.InventoryType getType() {
            return org.bukkit.event.inventory.InventoryType.GRINDSTONE;
        }
        public Location getLocation() { return location.clone(); }
        public ItemStack getItem(int i) { return i >= 0 && i < slots.length ? slots[i] : null; }
        public ItemStack getResult() { return getItem(2); }
        public java.util.List<org.bukkit.entity.HumanEntity> getViewers() { return java.util.List.of(player.api); }
        public boolean isEmpty() {
            for (ItemStack s : slots) {
                if (s != null && !s.getType().isAir()) {
                    return false;
                }
            }
            return true;
        }
        public org.bukkit.inventory.InventoryHolder getHolder() { return null; }
    }

    private static String offersLine(org.bukkit.enchantments.EnchantmentOffer[] offers) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < 3; i++) {
            org.bukkit.enchantments.EnchantmentOffer o = i < offers.length ? offers[i] : null;
            if (i > 0) out.append('\n');
            out.append(o == null ? "0 - -1" : o.getCost() + " " + o.getEnchantment().getKey() + " " + o.getEnchantmentLevel());
        }
        return out.toString();
    }

    /**
     * {@code EnchantItemEvent}: {@code x y z цена кнопка подсказка уровень}, строка предмета,
     * {@code чары уровень}… → {@code c}, пусто или {@code цена} и новые чары.
     */
    private static String enchant(PluginManager plugins, PlayerImpl p, String arg) {
        String[] lines = arg.split("\n", -1);
        String[] f = lines[0].split(" ");
        Block table = new BlockImpl(p.getWorld(), Integer.parseInt(f[0]), Integer.parseInt(f[1]),
                Integer.parseInt(f[2]), "minecraft:enchanting_table").api;
        java.util.Map<org.bukkit.enchantments.Enchantment, Integer> map = new java.util.LinkedHashMap<>();
        for (int i = 2; i < lines.length; i++) {
            String[] o = lines[i].split(" ");
            org.bukkit.enchantments.Enchantment ench = o.length == 2 ? enchantment(o[0]) : null;
            if (ench != null) map.put(ench, Integer.parseInt(o[1]));
        }
        java.util.Map<org.bukkit.enchantments.Enchantment, Integer> before = new java.util.LinkedHashMap<>(map);
        int cost = Integer.parseInt(f[3]);
        org.bukkit.event.enchantment.EnchantItemEvent e = new org.bukkit.event.enchantment.EnchantItemEvent(
                p.api, null, table, StackImpl.parse(lines[1]), cost, map, enchantment(f[5]),
                Integer.parseInt(f[6]), Integer.parseInt(f[4]));
        plugins.callEvent(e);
        // Как в CraftBukkit: пустой набор чар — тоже отмена.
        if (e.isCancelled() || e.getEnchantsToAdd().isEmpty()) {
            return "c";
        }
        if (e.getExpLevelCost() == cost && e.getEnchantsToAdd().equals(before)) {
            return "";
        }
        StringBuilder out = new StringBuilder().append(e.getExpLevelCost());
        e.getEnchantsToAdd().forEach((k, v) -> out.append('\n').append(k.getKey()).append(' ').append(v));
        return out.toString();
    }

    /** {@code x y z block ax ay az hand прежнее} (блок уже в мире) → {@code c} или пусто. */
    private static String place(PluginManager plugins, PlayerImpl p, String arg) {
        String[] f = arg.split(" ");
        World w = p.getWorld();
        int x = Integer.parseInt(f[0]), y = Integer.parseInt(f[1]), z = Integer.parseInt(f[2]);
        Block placed = new BlockImpl(w, x, y, z, null).api;
        Block against = new BlockImpl(w, Integer.parseInt(f[4]), Integer.parseInt(f[5]), Integer.parseInt(f[6]), null).api;
        EquipmentSlot hand = EquipmentSlot.valueOf(f[7]);
        BlockState replaced = BlockSnapshots.of(new BlockImpl(w, x, y, z, null).api,
                Bridge.server.createBlockData(f[8]));
        BlockPlaceEvent e = new BlockPlaceEvent(placed, replaced, against, p.api.getInventory().getItem(hand),
                p.api, true, hand);
        plugins.callEvent(e);
        return e.isCancelled() || !e.canBuild() ? "c" : "";
    }

    /** {@code x y z FRONT|BACK} и строки ниже: JSON-строки или компоненты. */
    private static java.util.List<net.kyori.adventure.text.Component> signLines(String[] parts, boolean raw) {
        java.util.List<net.kyori.adventure.text.Component> out = new java.util.ArrayList<>(4);
        for (int i = 1; i < parts.length && out.size() < 4; i++) {
            out.add(raw
                    ? net.kyori.adventure.text.Component.text(com.google.gson.JsonParser.parseString(parts[i]).getAsString())
                    : SignImpl.parse(parts[i]));
        }
        while (out.size() < 4) out.add(net.kyori.adventure.text.Component.empty());
        return out;
    }

    /** {@code UncheckedSignChangeEvent}: до проверок права правки → {@code c} или пусто. */
    static String signUnchecked(PluginManager plugins, PlayerImpl p, String arg) {
        String[] parts = arg.split("\n");
        String[] f = parts[0].split(" ");
        var e = new io.papermc.paper.event.packet.UncheckedSignChangeEvent(p.api,
                io.papermc.paper.math.Position.block(Integer.parseInt(f[0]), Integer.parseInt(f[1]), Integer.parseInt(f[2])),
                org.bukkit.block.sign.Side.valueOf(f[3]), signLines(parts, true));
        plugins.callEvent(e);
        return e.isCancelled() ? "c" : "";
    }

    /**
     * {@code SignChangeEvent} из {@code SignBlockEntity.updateMessages}: отмена —
     * {@code c}; изменённые строки — все четыре компонентом JSON по строке.
     */
    static String signChange(PluginManager plugins, PlayerImpl p, String arg) {
        return signChange(plugins, p.api, p.getWorld(), arg);
    }

    static String signChange(PluginManager plugins, Player player, World world, String arg) {
        String[] parts = arg.split("\n");
        String[] f = parts[0].split(" ");
        Block block = new BlockImpl(world, Integer.parseInt(f[0]), Integer.parseInt(f[1]), Integer.parseInt(f[2]), null).api;
        java.util.List<net.kyori.adventure.text.Component> lines = signLines(parts, false);
        org.bukkit.event.block.SignChangeEvent e = new org.bukkit.event.block.SignChangeEvent(block, player,
                new java.util.ArrayList<>(lines), org.bukkit.block.sign.Side.valueOf(f[3]));
        plugins.callEvent(e);
        if (e.isCancelled()) {
            return "c";
        }
        if (e.lines().equals(lines)) {
            return "";
        }
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < 4; i++) {
            if (i > 0) out.append('\n');
            out.append(SignImpl.json(i < e.lines().size() ? e.lines().get(i) : null));
        }
        return out.toString();
    }

    /**
     * {@code PlayerEditBookEvent} из {@code CraftEventFactory.handleEditBookEvent}:
     * {@code слот подпись}, затем строками прежняя и новая стопка → {@code c} (отмена) или
     * {@code s|w <стопка>} — подписать ли и итоговая мета ({@code setItemMeta} на книге в руке).
     */
    static String editBook(PluginManager plugins, Player player, String arg) {
        String[] parts = arg.split("\n", 3);
        String[] f = parts[0].trim().split(" ");
        org.bukkit.inventory.ItemStack old = StackImpl.parse(parts[1]);
        org.bukkit.inventory.ItemStack next = StackImpl.parse(parts[2]);
        var e = new org.bukkit.event.player.PlayerEditBookEvent(player, Integer.parseInt(f[0]),
                (org.bukkit.inventory.meta.BookMeta) old.getItemMeta(),
                (org.bukkit.inventory.meta.BookMeta) next.getItemMeta(), "1".equals(f[1]));
        plugins.callEvent(e);
        if (e.isCancelled()) {
            return "c";
        }
        org.bukkit.inventory.ItemStack out = StackImpl.of(
                (e.isSigning() ? org.bukkit.Material.WRITTEN_BOOK : old.getType()).getKey().toString(), old.getAmount());
        out.setItemMeta(e.getNewBookMeta());
        return (e.isSigning() ? "s " : "w ") + StackImpl.line(out);
    }

    /** {@code x y z FRONT|BACK ПРИЧИНА}: {@code PlayerOpenSignEvent}, затем {@code PlayerSignOpenEvent}. */
    private static String openSign(PlayerImpl p, String arg) {
        String[] f = arg.trim().split(" ");
        Block block = new BlockImpl(p.getWorld(), Integer.parseInt(f[0]), Integer.parseInt(f[1]), Integer.parseInt(f[2]), null).api;
        return openSignEvents(p.api, block, org.bukkit.block.sign.Side.valueOf(f[3]),
                io.papermc.paper.event.player.PlayerOpenSignEvent.Cause.valueOf(f[4])) ? "" : "c";
    }

    /** {@code SignBlock.openTextEdit} (Paper): оба события; {@code false} — отменено. */
    static boolean openSignEvents(Player player, Block block, org.bukkit.block.sign.Side side,
            io.papermc.paper.event.player.PlayerOpenSignEvent.Cause cause) {
        org.bukkit.block.Sign sign = SignImpl.of(block);
        if (sign == null) {
            return false;
        }
        if (!new io.papermc.paper.event.player.PlayerOpenSignEvent(player, sign, side, cause).callEvent()) {
            return false;
        }
        if (org.bukkit.event.player.PlayerSignOpenEvent.getHandlerList().getRegisteredListeners().length > 0) {
            var legacy = switch (cause) {
                case PLACE -> org.bukkit.event.player.PlayerSignOpenEvent.Cause.PLACE;
                case PLUGIN -> org.bukkit.event.player.PlayerSignOpenEvent.Cause.PLUGIN;
                case INTERACT -> org.bukkit.event.player.PlayerSignOpenEvent.Cause.INTERACT;
                default -> org.bukkit.event.player.PlayerSignOpenEvent.Cause.UNKNOWN;
            };
            return new org.bukkit.event.player.PlayerSignOpenEvent(player, sign, side, legacy).callEvent();
        }
        return true;
    }

    /** {@code from(x y z yaw pitch) to(…)} → {@code c}, {@code t x y z yaw pitch} или пусто. */
    private static String move(PluginManager plugins, PlayerImpl p, String arg) {
        String[] f = arg.split(" ");
        Location from = location(p, f, 0), to = location(p, f, 5);
        PlayerMoveEvent e = new PlayerMoveEvent(p.api, from, to.clone());
        plugins.callEvent(e);
        if (e.isCancelled()) {
            return "c";
        }
        Location t = e.getTo();
        return t.equals(to) ? "" : "t " + t.getX() + " " + t.getY() + " " + t.getZ() + " " + t.getYaw() + " " + t.getPitch();
    }

    private static Location location(PlayerImpl p, String[] f, int i) {
        return new Location(p.getWorld(), Double.parseDouble(f[i]), Double.parseDouble(f[i + 1]),
                Double.parseDouble(f[i + 2]), Float.parseFloat(f[i + 3]), Float.parseFloat(f[i + 4]));
    }

    /** {@code ACTION x y z FACE hand} ({@code ~} — без блока) → {@code c} или пусто. */
    /** {@code EMPTY|FILL x y z FACE ведро hand} → {@code c} или пусто. */
    private static String bucket(PluginManager plugins, PlayerImpl p, String arg) {
        String[] f = arg.split(" ");
        Block block = p.getWorld().getBlockAt(Integer.parseInt(f[1]), Integer.parseInt(f[2]), Integer.parseInt(f[3]));
        BlockFace face = BlockFace.valueOf(f[4]);
        org.bukkit.Material bucket = org.bukkit.Material.matchMaterial(f[5]);
        EquipmentSlot hand = EquipmentSlot.valueOf(f[6]);
        ItemStack held = p.api.getInventory().getItem(hand);
        org.bukkit.event.Cancellable e = f[0].equals("EMPTY")
                ? new org.bukkit.event.player.PlayerBucketEmptyEvent(p.api, block, block.getRelative(face.getOppositeFace()),
                        face, bucket, held, hand)
                : new org.bukkit.event.player.PlayerBucketFillEvent(p.api, block, block, face, bucket, held, hand);
        plugins.callEvent((org.bukkit.event.Event) e);
        return e.isCancelled() ? "c" : "";
    }

    private static String interact(PluginManager plugins, PlayerImpl p, String arg) {
        String[] f = arg.split(" ");
        Action action = Action.valueOf(f[0]);
        EquipmentSlot hand = EquipmentSlot.valueOf(f[5]);
        ItemStack item = p.api.getInventory().getItem(hand);
        boolean air = f[1].equals("~");
        // Paper не шлёт клик в воздух пустой рукой.
        if (air && (item == null || item.isEmpty())) {
            return "";
        }
        Block block = air ? null
                : new BlockImpl(p.getWorld(), Integer.parseInt(f[1]), Integer.parseInt(f[2]), Integer.parseInt(f[3]), null).api;
        if (action == Action.PHYSICAL) {
            // `callPlayerInteractEvent(player, PHYSICAL, pos, null, null, null)`: без предмета и руки.
            PlayerInteractEvent step = new PlayerInteractEvent(p.api, action, null, block, BlockFace.SELF, null);
            plugins.callEvent(step);
            return step.isCancelled() ? "c" : "";
        }
        PlayerInteractEvent e = new PlayerInteractEvent(p.api, action, item == null || item.isEmpty() ? null : item,
                block, BlockFace.valueOf(f[4]), hand);
        plugins.callEvent(e);
        boolean denied = air ? e.useItemInHand() == org.bukkit.event.Event.Result.DENY : e.isCancelled();
        return denied ? "c" : "";
    }

    /**
     * {@code CAUSE ACTION [ключ усиление тики фон частицы значок [старые…]]} → {@code c} или пусто.
     * Причина COMMAND или EXPIRATION; действие ADDED, CHANGED, REMOVED, CLEARED.
     */
    private static String potion(PluginManager plugins, PlayerImpl p, String arg) {
        String[] f = arg.split(" ");
        var cause = org.bukkit.event.entity.EntityPotionEffectEvent.Cause.valueOf(f[0]);
        var action = org.bukkit.event.entity.EntityPotionEffectEvent.Action.valueOf(f[1]);
        org.bukkit.potion.PotionEffect neu = null;
        org.bukkit.potion.PotionEffect old = null;
        if (f.length >= 8) {
            var type = org.bukkit.Registry.EFFECT.get(NamespacedKey.fromString(f[2]));
            if (type != null) {
                var built = potionEffect(type, f, 3);
                if (action == org.bukkit.event.entity.EntityPotionEffectEvent.Action.REMOVED) {
                    old = built;
                } else {
                    neu = built;
                    if (action == org.bukkit.event.entity.EntityPotionEffectEvent.Action.CHANGED && f.length >= 13) {
                        old = potionEffect(type, f, 8);
                    }
                }
            }
        }
        boolean override = action == org.bukkit.event.entity.EntityPotionEffectEvent.Action.ADDED
                || action == org.bukkit.event.entity.EntityPotionEffectEvent.Action.CHANGED;
        var e = new org.bukkit.event.entity.EntityPotionEffectEvent(p.api, old, neu, null, cause, action, override);
        plugins.callEvent(e);
        return e.isCancelled() ? "c" : "";
    }

    private static org.bukkit.potion.PotionEffect potionEffect(org.bukkit.potion.PotionEffectType type, String[] f, int at) {
        return new org.bukkit.potion.PotionEffect(type, Integer.parseInt(f[at + 1]), Integer.parseInt(f[at]),
                f[at + 2].equals("1"), f[at + 3].equals("1"), f[at + 4].equals("1"));
    }

    /**
     * {@code type\nmessage json\nitem count…} → {@code keepInventory\nmessage json\nitem count…}
     * (как {@code CraftEventFactory.callPlayerDeathEvent}).
     */
    private static String death(PluginManager plugins, PlayerImpl p, String arg) {
        String[] lines = arg.split("\n", -1);
        List<ItemStack> drops = new ArrayList<>();
        for (int i = 2; i < lines.length; i++) {
            ItemStack s = StackImpl.parse(lines[i]);
            if (!s.isEmpty()) drops.add(s);
        }
        Component message = lines.length > 1 && !lines[1].isEmpty()
                ? GsonComponentSerializer.gson().deserialize(lines[1]) : null;
        String[] head = lines[0].split(" ");
        int droppedExp = head.length > 1 ? Integer.parseInt(head[1]) : 0;
        // Виновник смерти — из последнего удара, если это он и убил.
        EntityDamageEvent last = DamageEvents.last(p.api.getUniqueId());
        DamageSource source = last != null
                && last.getDamageSource().getDamageType().getKey().asString().equals(head[0])
                ? last.getDamageSource() : source(head[0]);
        PlayerDeathEvent e = new PlayerDeathEvent(p.api, source, drops, droppedExp, message, true);
        plugins.callEvent(e);
        // keepInventory keepLevel опыт-сферами newLevel newExp newTotalExp
        StringBuilder out = new StringBuilder(e.getKeepInventory() ? "1" : "0")
                .append(e.getKeepLevel() ? " 1 " : " 0 ")
                .append(e.shouldDropExperience() ? e.getDroppedExp() : 0)
                .append(' ').append(e.getNewLevel()).append(' ').append(e.getNewExp())
                .append(' ').append(e.getNewTotalExp()).append('\n');
        if (e.deathMessage() != null) {
            out.append(GsonComponentSerializer.gson().serialize(e.deathMessage()));
        }
        for (ItemStack s : e.getDrops()) {
            String line = StackImpl.line(s);
            if (line != null) out.append('\n').append(line);
        }
        return out.toString();
    }

    /** {@link DamageSource} без сущностей: только тип урона. */
    static DamageSource source(String typeKey) {
        DamageType type = org.bukkit.Registry.DAMAGE_TYPE.get(NamespacedKey.fromString(typeKey));
        return Stub.of(DamageSource.class, new SourceImpl(type, null, null, null));
    }

    static DamageSource.Builder sourceBuilder(DamageType type) {
        return Stub.of(DamageSource.Builder.class, new BuilderImpl(type));
    }

    record SourceImpl(DamageType type, Entity causing, Entity direct, Location location) {
        public DamageType getDamageType() { return type; }
        public Entity getCausingEntity() { return causing; }
        public Entity getDirectEntity() { return direct; }
        public Location getDamageLocation() { return location; }
        public Location getSourceLocation() { return location != null ? location : direct != null ? direct.getLocation() : null; }
        public boolean isIndirect() { return causing != direct; }
        public float getFoodExhaustion() { return type.getExhaustion(); }
        public boolean scalesWithDifficulty() { return false; }
    }

    static final class BuilderImpl {
        private final DamageType type;
        private Entity causing, direct;
        private Location location;
        private DamageSource.Builder self;

        BuilderImpl(DamageType type) {
            this.type = type;
        }

        private DamageSource.Builder self() {
            if (self == null) self = Stub.of(DamageSource.Builder.class, this);
            return self;
        }

        public DamageSource.Builder withCausingEntity(Entity e) { causing = e; return self(); }
        public DamageSource.Builder withDirectEntity(Entity e) { direct = e; return self(); }
        public DamageSource.Builder withDamageLocation(Location l) { location = l; return self(); }
        public DamageSource build() { return Stub.of(DamageSource.class, new SourceImpl(type, causing, direct, location)); }
    }

    /** Сущность-предмет для событий выброса и подбора. */
    /** {@code InventoryClickEvent}: {@code тип окно размер слот кнопка режим\nтекущий\nкурсор}. */
    private static String inventoryClick(PluginManager plugins, PlayerImpl p, String arg) {
        String[] l = arg.split("\n", -1);
        String[] f = l[0].split(" ");
        var type = org.bukkit.event.inventory.InventoryType.valueOf(f[0]);
        int pid = Integer.parseInt(f[1]), size = Integer.parseInt(f[2]);
        int raw = Integer.parseInt(f[3]), button = Integer.parseInt(f[4]), mode = Integer.parseInt(f[5]);
        String[] before = new String[size];
        for (int i = 0; i < size; i++) {
            before[i] = 1 + i < l.length ? l[1 + i] : "-";
        }
        int currentIndex = 1 + size;
        int cursorIndex = currentIndex + 1;
        ItemStack cur = l.length > currentIndex && !l[currentIndex].equals("-")
                ? StackImpl.parse(l[currentIndex]) : null;
        ItemStack cursor = l.length > cursorIndex && !l[cursorIndex].equals("-")
                ? StackImpl.parse(l[cursorIndex]) : null;
        ViewImpl view = pid > 0 ? p.viewFor(pid) : null;
        if (view == null && pid > 0 && p.leaving(pid)) {
            // Плагин уже закрыл или сменил это окно, а клик в пути: ваниль
            // отбрасывает его по номеру окна.
            return "c";
        }
        if (view == null) {
            ViewImpl.BlockTop top = new ViewImpl.BlockTop(
                    p, type, new ItemStack[size], null, "");
            view = new ViewImpl(p, ViewImpl.blockTop(top), type,
                    net.kyori.adventure.text.Component.translatable(
                            "container." + type.name().toLowerCase(java.util.Locale.ROOT)),
                    top);
        }
        ViewImpl.BlockTop top = view.blockTop;
        if (top != null && top.size() == size) {
            // Плагин видит актуальное содержимое окна, а не снимок открытия.
            for (int i = 0; i < size; i++) {
                top.setLine(i, before[i]);
            }
        }
        if (mode == 5) {
            return inventoryDrag(plugins, view, l, cursorIndex, button, cursor);
        }
        view.clicked(raw, cur, cursor);
        boolean outside = raw == -999;
        org.bukkit.event.inventory.ClickType click;
        org.bukkit.event.inventory.InventoryAction action;
        int key = -1;
        switch (mode) {
            case 0 -> {
                click = outside
                        ? (button == 0 ? org.bukkit.event.inventory.ClickType.WINDOW_BORDER_LEFT : org.bukkit.event.inventory.ClickType.WINDOW_BORDER_RIGHT)
                        : (button == 0 ? org.bukkit.event.inventory.ClickType.LEFT : org.bukkit.event.inventory.ClickType.RIGHT);
                if (outside) {
                    action = cursor == null ? org.bukkit.event.inventory.InventoryAction.NOTHING
                            : button == 0 ? org.bukkit.event.inventory.InventoryAction.DROP_ALL_CURSOR
                            : org.bukkit.event.inventory.InventoryAction.DROP_ONE_CURSOR;
                } else if (cursor == null) {
                    action = cur == null ? org.bukkit.event.inventory.InventoryAction.NOTHING
                            : button == 0 ? org.bukkit.event.inventory.InventoryAction.PICKUP_ALL
                            : org.bukkit.event.inventory.InventoryAction.PICKUP_HALF;
                } else if (cur == null || cur.isSimilar(cursor)) {
                    action = button == 0 ? org.bukkit.event.inventory.InventoryAction.PLACE_ALL
                            : org.bukkit.event.inventory.InventoryAction.PLACE_ONE;
                } else {
                    action = org.bukkit.event.inventory.InventoryAction.SWAP_WITH_CURSOR;
                }
            }
            case 1 -> {
                click = button == 0 ? org.bukkit.event.inventory.ClickType.SHIFT_LEFT : org.bukkit.event.inventory.ClickType.SHIFT_RIGHT;
                action = cur == null ? org.bukkit.event.inventory.InventoryAction.NOTHING
                        : org.bukkit.event.inventory.InventoryAction.MOVE_TO_OTHER_INVENTORY;
            }
            case 2 -> {
                click = button == 40 ? org.bukkit.event.inventory.ClickType.SWAP_OFFHAND : org.bukkit.event.inventory.ClickType.NUMBER_KEY;
                key = button == 40 ? -1 : button;
                action = org.bukkit.event.inventory.InventoryAction.HOTBAR_SWAP;
            }
            case 3 -> {
                click = org.bukkit.event.inventory.ClickType.MIDDLE;
                action = org.bukkit.event.inventory.InventoryAction.CLONE_STACK;
            }
            case 4 -> {
                click = button == 0 ? org.bukkit.event.inventory.ClickType.DROP : org.bukkit.event.inventory.ClickType.CONTROL_DROP;
                action = cur == null ? org.bukkit.event.inventory.InventoryAction.NOTHING
                        : button == 0 ? org.bukkit.event.inventory.InventoryAction.DROP_ONE_SLOT
                        : org.bukkit.event.inventory.InventoryAction.DROP_ALL_SLOT;
            }
            case 6 -> {
                click = org.bukkit.event.inventory.ClickType.DOUBLE_CLICK;
                action = org.bukkit.event.inventory.InventoryAction.COLLECT_TO_CURSOR;
            }
            default -> {
                click = org.bukkit.event.inventory.ClickType.UNKNOWN;
                action = org.bukkit.event.inventory.InventoryAction.UNKNOWN;
            }
        }
        var slotType = view.getSlotType(raw);
        org.bukkit.event.inventory.InventoryClickEvent e;
        if (raw == 0 && cur != null && slotType == org.bukkit.event.inventory.InventoryType.SlotType.RESULT
                && (type == org.bukkit.event.inventory.InventoryType.CRAFTING
                        || type == org.bukkit.event.inventory.InventoryType.WORKBENCH)) {
            // CraftBukkit: клик по результату верстака — `CraftItemEvent` (подкласс клика).
            org.bukkit.inventory.Recipe recipe =
                    view.api.getTopInventory() instanceof org.bukkit.inventory.CraftingInventory grid
                            ? grid.getRecipe() : null;
            if (recipe == null) {
                recipe = new org.bukkit.inventory.ShapelessRecipe(
                        new org.bukkit.NamespacedKey("chunkwake", "crafted"), cur.clone());
            }
            e = key >= 0
                    ? new org.bukkit.event.inventory.CraftItemEvent(recipe, view.api, slotType, raw, click, action, key)
                    : new org.bukkit.event.inventory.CraftItemEvent(recipe, view.api, slotType, raw, click, action);
        } else {
            e = key >= 0
                    ? new org.bukkit.event.inventory.InventoryClickEvent(view.api, slotType, raw, click, action, key)
                    : new org.bukkit.event.inventory.InventoryClickEvent(view.api, slotType, raw, click, action);
        }
        if (raw == 3 && cur != null && type == org.bukkit.event.inventory.InventoryType.SMITHING) {
            // CraftBukkit: клик по результату кузницы — `SmithItemEvent`.
            e = new org.bukkit.event.inventory.SmithItemEvent(view.api, slotType, raw, click, action, key);
        }
        if (raw == 2 && cur != null && !cur.isEmpty()
                && type == org.bukkit.event.inventory.InventoryType.CARTOGRAPHY) {
            // `handleContainerClick`: результат стола картографа — `CartographyItemEvent`.
            e = key >= 0
                    ? new io.papermc.paper.event.player.CartographyItemEvent(view.api, slotType, raw, click, action, key)
                    : new io.papermc.paper.event.player.CartographyItemEvent(view.api, slotType, raw, click, action);
        }
        plugins.callEvent(e);
        view.clickDone();
        StringBuilder out = new StringBuilder(e.isCancelled() ? "c" : "k");
        if (top != null && top.size() == size) {
            // Hotkey-сортировка и другие правки возвращаются в Rust до клика.
            for (int i = 0; i < size; i++) {
                String after = top.line(i);
                if (!after.equals(before[i])) {
                    out.append('\n').append(i).append(' ').append(after);
                }
            }
        }
        return out.toString();
    }

    /**
     * {@code InventoryDragEvent} на отпускании перетаскивания (режим 5): после
     * курсора идут новый курсор и строки {@code сырой_слот стек} — что окажется
     * в слотах. Отмена откатывает перетаскивание целиком, как у CraftBukkit.
     */
    private static String inventoryDrag(PluginManager plugins, ViewImpl view, String[] l,
            int cursorIndex, int button, ItemStack oldCursor) {
        int next = cursorIndex + 1;
        ItemStack newCursor = l.length > next && !l[next].equals("-") ? StackImpl.parse(l[next]) : null;
        java.util.Map<Integer, ItemStack> slots = new java.util.HashMap<>();
        for (int i = next + 1; i < l.length; i++) {
            int sp = l[i].indexOf(' ');
            if (sp > 0) {
                slots.put(Integer.parseInt(l[i].substring(0, sp)), StackImpl.parse(l[i].substring(sp + 1)));
            }
        }
        boolean right = ((button >> 2) & 3) == 1;
        ItemStack old = oldCursor == null ? new ItemStack(org.bukkit.Material.AIR) : oldCursor;
        var e = new org.bukkit.event.inventory.InventoryDragEvent(view.api, newCursor, old, right, slots);
        plugins.callEvent(e);
        return e.isCancelled() ? "c" : "k";
    }

    /** {@code BedEnterAction} Paper: правила кровати и проблема ванили. */
    record BedAction(io.papermc.paper.block.bed.BedRuleResult canSleep,
            io.papermc.paper.block.bed.BedRuleResult canSetSpawn,
            io.papermc.paper.block.bed.BedEnterProblem problem) implements io.papermc.paper.block.bed.BedEnterAction {
        @Override
        public net.kyori.adventure.text.Component errorMessage() {
            return problem != null ? problem.errorMessage()
                    : canSleep.success() ? null
                    : net.kyori.adventure.text.Component.translatable("block.minecraft.bed.no_sleep");
        }
    }

    /** {@code ProjectileHitEvent}: `ТИП x y z\nцель` (`B x y z`, `P uuid`, `M id вид`, `-`). */
    /** {@code VehicleEnterEvent}/{@code VehicleExitEvent}: `ТИП id x y z`. */
    private static String vehicle(PluginManager plugins, PlayerImpl p, String arg, boolean enter) {
        String[] f = arg.trim().split(" ");
        org.bukkit.entity.EntityType type;
        try {
            type = org.bukkit.entity.EntityType.valueOf(f[0]);
        } catch (IllegalArgumentException unknown) {
            return "";
        }
        Location at = new Location(p.api.getWorld(), Double.parseDouble(f[2]), Double.parseDouble(f[3]),
                Double.parseDouble(f[4]));
        Class<? extends org.bukkit.entity.Vehicle> iface = type == org.bukkit.entity.EntityType.MINECART
                ? org.bukkit.entity.minecart.RideableMinecart.class
                : type.name().contains("CHEST") ? org.bukkit.entity.ChestBoat.class : org.bukkit.entity.Boat.class;
        var v = Stub.of(iface, new VehicleImpl(Integer.parseInt(f[1]), type, at, p.api));
        org.bukkit.event.Cancellable e = enter
                ? new org.bukkit.event.vehicle.VehicleEnterEvent(v, p.api)
                : new org.bukkit.event.vehicle.VehicleExitEvent(v, p.api);
        plugins.callEvent((org.bukkit.event.Event) e);
        return e.isCancelled() ? "c" : "";
    }

    /** {@code HangingPlaceEvent} (`ТИП x y z ГРАНЬ`) и {@code HangingBreakByEntityEvent} (`ТИП id x y z`). */
    private static String hanging(PluginManager plugins, PlayerImpl p, String arg, boolean place) {
        String[] f = arg.trim().split(" ");
        org.bukkit.entity.EntityType type;
        try {
            type = org.bukkit.entity.EntityType.valueOf(f[0]);
        } catch (IllegalArgumentException unknown) {
            return "";
        }
        Class<? extends org.bukkit.entity.Hanging> iface = switch (type) {
            case PAINTING -> org.bukkit.entity.Painting.class;
            case GLOW_ITEM_FRAME -> org.bukkit.entity.GlowItemFrame.class;
            default -> org.bukkit.entity.ItemFrame.class;
        };
        int base = place ? 1 : 2;
        int x = Integer.parseInt(f[base]), y = Integer.parseInt(f[base + 1]), z = Integer.parseInt(f[base + 2]);
        Location at = new Location(p.api.getWorld(), x + 0.5, y + 0.5, z + 0.5);
        int id = place ? -1 : Integer.parseInt(f[1]);
        var h = Stub.of(iface, new VehicleImpl(id, type, at, p.api));
        org.bukkit.event.Cancellable e;
        if (place) {
            var face = org.bukkit.block.BlockFace.valueOf(f[4]);
            var clicked = p.api.getWorld().getBlockAt(x, y, z).getRelative(face.getOppositeFace());
            var item = new ItemStack(type == org.bukkit.entity.EntityType.PAINTING ? org.bukkit.Material.PAINTING
                    : type == org.bukkit.entity.EntityType.GLOW_ITEM_FRAME ? org.bukkit.Material.GLOW_ITEM_FRAME
                    : org.bukkit.Material.ITEM_FRAME);
            e = new org.bukkit.event.hanging.HangingPlaceEvent(h, p.api, clicked, face,
                    org.bukkit.inventory.EquipmentSlot.HAND, item);
        } else {
            var source = Stub.of(org.bukkit.damage.DamageSource.class, new PlayerDamage(p.api));
            e = new org.bukkit.event.hanging.HangingBreakByEntityEvent(h, p.api, source,
                    org.bukkit.event.hanging.HangingBreakEvent.RemoveCause.ENTITY);
        }
        plugins.callEvent((org.bukkit.event.Event) e);
        if (!place) {
            // `BlockAttachedEntity.hurtServer`: следом `EntityBreakByEntityEvent` с той же отменой.
            var broke = new io.papermc.paper.event.entity.EntityBreakByEntityEvent(h, p.api,
                    Stub.of(org.bukkit.damage.DamageSource.class, new PlayerDamage(p.api)),
                    io.papermc.paper.event.entity.EntityBreakEvent.RemoveCause.ENTITY);
            broke.setCancelled(e.isCancelled());
            plugins.callEvent(broke);
            return broke.isCancelled() ? "c" : "";
        }
        return e.isCancelled() ? "c" : "";
    }

    /** Удар игрока как {@code DamageSource} (@code player_attack). */
    record PlayerDamage(org.bukkit.entity.Player player) {
        public org.bukkit.entity.Entity getCausingEntity() { return player; }
        public org.bukkit.entity.Entity getDirectEntity() { return player; }
        public boolean isIndirect() { return false; }
        public Location getDamageLocation() { return player.getLocation(); }
        public Location getSourceLocation() { return player.getLocation(); }
        public float getFoodExhaustion() { return 0.1f; }
        public boolean scalesWithDifficulty() { return false; }
    }

    /** Транспорт для событий: только то, что известно в момент посадки. */
    record VehicleImpl(int id, org.bukkit.entity.EntityType type, Location location, org.bukkit.entity.Player rider) {
        public int getEntityId() { return id; }
        public org.bukkit.entity.EntityType getType() { return type; }
        public Location getLocation() { return location.clone(); }
        public World getWorld() { return location.getWorld(); }
        public boolean isValid() { return true; }
        public java.util.List<org.bukkit.entity.Entity> getPassengers() { return java.util.List.of(rider); }
    }

    /** Снаряд в момент броска. */
    record ThrownImpl(Location location, org.bukkit.util.Vector velocity, org.bukkit.entity.EntityType type,
            org.bukkit.projectiles.ProjectileSource shooter, ItemStack item) {
        public Location getLocation() { return location.clone(); }
        public World getWorld() { return location.getWorld(); }
        public org.bukkit.util.Vector getVelocity() { return velocity.clone(); }
        public org.bukkit.entity.EntityType getType() { return type; }
        public org.bukkit.projectiles.ProjectileSource getShooter() { return shooter; }
        public ItemStack getItem() { return item == null ? null : item.clone(); }
        public boolean isValid() { return true; }
    }

    /** Воткнутая стрела для {@code PlayerPickupArrowEvent}. */
    record ArrowImpl(Location location) {
        public Location getLocation() { return location.clone(); }
        public World getWorld() { return location.getWorld(); }
        public boolean isInBlock() { return true; }
        public boolean isValid() { return true; }
        public double getDamage() { return 2.0; }
        public org.bukkit.entity.EntityType getType() { return org.bukkit.entity.EntityType.ARROW; }
        public org.bukkit.entity.AbstractArrow.PickupStatus getPickupStatus() {
            return org.bukkit.entity.AbstractArrow.PickupStatus.ALLOWED;
        }
        public ItemStack getItemStack() { return new ItemStack(org.bukkit.Material.ARROW); }
    }

    /** Предмет на земле: {@code <id> <uuid>}. */
    static Item lying(PlayerImpl p, String id, String uuid) {
        return (Item) NonMobImpl.wrap(WorldImpl.of(p.api.getWorld()), Integer.parseInt(id), "minecraft:item",
                UUID.fromString(uuid), org.bukkit.entity.EntityType.ITEM);
    }

    /** Предмет, который игрок бросает: в мире его ещё нет. */
    static Item item(PlayerImpl p, ItemStack stack) {
        return Stub.of(Item.class, new ItemEntityImpl(p, stack));
    }

    static final class ItemEntityImpl {
        private final PlayerImpl owner;
        private final UUID id = UUID.randomUUID();
        private ItemStack stack;

        ItemEntityImpl(PlayerImpl owner, ItemStack stack) {
            this.owner = owner;
            this.stack = stack;
        }

        public ItemStack getItemStack() { return stack; }
        public void setItemStack(ItemStack s) { stack = s; }
        public UUID getUniqueId() { return id; }
        public World getWorld() { return owner.getWorld(); }
        /** {@code LivingEntity.createItemStackToDrop}: на 0.3 ниже глаз. */
        public org.bukkit.Location getLocation() { return owner.api.getEyeLocation().subtract(0, 0.3, 0); }
        public org.bukkit.Location getLocation(org.bukkit.Location to) {
            org.bukkit.Location at = getLocation();
            if (to != null) {
                to.set(at.getX(), at.getY(), at.getZ());
                to.setWorld(at.getWorld());
                to.setYaw(at.getYaw());
                to.setPitch(at.getPitch());
            }
            return to;
        }
        public org.bukkit.entity.EntityType getType() { return org.bukkit.entity.EntityType.ITEM; }
        public UUID getThrower() { return owner.id; }
        public boolean isValid() { return true; }

        @Override
        public String toString() {
            return "ChunkwakeItem{" + stack + "}";
        }
    }
}
