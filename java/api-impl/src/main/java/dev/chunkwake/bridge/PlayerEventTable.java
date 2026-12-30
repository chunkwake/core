package dev.chunkwake.bridge;

import com.destroystokyo.paper.ClientOption;
import com.destroystokyo.paper.SkinParts;
import com.destroystokyo.paper.event.player.PlayerAdvancementCriterionGrantEvent;
import com.destroystokyo.paper.event.player.PlayerArmorChangeEvent;
import com.destroystokyo.paper.event.player.PlayerClientOptionsChangeEvent;
import com.destroystokyo.paper.event.player.PlayerElytraBoostEvent;
import com.destroystokyo.paper.event.player.PlayerJumpEvent;
import com.destroystokyo.paper.event.player.PlayerPostRespawnEvent;
import com.destroystokyo.paper.event.player.PlayerRecipeBookClickEvent;
import com.destroystokyo.paper.event.player.PlayerSetSpawnEvent;
import com.destroystokyo.paper.event.player.PlayerStartSpectatingEntityEvent;
import com.destroystokyo.paper.event.player.PlayerStopSpectatingEntityEvent;
import com.destroystokyo.paper.event.profile.ProfileWhitelistVerifyEvent;
import com.destroystokyo.paper.event.server.AsyncTabCompleteEvent;
import com.destroystokyo.paper.event.player.PlayerConnectionCloseEvent;
import org.bukkit.event.server.BroadcastMessageEvent;
import org.bukkit.event.server.TabCompleteEvent;
import com.destroystokyo.paper.event.server.PaperServerListPingEvent;
import com.destroystokyo.paper.event.server.WhitelistToggleEvent;
import com.destroystokyo.paper.network.StatusClient;
import com.destroystokyo.paper.profile.PlayerProfile;
import io.papermc.paper.event.entity.EntityEquipmentChangedEvent;
import io.papermc.paper.event.packet.PlayerChunkLoadEvent;
import io.papermc.paper.event.packet.PlayerChunkUnloadEvent;
import io.papermc.paper.event.player.PlayerArmSwingEvent;
import io.papermc.paper.event.player.PlayerDeepSleepEvent;
import io.papermc.paper.event.player.PlayerInventorySlotChangeEvent;
import io.papermc.paper.event.player.PlayerPickBlockEvent;
import io.papermc.paper.event.player.PlayerPickEntityEvent;
import io.papermc.paper.event.player.PlayerStopUsingItemEvent;
import io.papermc.paper.event.player.PrePlayerAttackEntityEvent;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.EnumMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.Statistic;
import org.bukkit.advancement.Advancement;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityAirChangeEvent;
import org.bukkit.event.entity.EntityRegainHealthEvent;
import org.bukkit.event.entity.EntityResurrectEvent;
import org.bukkit.event.entity.EntityToggleGlideEvent;
import org.bukkit.event.player.PlayerAdvancementDoneEvent;
import org.bukkit.event.player.PlayerAnimationEvent;
import org.bukkit.event.player.PlayerAnimationType;
import org.bukkit.event.player.PlayerArmorStandManipulateEvent;
import org.bukkit.event.player.PlayerAttemptPickupItemEvent;
import org.bukkit.event.player.PlayerBedLeaveEvent;
import org.bukkit.event.player.PlayerChangedMainHandEvent;
import org.bukkit.event.player.PlayerCommandSendEvent;
import org.bukkit.event.player.PlayerExpCooldownChangeEvent;
import org.bukkit.event.player.PlayerInputEvent;
import org.bukkit.event.player.PlayerInteractAtEntityEvent;
import org.bukkit.event.player.PlayerItemBreakEvent;
import org.bukkit.event.player.PlayerItemDamageEvent;
import org.bukkit.event.player.PlayerLevelChangeEvent;
import org.bukkit.event.player.PlayerLocaleChangeEvent;
import org.bukkit.event.player.PlayerRecipeBookSettingsChangeEvent;
import org.bukkit.event.player.PlayerRecipeDiscoverEvent;
import org.bukkit.event.player.PlayerRiptideEvent;
import org.bukkit.event.player.PlayerStatisticIncrementEvent;
import org.bukkit.event.player.PlayerToggleFlightEvent;
import org.bukkit.event.player.PlayerVelocityEvent;
import org.bukkit.event.server.ServerCommandEvent;
import org.bukkit.event.server.ServerListPingEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MainHand;
import org.bukkit.util.Vector;

/**
 * События таблицы {@link EventTable}: область «Player» — сервер и игрок
 * (окна — {@link PlayerEventTable2}). Формат аргумента и ответа описан у
 * вариантов {@code live::Event}.
 */
@SuppressWarnings({"deprecation", "removal"})
final class PlayerEventTable {
    private PlayerEventTable() {}

    static final int JUMP = 100;

    /** Событие игрока: без игрока (уже вышел) — ничего. */
    static void on(int kind, java.util.function.BiFunction<EventTable.Ctx, Player, String> handler,
            org.bukkit.event.HandlerList... lists) {
        EventTable.on(kind, c -> {
            Player p = c.player();
            return p == null ? "" : handler.apply(c, p);
        }, lists);
    }

