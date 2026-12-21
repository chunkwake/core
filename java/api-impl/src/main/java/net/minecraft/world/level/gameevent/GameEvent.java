package net.minecraft.world.level.gameevent;

import net.minecraft.core.Holder;

/** NMS {@code GameEvent}: игровое событие (sculk и т.п.). */
public class GameEvent {
    /** NMS {@code GameEvent.Context}. */
    public enum Context {
        SOURCE,
        BLOCK,
        NONE
    }

    /** Константы 26.3, которые читает CraftEngine (GameEventProxy). */
    public static final Holder.Reference<GameEvent> BLOCK_ACTIVATE = field();
    public static final Holder.Reference<GameEvent> BLOCK_ATTACH = field();
    public static final Holder.Reference<GameEvent> BLOCK_CHANGE = field();
    public static final Holder.Reference<GameEvent> BLOCK_CLOSE = field();
    public static final Holder.Reference<GameEvent> BLOCK_DEACTIVATE = field();
    public static final Holder.Reference<GameEvent> BLOCK_DESTROY = field();
    public static final Holder.Reference<GameEvent> BLOCK_DETACH = field();
    public static final Holder.Reference<GameEvent> BLOCK_OPEN = field();
    public static final Holder.Reference<GameEvent> BLOCK_PLACE = field();
    public static final Holder.Reference<GameEvent> CONTAINER_CLOSE = field();
    public static final Holder.Reference<GameEvent> CONTAINER_OPEN = field();
    public static final Holder.Reference<GameEvent> ENTITY_DAMAGE = field();
    public static final Holder.Reference<GameEvent> ENTITY_DIE = field();
    public static final Holder.Reference<GameEvent> ENTITY_INTERACT = field();
    public static final Holder.Reference<GameEvent> STEP = field();
    public static final Holder.Reference<GameEvent> SWIM = field();
    public static final Holder.Reference<GameEvent> SPLASH = field();
    public static final Holder.Reference<GameEvent> EXPLODE = field();
    public static final Holder.Reference<GameEvent> PROJECTILE_SHOOT = field();
    public static final Holder.Reference<GameEvent> PROJECTILE_LAND = field();
    public static final Holder.Reference<GameEvent> ITEM_INTERACT_START = field();
    public static final Holder.Reference<GameEvent> ITEM_INTERACT_FINISH = field();
    public static final Holder.Reference<GameEvent> NOTE_BLOCK_PLAY = field();
    public static final Holder.Reference<GameEvent> JUKEBOX_PLAY = field();
    public static final Holder.Reference<GameEvent> JUKEBOX_STOP_PLAY = field();
    public static final Holder.Reference<GameEvent> LIGHTNING_STRIKE = field();
    public static final Holder.Reference<GameEvent> SHEAR = field();
    public static final Holder.Reference<GameEvent> EAT = field();
    public static final Holder.Reference<GameEvent> DRINK = field();
    public static final Holder.Reference<GameEvent> EQUIP = field();
    public static final Holder.Reference<GameEvent> UNEQUIP = field();
    public static final Holder.Reference<GameEvent> TELEPORT = field();

    public GameEvent() {
    }

    public GameEvent(int notificationRadius) {
    }

    public int notificationRadius() {
        return 16;
    }

    private static Holder.Reference<GameEvent> field() {
        return new Holder.Reference<>(new GameEvent());
    }
}
