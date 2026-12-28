package dev.chunkwake.bridge;

import com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent;
import com.destroystokyo.paper.event.brigadier.AsyncPlayerSendSuggestionsEvent;
import com.destroystokyo.paper.event.player.PlayerAttackEntityCooldownResetEvent;
import com.destroystokyo.paper.event.player.PlayerReadyArrowEvent;
import com.destroystokyo.paper.event.player.PlayerUseUnknownEntityEvent;
import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import com.mojang.brigadier.context.StringRange;
import com.mojang.brigadier.suggestion.Suggestion;
import com.mojang.brigadier.suggestion.Suggestions;
import com.mojang.brigadier.tree.CommandNode;
import com.mojang.brigadier.tree.RootCommandNode;
import io.papermc.paper.block.bed.BedEnterProblem;
import io.papermc.paper.block.bed.BedRuleResult;
import io.papermc.paper.event.block.BlockBreakProgressUpdateEvent;
import io.papermc.paper.event.inventory.ItemCraftedEvent;
import io.papermc.paper.event.inventory.PlayerBundleItemSelectEvent;
import io.papermc.paper.event.packet.ClientTickEndEvent;
import io.papermc.paper.event.player.AsyncChatCommandDecorateEvent;
import io.papermc.paper.event.player.AsyncChatDecorateEvent;
import io.papermc.paper.event.player.PlayerBedFailEnterEvent;
import io.papermc.paper.event.player.PlayerChangeBeaconEffectEvent;
import io.papermc.paper.event.player.PlayerFailMoveEvent;
import io.papermc.paper.event.player.PlayerMapFilledEvent;
import io.papermc.paper.event.player.PlayerSignCommandPreprocessEvent;
import io.papermc.paper.event.player.PlayerSwapWithEquipmentSlotEvent;
import io.papermc.paper.event.server.ServerResourcesReloadedEvent;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.NamespacedKey;
import org.bukkit.entity.Player;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.potion.PotionEffectType;

/**
 * События соединения, чата, команд и действий игрока: номера 420–459
 * {@code live::Event}.
 */
@SuppressWarnings({"deprecation", "removal", "unchecked", "rawtypes"})
final class ConnectionEvents {
    private ConnectionEvents() {}