    static void register() {
        on(JUMP, (c, p) -> {
            var e = new PlayerJumpEvent(p, pose(c, 0), pose(c, 5));
            return c.call(e) ? target(e.getFrom()) : "";
        }, PlayerJumpEvent.getHandlerList());
        // PlayerFishEvent: `состояние РУКА|- опыт крючок пойманное|-` → `c` или опыт.
        on(312, (c, p) -> {
            if (!(c.entity(3) instanceof org.bukkit.entity.FishHook hook)) {
                return "";
            }
            var e = new org.bukkit.event.player.PlayerFishEvent(p, c.f(4).equals("-") ? null : c.entity(4), hook,
                    c.f(1).equals("-") ? null : c.of(EquipmentSlot.class, 1),
                    c.of(org.bukkit.event.player.PlayerFishEvent.State.class, 0));
            e.setExpToDrop(c.i(2));
            return c.call(e) ? "c" : String.valueOf(e.getExpToDrop());
        }, org.bukkit.event.player.PlayerFishEvent.getHandlerList());
        server();
        state();
        actions();
        world();
        PlayerEventTable2.register();
    }

    private static void server() {
        EventTable.on(101, PlayerEventTable::ping, ServerListPingEvent.getHandlerList());
        // ServerCommandEvent: строка команды → `c`, `m <строка>` или пусто.
        EventTable.on(102, c -> {
            var e = new ServerCommandEvent(c.server.console, c.arg);
            if (c.call(e)) {
                return "c";
            }
            return e.getCommand().equals(c.arg) ? "" : "m " + e.getCommand();
        }, ServerCommandEvent.getHandlerList());
        // PlayerCommandSendEvent: имена корней дерева → убранные плагинами.
        on(103, (c, p) -> {
            var names = new LinkedHashSet<String>(List.of(c.arg.split(" ")));
            var sent = new LinkedHashSet<>(names);
            // `Commands.sendCommands`: дерево сперва у `AsyncPlayerSendCommandsEvent`.
            ConnectionEvents.sendCommands(p, sent);
            if (!sent.isEmpty()) {
                c.call(new PlayerCommandSendEvent(p, sent));
            }
            names.removeAll(sent);
            return String.join(" ", names);
        }, PlayerCommandSendEvent.getHandlerList(),
                com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent.getHandlerList());
        EventTable.on(104, c -> {
            c.call(new WhitelistToggleEvent(c.b(0)));
            return "";
        }, WhitelistToggleEvent.getHandlerList());
        // ProfileWhitelistVerifyEvent: `имя uuid включён пускать оп` → `a`, `d <json>` или пусто.
        EventTable.on(105, c -> {
            PlayerProfile profile = new ProfileImpl(UUID.fromString(c.f(1)), c.f(0));
            var e = new ProfileWhitelistVerifyEvent(profile, c.b(2), c.b(3), c.b(4),
                    Component.translatable("multiplayer.disconnect.not_whitelisted"));
            c.call(e);
            if (e.isWhitelisted()) {
                return c.b(3) ? "" : "a";
            }
            return "d " + EventTable.json(e.kickMessage() == null ? Component.empty() : e.kickMessage());
        }, ProfileWhitelistVerifyEvent.getHandlerList());
    }

    /**
     * {@code PaperServerListPingEvent}: {@code ip порт протокол}, {@code хост порт},
     * MOTD (JSON), {@code max online}, строки {@code uuid имя} → {@code c} (не
     * отвечать) или тот же набор: {@code протокол max online скрыть}, название
     * версии, MOTD, значок ({@code -} — нет), выборка игроков.
     */
    private static String ping(EventTable.Ctx c) {
        String[] head = c.line(0).split(" ");
        String[] host = c.line(1).split(" ");
        InetSocketAddress address = new InetSocketAddress(head[0], Integer.parseInt(head[1]));
        InetSocketAddress virtual = host.length < 2 || host[0].isEmpty() ? null
                : InetSocketAddress.createUnresolved(host[0], Integer.parseInt(host[1]));
        int protocol = Integer.parseInt(head[2]);
        String[] counts = c.line(3).split(" ");
        String versionName = c.line(4);
        StatusClient client = Stub.of(StatusClient.class, new Client(address, protocol, virtual));
        var e = new PaperServerListPingEvent(client, c.component(2), Integer.parseInt(counts[1]),
                Integer.parseInt(counts[0]), versionName, Integer.parseInt(counts[2]), c.server.api.getServerIcon());
        for (int i = 5; i < c.lines(); i++) {
            String[] f = c.line(i).split(" ", 2);
            if (f.length == 2) {
                e.getListedPlayers().add(new com.destroystokyo.paper.event.server.PaperServerListPingEvent
                        .ListedPlayerInfo(f[1], UUID.fromString(f[0])));
            }
        }
        if (c.call(e)) {
            return "c";
        }
        StringBuilder out = new StringBuilder();
        out.append(e.getProtocolVersion()).append(' ').append(e.getMaxPlayers()).append(' ')
                .append(e.getNumPlayers()).append(' ').append(e.shouldHidePlayers() ? 1 : 0)
                .append('\n').append(e.getVersion().replace('\n', ' '))
                .append('\n').append(EventTable.json(e.motd()))
                .append('\n').append(e.getServerIcon() == null || e.getServerIcon().getData() == null
                        ? "-" : e.getServerIcon().getData());
        for (var info : e.getListedPlayers()) {
            out.append('\n').append(info.id()).append(' ').append(info.name().replace('\n', ' '));
        }
        return out.toString();
    }

