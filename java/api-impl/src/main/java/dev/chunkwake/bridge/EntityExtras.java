package dev.chunkwake.bridge;

import java.util.Collection;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Predicate;
import net.kyori.adventure.key.Key;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.PistonMoveReaction;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.inventory.ItemStack;
import org.bukkit.util.BoundingBox;

/** Методы {@code Entity}, одинаковые у игроков и всех прочих сущностей. */
interface EntityExtras {
    /** Правила {@code addAdditionalAlliedRule} по UUID сущности. */
    Map<java.util.UUID, Map<Key, Predicate<Entity>>> ALLIES = new ConcurrentHashMap<>();

    Entity me();

    /** Запрос {@code ent <uuid> …} к ядру. */
    default String askEntity(String op) {
        return Bridge.world("ent " + me().getUniqueId() + " " + op).trim();
    }

    static int number(String v) {
        try {
            return Integer.parseInt(v);
        } catch (NumberFormatException e) {
            return 0;
        }
    }

    default int getPortalCooldown() { return number(askEntity("portalcd")); }

    default void setPortalCooldown(int cooldown) { askEntity("portalcd " + Math.max(0, cooldown)); }

    /** {@code Entity.isAlliedTo}: одна команда или правило плагина. */
    default boolean isAlliedTo(Entity other) {
        if (other == null) {
            throw new IllegalArgumentException("other cannot be null");
        }
        for (Predicate<Entity> rule : getAdditionalAlliedRules().values()) {
            if (rule.test(other)) {
                return true;
            }
        }
        if (other.getUniqueId().equals(me().getUniqueId())) {
            return true;
        }
        var board = Bukkit.getScoreboardManager().getMainScoreboard();
        var team = board.getEntityTeam(me());
        return team != null && team.equals(board.getEntityTeam(other));
    }

    default Map<Key, Predicate<Entity>> getAdditionalAlliedRules() {
        return java.util.Collections.unmodifiableMap(ALLIES.getOrDefault(me().getUniqueId(), Map.of()));
    }

    default void addAdditionalAlliedRule(Key key, Predicate<Entity> rule) {
        if (key == null || rule == null) {
            throw new IllegalArgumentException("key and predicate cannot be null");
        }
        ALLIES.computeIfAbsent(me().getUniqueId(), k -> new ConcurrentHashMap<>()).put(key, rule);
    }

    default void removeAdditionalAlliedRule(Key key) {
        ALLIES.computeIfPresent(me().getUniqueId(), (k, rules) -> {
            rules.remove(key);
            return rules.isEmpty() ? null : rules;
        });
    }

    default void removeAdditionalAlliedRule(net.kyori.adventure.key.Namespaced key) {
        if (key instanceof Key k) {
            removeAdditionalAlliedRule(k);
        }
    }

    // --- компоненты данных ---

    @SuppressWarnings("unchecked")
    default <T> T getData(io.papermc.paper.datacomponent.DataComponentType.Valued<T> type) {
        return (T) EntityComponents.get(me(), type);
    }

    default <T> T getDataOrDefault(
            io.papermc.paper.datacomponent.DataComponentType.Valued<? extends T> type, T fallback) {
        T value = getData(type);
        return value == null ? fallback : value;
    }

    default boolean hasData(io.papermc.paper.datacomponent.DataComponentType type) {
        return EntityComponents.get(me(), type) != null;
    }

    // --- удаление из мира ---

    /** Причина из {@code EntityRemoveEvent}; {@code null} — не удалена или событие никто не слушал. */
    default org.bukkit.event.entity.EntityRemoveEvent.Cause getRemoveEventCause() {
        return me().isValid() ? null : PluginState.removeCause(me().getUniqueId());
    }

    default io.papermc.paper.entity.RemovalReason getRemovalReason() {
        if (me().isValid()) {
            return null;
        }
        var cause = PluginState.removeCause(me().getUniqueId());
        if (cause == null && me() instanceof org.bukkit.entity.LivingEntity l && l.getHealth() <= 0) {
            return io.papermc.paper.entity.RemovalReason.KILLED;
        }
        return PluginState.reason(cause);
    }

    /** {@code Entity.getPickResult}: у мобов — яйцо, у прочих — свой предмет. */
    default ItemStack getPickItemStack() {
        String name = me().getType().name();
        Material item = Material.getMaterial(name + "_SPAWN_EGG");
        if (item == null) {
            item = Material.getMaterial(name);
        }
        return item == null || !item.isItem() ? ItemStack.empty() : new ItemStack(item);
    }

    /** {@code Level.noCollision}: блоки в том же ящике, перенесённом в точку. */
    default boolean collidesAt(Location at) {
        Location now = me().getLocation();
        return wouldCollideUsing(me().getBoundingBox()
                .shift(at.getX() - now.getX(), at.getY() - now.getY(), at.getZ() - now.getZ()));
    }

    default boolean wouldCollideUsing(BoundingBox box) { return me().getWorld().hasCollisionsIn(box); }

    /** {@code Entity.isInvulnerableToBase}. */
    default boolean isInvulnerableTo(org.bukkit.damage.DamageSource source) {
        if (source == null) {
            throw new IllegalArgumentException("DamageSource cannot be null");
        }
        return me().isDead() || me().isInvulnerable()
                && !org.bukkit.tag.DamageTypeTags.BYPASSES_INVULNERABILITY.isTagged(source.getDamageType());
    }

    default boolean isTicking() { return me().isValid(); }

    default boolean hasNoPhysics() { return false; }

    default boolean hasFixedPose() { return false; }

    default PistonMoveReaction getPistonMoveReaction() {
        return switch (me().getType()) {
            case MARKER, AREA_EFFECT_CLOUD, INTERACTION, BLOCK_DISPLAY, ITEM_DISPLAY, TEXT_DISPLAY, VEX ->
                    PistonMoveReaction.IGNORE;
            default -> PistonMoveReaction.MOVE;
        };
    }

    default void broadcastHurtAnimation(Collection<Player> players) {
        for (Player p : players) {
            if (p.getUniqueId().equals(me().getUniqueId())) {
                throw new IllegalArgumentException("Cannot broadcast hurt animation to self without a yaw");
            }
            Bridge.world("ent " + p.getUniqueId() + " showhurt " + me().getEntityId());
        }
    }
}