    /**
     * {@code AsyncPlayerSendCommandsEvent}: сначала асинхронно
     * ({@code hasFiredAsync = false}), затем в главном потоке. Убранные из
     * дерева корни уходят и из {@code names}.
     */
    static void sendCommands(Player p, Set<String> names) {
        if (AsyncPlayerSendCommandsEvent.getHandlerList().getRegisteredListeners().length == 0) {
            return;
        }
        var root = new RootCommandNode();
        for (String name : names) {
            root.addChild(LiteralArgumentBuilder.literal(name).build());
        }
        try {
            CompletableFuture.runAsync(() -> new AsyncPlayerSendCommandsEvent(p, root, false).callEvent())
                    .get(1, TimeUnit.SECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        } catch (java.util.concurrent.ExecutionException | java.util.concurrent.TimeoutException e) {
            Bukkit.getLogger().log(java.util.logging.Level.WARNING, "AsyncPlayerSendCommandsEvent", e);
        }
        new AsyncPlayerSendCommandsEvent(p, root, true).callEvent();
        Set<String> left = new HashSet<>();
        for (Object node : root.getChildren()) {
            left.add(((CommandNode) node).getName());
        }
        names.retainAll(left);
    }

    /**
     * {@code ImprovedChatDecorator}: событие чата или команды ({@code command});
     * отмена оставляет исходный текст.
     */
    static Component decorate(Player p, boolean command, Component message) {
        var list = command ? AsyncChatCommandDecorateEvent.getHandlerList() : AsyncChatDecorateEvent.getHandlerList();
        if (list.getRegisteredListeners().length == 0) {
            return message;
        }
        AsyncChatDecorateEvent e = command
                ? new AsyncChatCommandDecorateEvent(p, message)
                : new AsyncChatDecorateEvent(p, message);
        return e.callEvent() ? e.result() : message;
    }

    static void register() {
        RemoteEvents.register();
        ConfigurationEvents.register();
        // `длина_до_слова длина_слова\nбуфер\nвариант…` → пусто, `c` или новый набор.
        EventTable.on(420, ConnectionEvents::suggestions, AsyncPlayerSendSuggestionsEvent.getHandlerList());
        // `x y z FRONT|BACK\nкоманда` → `c`, пусто или `m <команда>`.
        PlayerEventTable.on(421, (c, p) -> {
            if (!(c.block(0).getState() instanceof org.bukkit.block.Sign sign)) {
                return "";
            }
            String line = c.line(1);
            String command = line.startsWith("/") ? line : "/" + line;
            var e = new PlayerSignCommandPreprocessEvent(p, command, new HashSet<>(Bukkit.getOnlinePlayers()),
                    sign, org.bukkit.block.sign.Side.valueOf(c.f(3)));
            if (c.call(e)) {
                return "c";
            }
            return e.getMessage().equals(command) ? "" : "m " + e.getMessage();
        }, PlayerSignCommandPreprocessEvent.getHandlerList(),
                org.bukkit.event.player.PlayerCommandPreprocessEvent.getHandlerList());
        // `AsyncChatCommandDecorateEvent`: текст сообщения команды → пусто или JSON.
        EventTable.on(422, c -> {
            Component message = Component.text(c.arg);
            Component result = decorate(c.player(), true, message);
            return result.equals(message) ? "" : EventTable.json(result);
        }, AsyncChatCommandDecorateEvent.getHandlerList());
        PlayerEventTable.on(423, (c, p) -> {
            c.call(new ItemCraftedEvent(p, c.stackOrAir(1)));
            return "";
        }, ItemCraftedEvent.getHandlerList());
        PlayerEventTable.on(424, (c, p) -> {
            c.call(new ClientTickEndEvent(p));
            return "";
        }, ClientTickEndEvent.getHandlerList());
        // `откуда(x y z yaw pitch) куда(…) причина предупреждать` → `<разрешить> <писать предупреждение>`.
        PlayerEventTable.on(425, (c, p) -> {
            var from = c.at(0);
            from.setYaw(c.fl(3));
            from.setPitch(c.fl(4));
            var to = c.at(5);
            to.setYaw(c.fl(8));
            to.setPitch(c.fl(9));
            var e = new PlayerFailMoveEvent(p, c.of(PlayerFailMoveEvent.FailReason.class, 10), false, c.b(11),
                    from, to);
            c.call(e);
            return (e.isAllowed() ? "1" : "0") + (e.getLogWarning() ? " 1" : " 0");
        }, PlayerFailMoveEvent.getHandlerList());
        // `id атака рука x y z` (без точки — `-`).
        PlayerEventTable.on(426, (c, p) -> {
            var point = c.f(3).equals("-") ? null : new org.bukkit.util.Vector(c.d(3), c.d(4), c.d(5));
            c.call(new PlayerUseUnknownEntityEvent(p, c.i(0), c.b(1), c.of(EquipmentSlot.class, 2), point));
            return "";
        }, PlayerUseUnknownEntityEvent.getHandlerList());
        PlayerEventTable.on(427, ConnectionEvents::bedFail, PlayerBedFailEnterEvent.getHandlerList());
        // `x y z первичный вторичный` → `c` или `первичный вторичный тратить`.
        PlayerEventTable.on(428, (c, p) -> {
            var e = new PlayerChangeBeaconEffectEvent(p, effect(c.f(3)), effect(c.f(4)), c.block(0));
            if (c.call(e)) {
                return "c";
            }
            return key(e.getPrimary()) + " " + key(e.getSecondary()) + " " + (e.willConsumeItem() ? 1 : 0);
        }, PlayerChangeBeaconEffectEvent.getHandlerList());
        // Строки: пусто, исходная стопка, новая карта → пусто или новая стопка.
        PlayerEventTable.on(429, (c, p) -> {
            var e = new PlayerMapFilledEvent(p, c.stackOrAir(1), c.stackOrAir(2));
            c.call(e);
            String made = EventTable.line(e.getCreatedMap());
            return made.equals(c.line(2)) ? "" : made;
        }, PlayerMapFilledEvent.getHandlerList());
        // `СЛОТ\nв руке\nв слоте`.
        PlayerEventTable.on(430, (c, p) -> c.cancel(new PlayerSwapWithEquipmentSlotEvent(p, c.stackOrAir(1),
                c.of(EquipmentSlot.class, 0), c.stackOrAir(2))),
                PlayerSwapWithEquipmentSlotEvent.getHandlerList());
        // Строки: пусто, оружие, стрела.
        PlayerEventTable.on(431, (c, p) -> c.cancel(new PlayerReadyArrowEvent(p, c.stackOrAir(1), c.stackOrAir(2))),
                PlayerReadyArrowEvent.getHandlerList());
        // `цель заряд`.
        PlayerEventTable.on(432, (c, p) -> {
            var target = c.entity(0);
            return target == null ? ""
                    : c.cancel(new PlayerAttackEntityCooldownResetEvent(p, target, c.fl(1)));
        }, PlayerAttackEntityCooldownResetEvent.getHandlerList());
        PlayerEventTable.on(434, ConnectionEvents::bundleSelect, PlayerBundleItemSelectEvent.getHandlerList());
        // `СОСТОЯНИЕ x y z\nданные блока|-` → `c` или `s СОСТОЯНИЕ`.
        PlayerEventTable.on(435, (c, p) -> {
            var state = c.of(com.destroystokyo.paper.event.block.AnvilDamagedEvent.DamageState.class, 0);
            var data = c.line(1).equals("-") ? null : Bukkit.createBlockData(c.line(1));
            var e = new com.destroystokyo.paper.event.block.AnvilDamagedEvent(p.getOpenInventory(), data);
            e.setDamageState(state);
            if (c.call(e)) {
                return "c";
            }
            return e.getDamageState() == state ? "" : "s " + e.getDamageState();
        }, com.destroystokyo.paper.event.block.AnvilDamagedEvent.getHandlerList());
        // `x y z доля ломающий`.
        EventTable.on(436, c -> {
            var by = c.entity(4);
            if (by != null) {
                c.call(new BlockBreakProgressUpdateEvent(c.block(0), c.fl(3), by));
            }
            return "";
        }, BlockBreakProgressUpdateEvent.getHandlerList());
        EventTable.on(438, ConnectionEvents::handshake,
                com.destroystokyo.paper.event.player.PlayerHandshakeEvent.getHandlerList());
        EventTable.on(437, c -> {
            c.call(new ServerResourcesReloadedEvent(c.of(ServerResourcesReloadedEvent.Cause.class, 0)));
            return "";
        }, ServerResourcesReloadedEvent.getHandlerList());
    }

    /**
     * {@code PlayerHandshakeEvent}: {@code ip\nхост} → пусто (плагин не взялся),
     * {@code f <json>} или {@code s <ip|-> <uuid|->} и строки свойств.
     */
    private static String handshake(EventTable.Ctx c) {
        String host = c.arg.substring(c.arg.indexOf('\n') + 1);
        // Без `bungeecord` событие создаётся отменённым: его берут снятием отмены.
        var e = new com.destroystokyo.paper.event.player.PlayerHandshakeEvent(host, c.line(0), true);
        if (c.call(e)) {
            return "";
        }
        if (e.isFailed()) {
            return "f " + EventTable.json(e.failMessage());
        }
        String address = e.getSocketAddressHostname();
        StringBuilder out = new StringBuilder("s ").append(address == null ? "-" : address)
                .append(' ').append(e.getUniqueId() == null ? "-" : e.getUniqueId());
        String json = e.getPropertiesJson();
        if (json != null && !json.isBlank()) {
            var parsed = com.google.gson.JsonParser.parseString(json);
            if (parsed.isJsonArray()) {
                for (var item : parsed.getAsJsonArray()) {
                    var property = item.getAsJsonObject();
                    out.append('\n').append(property.get("name").getAsString())
                            .append(' ').append(property.get("value").getAsString());
                    if (property.has("signature")) {
                        out.append(' ').append(property.get("signature").getAsString());
                    }
                }
            }
        }
        return out.toString();
    }

    private static String suggestions(EventTable.Ctx c) {
        Player p = c.player();
        if (p == null) {
            return "";
        }
        int start = c.i(0);
        StringRange range = StringRange.between(start, start + c.i(1));
        List<Suggestion> list = new ArrayList<>();
        for (int i = 2; i < c.lines(); i++) {
            if (!c.line(i).isEmpty()) {
                list.add(new Suggestion(range, c.line(i)));
            }
        }
        var given = new Suggestions(range, list);
        var e = new AsyncPlayerSendSuggestionsEvent(p, given, c.line(1));
        if (c.call(e)) {
            return "c";
        }
        Suggestions now = e.getSuggestions();
        // `sendServerSuggestions`: пустой набор не отправляется.
        if (now.isEmpty()) {
            return "c";
        }
        if (now.equals(given)) {
            return "";
        }
        StringRange r = now.getRange();
        StringBuilder out = new StringBuilder().append(r.getStart()).append(' ').append(r.getLength());
        for (Suggestion s : now.getList()) {
            out.append('\n').append(s.getText());
        }
        return out.toString();
    }

    /** {@code ПРИЧИНА x y z взрыв\nсообщение} → {@code c} или {@code взрыв\nсообщение}. */
    private static String bedFail(EventTable.Ctx c, Player p) {
        var reason = c.of(PlayerBedFailEnterEvent.FailReason.class, 0);
        BedEnterProblem problem = switch (reason) {
            case TOO_FAR_AWAY -> BedEnterProblem.TOO_FAR_AWAY;
            case OBSTRUCTED -> BedEnterProblem.OBSTRUCTED;
            case NOT_SAFE -> BedEnterProblem.NOT_SAFE;
            case EXPLOSION -> BedEnterProblem.EXPLOSION;
            case OTHER_PROBLEM -> BedEnterProblem.OTHER;
            default -> null;
        };
        boolean never = reason == PlayerBedFailEnterEvent.FailReason.EXPLOSION
                || reason == PlayerBedFailEnterEvent.FailReason.NOT_POSSIBLE_HERE;
        var action = new Events.BedAction(
                never ? BedRuleResult.NEVER
                        : reason == PlayerBedFailEnterEvent.FailReason.NOT_POSSIBLE_NOW
                                ? BedRuleResult.TOO_MUCH_LIGHT : BedRuleResult.ALLOWED,
                never ? BedRuleResult.NEVER : BedRuleResult.ALLOWED, problem);
        var e = new PlayerBedFailEnterEvent(p, reason, c.block(1), c.b(4), c.component(1), action);
        if (c.call(e)) {
            return "c";
        }
        Component message = e.getMessage();
        return (e.getWillExplode() ? "1" : "0") + "\n" + (message == null ? "-" : EventTable.json(message));
    }

    /** {@code слот прежний новый размер\nмешок\nбыл выбран\nвыбирают}. */
    private static String bundleSelect(EventTable.Ctx c, Player p) {
        int slot = c.i(0);
        int previous = c.i(1);
        int index = c.i(2);
        int size = c.i(3);
        var direction = PlayerBundleItemSelectEvent.Direction.UNKNOWN;
        if (size >= 3) {
            if (previous == -1) {
                direction = index == 0 ? PlayerBundleItemSelectEvent.Direction.FORWARD
                        : PlayerBundleItemSelectEvent.Direction.BACKWARD;
            } else {
                int delta = index - previous;
                direction = delta > 0 ? PlayerBundleItemSelectEvent.Direction.FORWARD
                        : PlayerBundleItemSelectEvent.Direction.BACKWARD;
                if (Math.abs(delta) == size - 1) {
                    direction = direction.flip();
                }
            }
        }
        c.call(new PlayerBundleItemSelectEvent(p.getOpenInventory(), c.stackOrAir(1), slot, c.stackOrAir(2),
                c.stackOrAir(3), previous, index, direction));
        return "";
    }

    private static PotionEffectType effect(String key) {
        return key.equals("-") ? null : PotionEffectType.getByKey(NamespacedKey.fromString(key));
    }

    private static String key(PotionEffectType type) {
        return type == null ? "-" : type.getKey().toString();
    }
}