    /** {@code StatusClient} опрашивающего список серверов. */
    record Client(InetSocketAddress address, int protocol, InetSocketAddress virtual) {
        public InetSocketAddress getAddress() { return address; }
        public java.net.SocketAddress getSocketAddress() { return address; }
        public java.net.SocketAddress getRawAddress() { return address; }
        public int getProtocolVersion() { return protocol; }
        public InetSocketAddress getVirtualHost() { return virtual; }
        public boolean isLegacy() { return false; }
    }

    /** То, что видно из разницы состояния между тиками и из настроек клиента. */
    private static void state() {
        on(106, (c, p) -> {
            c.call(new PlayerLevelChangeEvent(p, c.i(0), c.i(1)));
            return "";
        }, PlayerLevelChangeEvent.getHandlerList());
        on(107, (c, p) -> {
            c.call(new PlayerArmorChangeEvent(p, PlayerArmorChangeEvent.SlotType.valueOf(c.line(0)),
                    c.stackOrAir(1), c.stackOrAir(2)));
            return "";
        }, PlayerArmorChangeEvent.getHandlerList());
        on(108, (c, p) -> {
            String[] slots = c.line(0).split(" ");
            var changes = new EnumMap<EquipmentSlot, EntityEquipmentChangedEvent.EquipmentChange>(EquipmentSlot.class);
            for (int i = 0; i < slots.length; i++) {
                changes.put(EquipmentSlot.valueOf(slots[i]), Stub.of(EntityEquipmentChangedEvent.EquipmentChange.class,
                        new Change(c.stackOrAir(1 + i * 2), c.stackOrAir(2 + i * 2))));
            }
            c.call(new EntityEquipmentChangedEvent(p, changes));
            return "";
        }, EntityEquipmentChangedEvent.getHandlerList());
        on(109, (c, p) -> {
            c.call(new PlayerInventorySlotChangeEvent(p, Integer.parseInt(c.line(0)),
                    c.stackOrAir(1), c.stackOrAir(2)));
            return "";
        }, PlayerInventorySlotChangeEvent.getHandlerList());
        on(110, (c, p) -> c.cancel(new PlayerDeepSleepEvent(p)), PlayerDeepSleepEvent.getHandlerList());
        on(111, (c, p) -> {
            c.call(new PlayerChangedMainHandEvent(p, MainHand.valueOf(c.f(0))));
            return "";
        }, PlayerChangedMainHandEvent.getHandlerList());
        on(112, (c, p) -> {
            c.call(new PlayerLocaleChangeEvent(p, c.f(0)));
            return "";
        }, PlayerLocaleChangeEvent.getHandlerList());
        on(113, PlayerEventTable::clientOptions, PlayerClientOptionsChangeEvent.getHandlerList());
        // EntityAirChangeEvent: новое значение → `c`, пусто или другое.
        on(114, (c, p) -> {
            var e = new EntityAirChangeEvent(p, c.i(0));
            if (c.call(e)) {
                return "c";
            }
            return e.getAmount() == c.i(0) ? "" : Integer.toString(e.getAmount());
        }, EntityAirChangeEvent.getHandlerList());
        on(115, (c, p) -> {
            c.call(new PlayerInputEvent(p, Stub.of(org.bukkit.Input.class, new Keys(c.i(0)))));
            return "";
        }, PlayerInputEvent.getHandlerList());
    }

    record Change(ItemStack oldItem, ItemStack newItem) {
        public ItemStack oldItem() { return oldItem.clone(); }
        public ItemStack newItem() { return newItem.clone(); }
    }

    /** Биты {@code ServerboundPlayerInputPacket}. */
    record Keys(int bits) {
        public boolean isForward() { return (bits & 1) != 0; }
        public boolean isBackward() { return (bits & 2) != 0; }
        public boolean isLeft() { return (bits & 4) != 0; }
        public boolean isRight() { return (bits & 8) != 0; }
        public boolean isJump() { return (bits & 16) != 0; }
        public boolean isSneak() { return (bits & 32) != 0; }
        public boolean isSprint() { return (bits & 64) != 0; }
    }

    record Skin(int raw) {
        public boolean hasCapeEnabled() { return (raw & 1) != 0; }
        public boolean hasJacketEnabled() { return (raw & 2) != 0; }
        public boolean hasLeftSleeveEnabled() { return (raw & 4) != 0; }
        public boolean hasRightSleeveEnabled() { return (raw & 8) != 0; }
        public boolean hasLeftPantsEnabled() { return (raw & 16) != 0; }
        public boolean hasRightPantsEnabled() { return (raw & 32) != 0; }
        public boolean hasHatsEnabled() { return (raw & 64) != 0; }
        public int getRaw() { return raw; }
    }

    /** {@code дальность чат цвета кожа рука фильтр список частицы}, строкой ниже язык. */
    private static String clientOptions(EventTable.Ctx c, Player p) {
        Map<ClientOption<?>, Object> map = new java.util.HashMap<>();
        map.put(ClientOption.LOCALE, c.line(1));
        map.put(ClientOption.VIEW_DISTANCE, c.i(0));
        map.put(ClientOption.CHAT_VISIBILITY, ClientOption.ChatVisibility.values()[c.i(1)]);
        map.put(ClientOption.CHAT_COLORS_ENABLED, c.b(2));
        map.put(ClientOption.SKIN_PARTS, Stub.of(SkinParts.class, new Skin(c.i(3))));
        map.put(ClientOption.MAIN_HAND, c.i(4) == 0 ? MainHand.LEFT : MainHand.RIGHT);
        map.put(ClientOption.TEXT_FILTERING_ENABLED, c.b(5));
        map.put(ClientOption.ALLOW_SERVER_LISTINGS, c.b(6));
        map.put(ClientOption.PARTICLE_VISIBILITY, ClientOption.ParticleVisibility.values()[c.i(7)]);
        c.call(new PlayerClientOptionsChangeEvent(p, map));
        return "";
    }

    private static void actions() {
        on(116, (c, p) -> {
            EquipmentSlot hand = EquipmentSlot.valueOf(c.f(0));
            // `PlayerArmSwingEvent` — подкласс `PlayerAnimationEvent`, общий список слушателей.
            var e = new PlayerArmSwingEvent(p, hand);
            return c.cancel(e);
        }, PlayerAnimationEvent.getHandlerList(), PlayerArmSwingEvent.getHandlerList());
        on(117, (c, p) -> {
            Entity target = c.entity(0);
            return target == null ? "" : c.cancel(new PrePlayerAttackEntityEvent(p, target, c.b(1)));
        }, PrePlayerAttackEntityEvent.getHandlerList());
        on(118, (c, p) -> {
            Entity target = c.entity(0);
            return target == null ? "" : c.cancel(new PlayerInteractAtEntityEvent(p, target,
                    new Vector(c.d(2), c.d(3), c.d(4)), EquipmentSlot.valueOf(c.f(1))));
        }, PlayerInteractAtEntityEvent.getHandlerList());
        // PlayerItemDamageEvent: `урон исходный`, строкой ниже стопка → `c` или новый урон.
        on(119, (c, p) -> {
            var e = new PlayerItemDamageEvent(p, c.stackOrAir(1), c.i(0), c.i(1));
            if (c.call(e)) {
                return "c";
            }
            int damage = e.getDamage();
            // `ItemStack.hurtAndBreak`: следом общее для всех живых `EntityDamageItemEvent`.
            if (damage > 0) {
                var general = new io.papermc.paper.event.entity.EntityDamageItemEvent(p, c.stackOrAir(1), damage);
                if (c.call(general)) {
                    return "c";
                }
                damage = general.getDamage();
            }
            return damage == c.i(0) ? "" : Integer.toString(damage);
        }, PlayerItemDamageEvent.getHandlerList(),
                io.papermc.paper.event.entity.EntityDamageItemEvent.getHandlerList());
        on(120, (c, p) -> {
            c.call(new PlayerItemBreakEvent(p, c.stackOrAir(1)));
            return "";
        }, PlayerItemBreakEvent.getHandlerList());
        on(121, (c, p) -> {
            var e = new PlayerExpCooldownChangeEvent(p, c.i(0),
                    c.of(PlayerExpCooldownChangeEvent.ChangeReason.class, 1));
            c.call(e);
            return e.getNewCooldown() == c.i(0) ? "" : Integer.toString(e.getNewCooldown());
        }, PlayerExpCooldownChangeEvent.getHandlerList());
        on(122, (c, p) -> c.cancel(new PlayerToggleFlightEvent(p, c.b(0))),
                PlayerToggleFlightEvent.getHandlerList());
        on(327, (c, p) -> c.cancel(new org.bukkit.event.entity.EntityToggleSwimEvent(p, c.b(0))),
                org.bukkit.event.entity.EntityToggleSwimEvent.getHandlerList());
        // Ответ на `retrieveCookie`: `ключ hex|-`.
        on(500, (c, p) -> {
            PluginState.cookie(p.getUniqueId(), c.f(0), c.f(1));
            return "";
        });
        on(328, (c, p) -> {
            c.call(new org.bukkit.event.entity.EntityPoseChangeEvent(p,
                    org.bukkit.entity.Pose.values()[c.i(0)]));
            return "";
        }, org.bukkit.event.entity.EntityPoseChangeEvent.getHandlerList());
        on(329, (c, p) -> {
            var seen = c.entity(0);
            return seen == null ? "" : c.cancel(new io.papermc.paper.event.player.PlayerTrackEntityEvent(p, seen));
        }, io.papermc.paper.event.player.PlayerTrackEntityEvent.getHandlerList());
        on(330, (c, p) -> {
            var seen = c.entity(0);
            if (seen != null) {
                c.call(new io.papermc.paper.event.player.PlayerUntrackEntityEvent(p, seen));
            }
            return "";
        }, io.papermc.paper.event.player.PlayerUntrackEntityEvent.getHandlerList());
        on(331, (c, p) -> {
            c.call(new io.papermc.paper.event.player.PlayerClientLoadedWorldEvent(p, c.b(0)));
            return "";
        }, io.papermc.paper.event.player.PlayerClientLoadedWorldEvent.getHandlerList());
        // 337: `x y z сторона было стало` → `c`, пусто или страница.
        on(337, (c, p) -> {
            if (!(c.block(0).getState() instanceof org.bukkit.block.Lectern lectern)) {
                return "";
            }
            var e = new io.papermc.paper.event.player.PlayerLecternPageChangeEvent(p, lectern,
                    lectern.getInventory().getItem(0),
                    io.papermc.paper.event.player.PlayerLecternPageChangeEvent.PageChangeDirection.valueOf(c.f(3)),
                    c.i(4), c.i(5));
            return c.call(e) ? "c" : Integer.toString(e.getNewPage());
        }, io.papermc.paper.event.player.PlayerLecternPageChangeEvent.getHandlerList());
        on(338, (c, p) -> c.block(0).getState() instanceof org.bukkit.block.Lectern lectern
                ? c.cancel(new org.bukkit.event.player.PlayerTakeLecternBookEvent(p, lectern)) : "",
                org.bukkit.event.player.PlayerTakeLecternBookEvent.getHandlerList());
        // 339: `x y z`, книга → `c`, пусто или другая книга.
        on(339, (c, p) -> {
            ItemStack book = c.stack(1);
            var e = new io.papermc.paper.event.player.PlayerInsertLecternBookEvent(p, c.block(0), book.clone());
            if (c.call(e)) {
                return "c";
            }
            return e.getBook().equals(book) ? "" : ItemBridge.line(e.getBook());
        }, io.papermc.paper.event.player.PlayerInsertLecternBookEvent.getHandlerList());
        // 340: `рамка действие`, предмет → `c`, пусто или другой предмет.
        on(340, (c, p) -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.ItemFrame frame)) {
                return "";
            }
            ItemStack item = c.stack(1);
            var e = new io.papermc.paper.event.player.PlayerItemFrameChangeEvent(p, frame, item.clone(),
                    io.papermc.paper.event.player.PlayerItemFrameChangeEvent.ItemFrameChangeAction.valueOf(c.f(1)));
            if (c.call(e)) {
                return "c";
            }
            return e.getItemStack().equals(item) ? "" : ItemBridge.line(e.getItemStack());
        }, io.papermc.paper.event.player.PlayerItemFrameChangeEvent.getHandlerList());
        on(341, (c, p) -> {
            var by = c.entity(0);
            if (by == null) {
                return "";
            }
            var e = new io.papermc.paper.event.player.PlayerShieldDisableEvent(p, by, c.i(1));
            return c.call(e) ? "c" : Integer.toString(e.getCooldown());
        }, io.papermc.paper.event.player.PlayerShieldDisableEvent.getHandlerList());
        on(342, (c, p) -> {
            var type = org.bukkit.Material.matchMaterial(c.f(0));
            if (type == null) {
                return "";
            }
            var e = new io.papermc.paper.event.player.PlayerItemCooldownEvent(p, type,
                    NamespacedKey.fromString(c.f(1)), c.i(2));
            return c.call(e) ? "c" : Integer.toString(e.getCooldown());
        }, io.papermc.paper.event.player.PlayerItemCooldownEvent.getHandlerList());
        on(343, (c, p) -> {
            var e = new org.bukkit.event.entity.EntityExhaustionEvent(p,
                    org.bukkit.event.entity.EntityExhaustionEvent.ExhaustionReason.valueOf(c.f(0)),
                    Float.parseFloat(c.f(1)));
            return c.call(e) ? "c" : Float.toString(e.getExhaustion());
        }, org.bukkit.event.entity.EntityExhaustionEvent.getHandlerList());
        on(123, (c, p) -> c.cancel(new EntityToggleGlideEvent(p, c.b(0))),
                EntityToggleGlideEvent.getHandlerList());
        on(124, (c, p) -> {
            var e = new EntityResurrectEvent(p, c.f(0).equals("-") ? null : EquipmentSlot.valueOf(c.f(0)));
            // Без тотема событие приходит уже отменённым, как у Paper.
            e.setCancelled(c.f(0).equals("-"));
            c.call(e);
            return e.isCancelled() ? "c" : "a";
        }, EntityResurrectEvent.getHandlerList());
        on(125, (c, p) -> c.cancel(new PlayerRiptideEvent(p, c.stackOrAir(1),
                new Vector(c.d(0), c.d(1), c.d(2)))), PlayerRiptideEvent.getHandlerList());
        on(126, (c, p) -> {
            var firework = (org.bukkit.entity.Firework) c.entity(1);
            if (firework == null) {
                return "";
            }
            var e = new PlayerElytraBoostEvent(p, c.stackOrAir(1), firework, EquipmentSlot.valueOf(c.f(0)));
            if (c.call(e)) {
                return "c";
            }
            return e.shouldConsume() ? "" : "k";
        }, PlayerElytraBoostEvent.getHandlerList());
        on(127, (c, p) -> {
            Location at = c.at(0);
            at.setYaw(c.fl(3));
            at.setPitch(c.fl(4));
            c.call(new PlayerPostRespawnEvent(p, at, c.b(5), c.b(6), c.b(7),
                    org.bukkit.event.player.PlayerRespawnEvent.RespawnReason.valueOf(c.f(8))));
            return "";
        }, PlayerPostRespawnEvent.getHandlerList());
        on(128, (c, p) -> c.cancel(new PlayerBedLeaveEvent(p, c.block(0), c.b(3))),
                PlayerBedLeaveEvent.getHandlerList());
        // PlayerSetSpawnEvent: `ПРИЧИНА x y z yaw forced notify` → `c`, пусто или `x y z yaw forced`.
        on(129, (c, p) -> {
            Location at = c.f(1).equals("-") ? null : c.at(1);
            if (at != null) {
                at.setYaw(c.fl(4));
            }
            var cause = c.of(PlayerSetSpawnEvent.Cause.class, 0);
            // `setRespawnPosition`: устаревшее событие идёт первым и передаёт итог новому.
            var old = new org.bukkit.event.player.PlayerSpawnChangeEvent(p, at, c.b(5),
                    cause == PlayerSetSpawnEvent.Cause.PLAYER_RESPAWN
                            ? org.bukkit.event.player.PlayerSpawnChangeEvent.Cause.RESET
                            : org.bukkit.event.player.PlayerSpawnChangeEvent.Cause.valueOf(cause.name()));
            c.call(old);
            var e = new PlayerSetSpawnEvent(p, cause, old.getNewSpawn(), old.isForced(), c.b(6),
                    c.b(6) ? Component.translatable("block.minecraft.set_spawn") : null);
            e.setCancelled(old.isCancelled());
            if (c.call(e)) {
                return "c";
            }
            Location now = e.getLocation();
            if (now == null) {
                return "";
            }
            return now.getX() + " " + now.getY() + " " + now.getZ() + " " + now.getYaw() + " "
                    + (e.isForced() ? 1 : 0) + " " + (e.willNotifyPlayer() ? 1 : 0);
        }, PlayerSetSpawnEvent.getHandlerList(), org.bukkit.event.player.PlayerSpawnChangeEvent.getHandlerList());
        // PlayerStatisticIncrementEvent: `тип значение было стало` → `c` или пусто.
        on(130, (c, p) -> {
            Statistic stat = statistic(c.f(0), c.f(1));
            if (stat == null) {
                return "";
            }
            int before = c.i(2);
            int now = c.i(3);
            PlayerStatisticIncrementEvent e;
            if (stat.getType() == Statistic.Type.BLOCK || stat.getType() == Statistic.Type.ITEM) {
                var material = org.bukkit.Material.matchMaterial(c.f(1));
                if (material == null) {
                    return "";
                }
                e = new PlayerStatisticIncrementEvent(p, stat, before, now, material);
            } else if (stat.getType() == Statistic.Type.ENTITY) {
                var type = org.bukkit.entity.EntityType.fromName(c.f(1).replace("minecraft:", ""));
                if (type == null) {
                    return "";
                }
                e = new PlayerStatisticIncrementEvent(p, stat, before, now, type);
            } else {
                e = new PlayerStatisticIncrementEvent(p, stat, before, now);
            }
            return c.cancel(e);
        }, PlayerStatisticIncrementEvent.getHandlerList());
        // PlayerAdvancementDoneEvent: `id`, строкой ниже сообщение (JSON или `-`)
        // → пусто, `n` (не объявлять) или `m <json>`.
        on(131, (c, p) -> {
            Component message = c.component(1);
            var e = new PlayerAdvancementDoneEvent(p, advancement(c.line(0)), message);
            c.call(e);
            if (java.util.Objects.equals(e.message(), message)) {
                return "";
            }
            return e.message() == null ? "n" : "m " + EventTable.json(e.message());
        }, PlayerAdvancementDoneEvent.getHandlerList());
        on(132, (c, p) -> c.cancel(new PlayerAdvancementCriterionGrantEvent(p, advancement(c.line(0)), c.line(1))),
                PlayerAdvancementCriterionGrantEvent.getHandlerList());
        on(133, (c, p) -> c.cancel(new PlayerRecipeDiscoverEvent(p, NamespacedKey.fromString(c.f(0)), c.b(1))),
                PlayerRecipeDiscoverEvent.getHandlerList());
        // PlayerRecipeBookClickEvent: `id всё` → `c`, пусто или новые `id всё`.
        on(134, (c, p) -> {
            NamespacedKey id = NamespacedKey.fromString(c.f(0));
            var e = new PlayerRecipeBookClickEvent(p, id, c.b(1));
            if (c.call(e)) {
                return "c";
            }
            NamespacedKey chosen = e.getRecipe();
            boolean all = e.isMakeAll();
            // Затем устаревшее событие Bukkit: только при слушателях.
            if (org.bukkit.event.player.PlayerRecipeBookClickEvent.getHandlerList()
                    .getRegisteredListeners().length > 0) {
                var recipe = org.bukkit.Bukkit.getRecipe(chosen);
                if (recipe == null) {
                    return "c";
                }
                var old = new org.bukkit.event.player.PlayerRecipeBookClickEvent(p, recipe, all);
                c.call(old);
                chosen = ((org.bukkit.Keyed) old.getRecipe()).getKey();
                all = old.isShiftClick();
            }
            return chosen.equals(id) && all == c.b(1) ? "" : chosen + " " + (all ? 1 : 0);
        }, PlayerRecipeBookClickEvent.getHandlerList(),
                org.bukkit.event.player.PlayerRecipeBookClickEvent.getHandlerList());
        on(135, (c, p) -> {
            c.call(new PlayerRecipeBookSettingsChangeEvent(p,
                    c.of(PlayerRecipeBookSettingsChangeEvent.RecipeBookType.class, 0), c.b(1), c.b(2)));
            return "";
        }, PlayerRecipeBookSettingsChangeEvent.getHandlerList());
        on(136, (c, p) -> {
            var item = Events.lying((PlayerImpl) c.impl(), c.f(0), c.f(1));
            return c.cancel(new PlayerAttemptPickupItemEvent(p, item, c.i(2)));
        }, PlayerAttemptPickupItemEvent.getHandlerList());
        on(137, (c, p) -> {
            c.call(new PlayerStopUsingItemEvent(p, c.stackOrAir(1), c.i(0)));
            return "";
        }, PlayerStopUsingItemEvent.getHandlerList());
        // PlayerPickBlockEvent / PlayerPickEntityEvent: цель, `с данными откуда куда`,
        // строкой ниже стопка → `c`, пусто или новые `откуда куда`.
        on(138, (c, p) -> {
            var e = new PlayerPickBlockEvent(p, c.block(0), c.stackOrAir(1), c.b(3), c.i(5), c.i(4));
            if (c.call(e)) {
                return "c";
            }
            return e.getSourceSlot() == c.i(4) && e.getTargetSlot() == c.i(5)
                    ? "" : e.getSourceSlot() + " " + e.getTargetSlot();
        }, PlayerPickBlockEvent.getHandlerList());
        on(139, (c, p) -> {
            Entity target = c.entity(0);
            if (target == null) {
                return "";
            }
            var e = new PlayerPickEntityEvent(p, target, c.stackOrAir(1), c.b(1), c.i(3), c.i(2));
            if (c.call(e)) {
                return "c";
            }
            return e.getSourceSlot() == c.i(2) && e.getTargetSlot() == c.i(3)
                    ? "" : e.getSourceSlot() + " " + e.getTargetSlot();
        }, PlayerPickEntityEvent.getHandlerList());
        on(140, (c, p) -> {
            Entity now = c.entity(0);
            return now == null ? "" : c.cancel(new PlayerStartSpectatingEntityEvent(p, p, now));
        }, PlayerStartSpectatingEntityEvent.getHandlerList());
        on(141, (c, p) -> {
            Entity was = c.entity(0);
            return was == null ? "" : c.cancel(new PlayerStopSpectatingEntityEvent(p, was));
        }, PlayerStopSpectatingEntityEvent.getHandlerList());
        // EntityRegainHealthEvent: `сколько ПРИЧИНА` → `c`, пусто или другое число.
        on(142, (c, p) -> {
            double amount = c.d(0);
            var e = new EntityRegainHealthEvent((LivingEntity) p, amount,
                    c.of(EntityRegainHealthEvent.RegainReason.class, 1));
            if (c.call(e)) {
                return "c";
            }
            return e.getAmount() == amount ? "" : Double.toString(e.getAmount());
        }, EntityRegainHealthEvent.getHandlerList());
        on(143, (c, p) -> {
            Vector v = new Vector(c.d(0), c.d(1), c.d(2));
            var e = new PlayerVelocityEvent(p, v.clone());
            if (c.call(e)) {
                return "c";
            }
            Vector now = e.getVelocity();
            return now.equals(v) ? "" : now.getX() + " " + now.getY() + " " + now.getZ();
        }, PlayerVelocityEvent.getHandlerList());
        // PlayerArmorStandManipulateEvent: `сущность РУКА СЛОТ`, вещь игрока, вещь стойки → `c`.
        on(160, (c, p) -> {
            Entity stand = c.entity(c.line(0).split(" ")[0]);
            if (!(stand instanceof org.bukkit.entity.ArmorStand armorStand)) {
                return "";
            }
            return c.cancel(new PlayerArmorStandManipulateEvent(p, armorStand, c.stackOrAir(1), c.stackOrAir(2),
                    EquipmentSlot.valueOf(c.f(2)), EquipmentSlot.valueOf(c.f(1))));
        }, PlayerArmorStandManipulateEvent.getHandlerList());
    }

    private static void world() {
        on(145, (c, p) -> {
            c.call(new PlayerChunkLoadEvent(c.world().getChunkAt(c.i(0), c.i(1)), p));
            return "";
        }, PlayerChunkLoadEvent.getHandlerList());
        on(146, (c, p) -> {
            c.call(new PlayerChunkUnloadEvent(c.world().getChunkAt(c.i(0), c.i(1)), p));
            return "";
        }, PlayerChunkUnloadEvent.getHandlerList());

    }

    /**
     * Подсказки: {@code AsyncTabCompleteEvent}, при его молчании — команды,
     * затем {@code TabCompleteEvent}. Порядок Paper.
     */
    static String tabComplete(ChunkwakeServer server, Player p, String line) {
        var plugins = server.api.getPluginManager();
        var async = new AsyncTabCompleteEvent(p, "/" + line, true, null);
        plugins.callEvent(async);
        if (async.isCancelled()) {
            return "";
        }
        List<String> out = new ArrayList<>();
        if (async.isHandled()) {
            async.completions().forEach(c -> out.add(c.suggestion()));
        } else {
            List<String> found = server.commandMap().tabComplete(p, line);
            if (found != null) {
                out.addAll(found);
            }
        }
        if (TabCompleteEvent.getHandlerList().getRegisteredListeners().length > 0) {
            var e = new TabCompleteEvent(p, "/" + line, new ArrayList<>(out), true, null);
            plugins.callEvent(e);
            return e.isCancelled() ? "" : String.join("\n", e.getCompletions());
        }
        return String.join("\n", out);
    }

    /** {@code Server.broadcast}: {@code BroadcastMessageEvent} меняет текст и получателей. */
    static int broadcast(ChunkwakeServer server, Component message) {
        if (BroadcastMessageEvent.getHandlerList().getRegisteredListeners().length == 0) {
            server.announce(message);
            return server.api.getOnlinePlayers().size();
        }
        var all = new LinkedHashSet<org.bukkit.command.CommandSender>(server.api.getOnlinePlayers());
        all.add(server.console);
        var sent = new LinkedHashSet<>(all);
        var e = new BroadcastMessageEvent(!org.bukkit.Bukkit.isPrimaryThread(), message, sent);
        server.api.getPluginManager().callEvent(e);
        if (e.isCancelled()) {
            return 0;
        }
        for (var to : e.getRecipients()) {
            to.sendMessage(e.message());
        }
        return e.getRecipients().size();
    }

    /** {@code PlayerConnectionCloseEvent} после ухода игрока. */
    static void connectionClosed(ChunkwakeServer server, PlayerImpl p) {
        if (PlayerConnectionCloseEvent.getHandlerList().getRegisteredListeners().length == 0) {
            return;
        }
        var e = new PlayerConnectionCloseEvent(p.id, p.name, p.getAddress(), true);
        // Событие асинхронное: вызывается вне главного потока.
        var thread = new Thread(() -> server.api.getPluginManager().callEvent(e), "Connection Close");
        thread.start();
    }

    /** Значок сервера 64×64 как data-URL. */
    static org.bukkit.util.CachedServerIcon icon(java.awt.image.BufferedImage image) throws java.io.IOException {
        if (image.getWidth() != 64 || image.getHeight() != 64) {
            throw new IllegalArgumentException("Must be 64 pixels wide and tall");
        }
        var png = new java.io.ByteArrayOutputStream();
        javax.imageio.ImageIO.write(image, "PNG", png);
        return Stub.of(org.bukkit.util.CachedServerIcon.class,
                new Icon("data:image/png;base64," + java.util.Base64.getEncoder().encodeToString(png.toByteArray())));
    }

    record Icon(String data) {
        public String getData() { return data; }
        public boolean isEmpty() { return data == null; }
    }

    /** Достижение для события: ключ настоящий, остального у моста нет. */
    private static Advancement advancement(String id) {
        return Advancements.get(NamespacedKey.fromString(id));
    }

    /** {@code Statistic} по типу и значению счётчика ванилы; {@code null} — такой нет. */
    static Statistic statistic(String type, String value) {
        String want = type.equals("minecraft:custom") ? value : type;
        for (Statistic s : Statistic.values()) {
            if (s.getKey().toString().equals(want)) {
                return s;
            }
        }
        return null;
    }

    /** Точка и взгляд из пяти полей подряд. */
    private static Location pose(EventTable.Ctx c, int field) {
        Location l = c.at(field);
        l.setYaw(c.fl(field + 3));
        l.setPitch(c.fl(field + 4));
        return l;
    }

    /** Ответ «перенести сюда». */
    private static String target(Location l) {
        return "t " + l.getX() + " " + l.getY() + " " + l.getZ() + " " + l.getYaw() + " " + l.getPitch();
    }
}
